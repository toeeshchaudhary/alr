//! libc / pthread exports that take guest function pointers as callbacks.
//!
//! A wrapper is an ordinary `extern "C"` SysV function returned to the bridge
//! loader by [`lookup`].  Guest callback addresses are converted to cached
//! host-callable x86-64 thunks (`tachyon_bridge::thunk::make_trampoline`)
//! whose executor is the interpreter; the real host function is then called
//! with those thunks.
//!
//! Owned by work package `cb`; see `REPORT-cb.md`.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr, CString, OsStr};
use std::mem::size_of;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

// ---------------------------------------------------------------------------
// Thunk cache and ABI helpers
// ---------------------------------------------------------------------------

/// Return (and cache) a host-callable thunk for guest code at `guest`.
/// Address 0 (NULL callback) maps to 0.
pub(crate) fn thunk_for(guest: u64, what: &'static str) -> u64 {
    if guest == 0 {
        return 0;
    }
    static CACHE: OnceLock<Mutex<HashMap<u64, u64>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let _hold = tachyon_core::hold::Hold::new();
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&p) = guard.get(&guest) {
        return p;
    }
    let p = match crate::Interp::make_thunk(guest, what) {
        Ok(p) => p,
        Err(_) => return 0,
    };
    guard.insert(guest, p);
    p
}

#[inline]
fn cast_fn<T: Copy>(addr: usize) -> T {
    assert_eq!(size_of::<T>(), size_of::<usize>());
    unsafe { std::mem::transmute_copy(&addr) }
}

/// Convert a guest callback pointer to an optional host function pointer.
/// Returns `None` for NULL (or if thunk allocation failed).
fn cb_fn<F: Copy>(guest: u64, what: &'static str) -> Option<F> {
    let p = thunk_for(guest, what);
    if p == 0 {
        None
    } else {
        Some(cast_fn(p as usize))
    }
}

// Host callback signatures used by direct libc declarations.
type Cmp2 = unsafe extern "C" fn(*const c_void, *const c_void) -> c_int;
type Cmp3 = unsafe extern "C" fn(*const c_void, *const c_void, *mut c_void) -> c_int;
type VoidFn = unsafe extern "C" fn();
type VoidArgFn = unsafe extern "C" fn(*mut c_void);
type StartFn = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type PhdrCb = unsafe extern "C" fn(*mut c_void, usize, *mut c_void) -> c_int;

// Core libc entry points available on both glibc (host tests) and Bionic.
extern "C" {
    fn qsort(base: *mut c_void, nmemb: usize, size: usize, compar: Option<Cmp2>);
    fn qsort_r(
        base: *mut c_void,
        nmemb: usize,
        size: usize,
        compar: Option<Cmp3>,
        arg: *mut c_void,
    );
    fn bsearch(
        key: *const c_void,
        base: *const c_void,
        nmemb: usize,
        size: usize,
        compar: Option<Cmp2>,
    ) -> *mut c_void;
    fn __cxa_atexit(func: Option<VoidArgFn>, arg: *mut c_void, dso: *mut c_void) -> c_int;
    fn __cxa_thread_atexit_impl(
        func: Option<VoidArgFn>,
        obj: *mut c_void,
        dso: *mut c_void,
    ) -> c_int;
    fn pthread_create(
        thread: *mut u64,
        attr: *const c_void,
        start: Option<StartFn>,
        arg: *mut c_void,
    ) -> c_int;
    fn pthread_once(once: *mut c_int, init: Option<VoidFn>) -> c_int;
    fn pthread_key_create(key: *mut u32, dtor: Option<VoidArgFn>) -> c_int;
    fn pthread_atfork(
        prepare: Option<VoidFn>,
        parent: Option<VoidFn>,
        child: Option<VoidFn>,
    ) -> c_int;
    fn __register_atfork(
        prepare: Option<VoidFn>,
        parent: Option<VoidFn>,
        child: Option<VoidFn>,
        dso: *mut c_void,
    ) -> c_int;
    fn dl_iterate_phdr(cb: Option<PhdrCb>, data: *mut c_void) -> c_int;
}

// ---------------------------------------------------------------------------
// Optional host symbol resolution (dlsym)
// ---------------------------------------------------------------------------

pub(crate) fn host_sym(name: &'static str) -> usize {
    static SYMS: OnceLock<Mutex<HashMap<&'static str, usize>>> = OnceLock::new();
    let map = SYMS.get_or_init(|| Mutex::new(HashMap::new()));
    let _hold = tachyon_core::hold::Hold::new();
    let mut g = map.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&p) = g.get(name) {
        return p;
    }
    let p = tachyon_bridge::sys::host_dlsym(name) as usize;
    g.insert(name, p);
    p
}

fn host_fn<T: Copy>(name: &'static str) -> Option<T> {
    let p = host_sym(name);
    if p == 0 {
        None
    } else {
        Some(cast_fn(p))
    }
}

const EINVAL: i32 = 22;
const ENOSYS: i32 = 38;

fn errno_ptr() -> *mut i32 {
    static LOC: OnceLock<usize> = OnceLock::new();
    let p = *LOC.get_or_init(|| {
        let f = host_sym("__errno_location");
        if f != 0 {
            f
        } else {
            host_sym("__errno")
        }
    });
    if p == 0 {
        return std::ptr::null_mut();
    }
    let call: extern "C" fn() -> *mut i32 = cast_fn(p);
    call()
}

fn set_errno(e: i32) {
    let p = errno_ptr();
    if !p.is_null() {
        unsafe { *p = e };
    }
}

// ---------------------------------------------------------------------------
// Sorting / searching
// ---------------------------------------------------------------------------

extern "C" fn cb_qsort(base: *mut c_void, nmemb: usize, size: usize, compar: u64) {
    let c: Option<Cmp2> = cb_fn(compar, "qsort comparator");
    unsafe { qsort(base, nmemb, size, c) }
}

extern "C" fn cb_qsort_r(
    base: *mut c_void,
    nmemb: usize,
    size: usize,
    compar: u64,
    arg: *mut c_void,
) {
    let c: Option<Cmp3> = cb_fn(compar, "qsort_r comparator");
    unsafe { qsort_r(base, nmemb, size, c, arg) }
}

extern "C" fn cb_bsearch(
    key: *const c_void,
    base: *const c_void,
    nmemb: usize,
    size: usize,
    compar: u64,
) -> *mut c_void {
    let c: Option<Cmp2> = cb_fn(compar, "bsearch comparator");
    unsafe { bsearch(key, base, nmemb, size, c) }
}

type LsearchFn = unsafe extern "C" fn(
    *const c_void,
    *mut c_void,
    *mut usize,
    usize,
    Option<Cmp2>,
) -> *mut c_void;

extern "C" fn cb_lsearch(
    key: *const c_void,
    base: *mut c_void,
    nmembp: *mut usize,
    width: usize,
    compar: u64,
) -> *mut c_void {
    let Some(f) = host_fn::<LsearchFn>("lsearch") else {
        set_errno(ENOSYS);
        return std::ptr::null_mut();
    };
    let c: Option<Cmp2> = cb_fn(compar, "lsearch comparator");
    unsafe { f(key, base, nmembp, width, c) }
}

extern "C" fn cb_lfind(
    key: *const c_void,
    base: *const c_void,
    nmembp: *const usize,
    width: usize,
    compar: u64,
) -> *mut c_void {
    let Some(f) = host_fn::<LsearchFn>("lfind") else {
        set_errno(ENOSYS);
        return std::ptr::null_mut();
    };
    let c: Option<Cmp2> = cb_fn(compar, "lfind comparator");
    unsafe { f(key, base as *mut c_void, nmembp as *mut usize, width, c) }
}

// ---------------------------------------------------------------------------
// Exit and TLS destructors
// ---------------------------------------------------------------------------

type PropCb = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, u32);

type PropForeachCb = unsafe extern "C" fn(*const c_void, *mut c_void);
type PropReadFn = unsafe extern "C" fn(*const c_void, Option<PropCb>, *mut c_void);
type PropForeachFn = unsafe extern "C" fn(Option<PropForeachCb>, *mut c_void) -> c_int;

// Bionic-only: resolved at runtime so the host (glibc) test build still links.
extern "C" fn cb_property_read_callback(pi: *const c_void, cb: u64, cookie: *mut c_void) {
    let f: Option<PropCb> = cb_fn(cb, "property read callback");
    if let Some(real) = host_fn::<PropReadFn>("__system_property_read_callback") {
        unsafe { real(pi, f, cookie) }
    }
}

extern "C" fn cb_property_foreach(cb: u64, cookie: *mut c_void) -> c_int {
    let f: Option<PropForeachCb> = cb_fn(cb, "property foreach callback");
    match host_fn::<PropForeachFn>("__system_property_foreach") {
        Some(real) => unsafe { real(f, cookie) },
        None => -1,
    }
}

extern "C" fn cb_atexit(func: u64) -> c_int {
    let f: Option<VoidArgFn> = cb_fn(func, "atexit function");
    // atexit is a thin wrapper around __cxa_atexit; Bionic does not export an
    // `atexit` symbol at all, while glibc/bionic both export __cxa_atexit.
    unsafe { __cxa_atexit(f, std::ptr::null_mut(), std::ptr::null_mut()) }
}

extern "C" fn cb_cxa_atexit(func: u64, arg: *mut c_void, dso: *mut c_void) -> c_int {
    let f: Option<VoidArgFn> = cb_fn(func, "__cxa_atexit function");
    unsafe { __cxa_atexit(f, arg, dso) }
}

extern "C" fn cb_cxa_thread_atexit_impl(
    func: u64,
    obj: *mut c_void,
    dso: *mut c_void,
) -> c_int {
    let f: Option<VoidArgFn> = cb_fn(func, "__cxa_thread_atexit_impl function");
    unsafe { __cxa_thread_atexit_impl(f, obj, dso) }
}

extern "C" {
    fn timer_create(clock: c_int, event: *mut u64, id: *mut u64) -> c_int;
}

/// struct sigevent: value, signal and how to notify, then the function a new thread calls (SIGEV_THREAD).
extern "C" fn cb_timer_create(clock: c_int, event: *const u64, id: *mut u64) -> c_int {
    const SIGEV_THREAD: u64 = 2;
    if event.is_null() {
        return unsafe { timer_create(clock, std::ptr::null_mut(), id) };
    }
    // SAFETY: a sigevent is 64 bytes on both.
    let mut e: [u64; 8] = unsafe { std::ptr::read_unaligned(event as *const [u64; 8]) };
    if e[1] >> 32 == SIGEV_THREAD {
        e[2] = thunk_for(e[2], "timer_create function");
    }
    unsafe { timer_create(clock, e.as_mut_ptr(), id) }
}

type AtQuickExitFn = unsafe extern "C" fn(Option<VoidFn>) -> c_int;
type CxaAtQuickExitFn = unsafe extern "C" fn(Option<VoidArgFn>, *mut c_void) -> c_int;

extern "C" fn cb_at_quick_exit(func: u64) -> c_int {
    let thunk = thunk_for(func, "at_quick_exit function");
    if let Some(f) = host_fn::<AtQuickExitFn>("at_quick_exit") {
        let cb: Option<VoidFn> = if thunk == 0 {
            None
        } else {
            Some(cast_fn(thunk as usize))
        };
        return unsafe { f(cb) };
    }
    // glibc only exports the internal __cxa_at_quick_exit(func, dso) symbol.
    if let Some(f) = host_fn::<CxaAtQuickExitFn>("__cxa_at_quick_exit") {
        let cb: Option<VoidArgFn> = if thunk == 0 {
            None
        } else {
            Some(cast_fn(thunk as usize))
        };
        return unsafe { f(cb, std::ptr::null_mut()) };
    }
    set_errno(ENOSYS);
    -1
}

#[repr(C)]
struct OnExitEntry {
    thunk: u64,
    arg: u64,
}

extern "C" fn on_exit_via_cxa(arg: *mut c_void) {
    if arg.is_null() {
        return;
    }
    let e = unsafe { Box::from_raw(arg as *mut OnExitEntry) };
    if e.thunk != 0 {
        let f: unsafe extern "C" fn(u64, u64) = cast_fn(e.thunk as usize);
        unsafe { f(0, e.arg) };
    }
}

type OnExitCb = unsafe extern "C" fn(c_int, *mut c_void);
type OnExitFn = unsafe extern "C" fn(Option<OnExitCb>, *mut c_void) -> c_int;

extern "C" fn cb_on_exit(func: u64, arg: *mut c_void) -> c_int {
    let thunk = thunk_for(func, "on_exit function");
    if let Some(f) = host_fn::<OnExitFn>("on_exit") {
        let cb: Option<OnExitCb> = if thunk == 0 {
            None
        } else {
            Some(cast_fn(thunk as usize))
        };
        return unsafe { f(cb, arg) };
    }
    // Bionic has no on_exit. Register through __cxa_atexit; the exit status
    // is passed as 0 because __cxa_atexit destructors don't receive one.
    let entry = Box::new(OnExitEntry {
        thunk,
        arg: arg as usize as u64,
    });
    let ptr = Box::into_raw(entry) as *mut c_void;
    unsafe { __cxa_atexit(Some(on_exit_via_cxa), ptr, std::ptr::null_mut()) }
}

// ---------------------------------------------------------------------------
// pthreads
// ---------------------------------------------------------------------------

extern "C" fn cb_pthread_create(
    thread: *mut u64,
    attr: *const c_void,
    start: u64,
    arg: *mut c_void,
) -> c_int {
    let f: Option<StartFn> = cb_fn(start, "pthread start routine");
    unsafe { pthread_create(thread, attr, f, arg) }
}

extern "C" fn cb_pthread_once(once: *mut c_int, init: u64) -> c_int {
    let f: Option<VoidFn> = cb_fn(init, "pthread_once init routine");
    unsafe { pthread_once(once, f) }
}

extern "C" fn cb_pthread_key_create(key: *mut u32, dtor: u64) -> c_int {
    let f: Option<VoidArgFn> = cb_fn(dtor, "pthread key destructor");
    unsafe { pthread_key_create(key, f) }
}

extern "C" fn cb_pthread_atfork(prepare: u64, parent: u64, child: u64) -> c_int {
    let p: Option<VoidFn> = cb_fn(prepare, "pthread_atfork prepare");
    let q: Option<VoidFn> = cb_fn(parent, "pthread_atfork parent");
    let r: Option<VoidFn> = cb_fn(child, "pthread_atfork child");
    unsafe { pthread_atfork(p, q, r) }
}

extern "C" fn cb_register_atfork(
    prepare: u64,
    parent: u64,
    child: u64,
    dso: *mut c_void,
) -> c_int {
    let p: Option<VoidFn> = cb_fn(prepare, "__register_atfork prepare");
    let q: Option<VoidFn> = cb_fn(parent, "__register_atfork parent");
    let r: Option<VoidFn> = cb_fn(child, "__register_atfork child");
    unsafe { __register_atfork(p, q, r, dso) }
}

// Bionic's __pthread_cleanup_push/pop use a per-thread LIFO whose head lives
// in Bionic's TLS block.  We cannot touch the guest's TPIDR_EL0 from host
// code, so keep an equivalent stack in host TLS.  Normal push/pop pairs work;
// cancellation/unwind through guest pthread_exit is not wired to this stack.
pub(crate) fn prepare_thread() {
    CLEANUP_STACK.with(|_| ());
}

std::thread_local! {
    static CLEANUP_STACK: std::cell::RefCell<Vec<(u64, u64)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

extern "C" fn cb_pthread_cleanup_push(_buffer: *mut c_void, routine: u64, arg: *mut c_void) {
    let thunk = thunk_for(routine, "pthread cleanup routine");
    CLEANUP_STACK.with(|s| s.borrow_mut().push((thunk, arg as usize as u64)));
}

extern "C" fn cb_pthread_cleanup_pop(_buffer: *mut c_void, execute: c_int) {
    let top = CLEANUP_STACK.with(|s| s.borrow_mut().pop());
    if let Some((thunk, arg)) = top {
        if execute != 0 && thunk != 0 {
            let f: unsafe extern "C" fn(*mut c_void) = cast_fn(thunk as usize);
            unsafe { f(arg as *mut c_void) };
        }
    }
}

// ---------------------------------------------------------------------------
// Signal handlers. The host kernel gets `deliver_signal`, which runs the guest
// handler; synchronous fault signals stay with ART and the crash reporter.
// ---------------------------------------------------------------------------

/// Bionic's LP64 user-visible `struct sigaction` (32 bytes):
/// `{ int sa_flags; pad; union handler; sigset_t sa_mask (u64); sa_restorer }`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct BionicSigaction {
    sa_flags: i32,
    _pad: i32,
    sa_handler: u64,
    sa_mask: u64,
    sa_restorer: u64,
}

const SIGACTION_ZERO: BionicSigaction = BionicSigaction {
    sa_flags: 0,
    _pad: 0,
    sa_handler: 0,
    sa_mask: 0,
    sa_restorer: 0,
};

/// What the guest installed, as `sigaction` reports it back.
static SIGNALS: Mutex<[BionicSigaction; 65]> = Mutex::new([SIGACTION_ZERO; 65]);

/// Guest handler addresses again, for `deliver_signal`, which cannot take a lock.
static HANDLERS: [AtomicU64; 65] = [const { AtomicU64::new(0) }; 65];

const SIG_ERR: u64 = u64::MAX;
const SIG_IGN: u64 = 1;
const SA_SIGINFO: i32 = 4;

#[inline]
fn valid_sig(sig: c_int) -> bool {
    sig >= 1 && sig <= 64
}

/// Signals raised by the executing instruction (and abort): the context they interrupt is
/// translated or host code, which a guest handler cannot repair, and ART uses them itself.
/// Guest handlers for these are recorded but never run. SIGKILL and SIGSTOP cannot be caught.
fn record_only(sig: c_int) -> bool {
    matches!(sig, 4 | 5 | 6 | 7 | 8 | 9 | 11 | 19 | 31)
}

/// Host libc `struct sigaction`.
#[cfg(target_os = "android")]
type HostSigaction = BionicSigaction;
#[cfg(not(target_os = "android"))]
#[repr(C)]
struct HostSigaction {
    sa_handler: u64,
    sa_mask: [u64; 16],
    sa_flags: i32,
    sa_restorer: u64,
}

fn host_sigaction(handler: u64, mask: u64, flags: i32) -> HostSigaction {
    #[cfg(target_os = "android")]
    return BionicSigaction { sa_flags: flags, _pad: 0, sa_handler: handler, sa_mask: mask, sa_restorer: 0 };
    #[cfg(not(target_os = "android"))]
    {
        let mut m = [0u64; 16];
        m[0] = mask;
        HostSigaction { sa_handler: handler, sa_mask: m, sa_flags: flags, sa_restorer: 0 }
    }
}

extern "C" {
    fn sigaction(sig: c_int, act: *const HostSigaction, old: *mut HostSigaction) -> c_int;
}

/// Host handler for every signal the guest handles.
extern "C" fn deliver_signal(sig: c_int, info: *mut c_void, uc: *const u64) {
    let handler = HANDLERS[sig as usize].load(Ordering::Acquire);
    if handler <= SIG_IGN {
        return; // reset by another thread while this signal was on its way
    }
    if unsafe { tachyon_core::hold::postpone(sig, info as *const u64) } {
        return;
    }
    let errno_at = errno_ptr();
    let errno = if errno_at.is_null() { 0 } else { unsafe { *errno_at } };
    // x86-64 ucontext: uc_sigmask follows flags, link, stack, 23 gregs, fpregs, 8 reserved words.
    let mask = unsafe { *uc.add(37) };
    let r = unsafe {
        tachyon_core::machine::run_signal_handler(
            tachyon_bridge::is_bridge_function_pointer,
            handler,
            sig,
            info as u64,
            mask,
            crate::thread_tls(),
            &*(uc.add(5) as *const [u64; 17]),
        )
    };
    if let Err(fault) = r {
        crate::trace(&format!("guest handler {handler:#x} for signal {sig}: FAULT {fault:?}"));
    }
    set_errno(errno);
}

/// Whether the guest installed a handler for `sig` (async-signal-safe).
pub(crate) fn guest_handles(sig: c_int) -> bool {
    HANDLERS[sig as usize].load(Ordering::Acquire) > SIG_IGN
}

/// Install `act` for `sig`; returns the previous guest action, or None with errno set.
fn set_action(sig: c_int, act: Option<BionicSigaction>) -> Option<BionicSigaction> {
    if !valid_sig(sig) {
        set_errno(EINVAL);
        return None;
    }
    errno_ptr(); // resolve it now: the lookup allocates, and deliver_signal needs it
    let hold = tachyon_core::hold::Hold::new();
    let mut g = SIGNALS.lock().unwrap_or_else(|e| e.into_inner());
    let old = g[sig as usize];
    if let Some(a) = act {
        if !record_only(sig) {
            let prev = HANDLERS[sig as usize].swap(a.sa_handler, Ordering::AcqRel);
            let host = if a.sa_handler <= SIG_IGN {
                host_sigaction(a.sa_handler, a.sa_mask, a.sa_flags)
            } else {
                host_sigaction(deliver_signal as *const () as usize as u64, tachyon_core::syscalls::without_faults(a.sa_mask), a.sa_flags | SA_SIGINFO)
            };
            if unsafe { sigaction(sig, &host, std::ptr::null_mut()) } != 0 {
                let why = unsafe { *errno_ptr() };
                HANDLERS[sig as usize].store(prev, Ordering::Release);
                drop(g);
                drop(hold); // which puts back the errno from before
                set_errno(why);
                return None;
            }
        }
        g[sig as usize] = a;
    }
    Some(old)
}

extern "C" fn cb_signal(sig: c_int, handler: u64) -> u64 {
    // Bionic's signal() is sigaction() with SA_RESTART, an empty mask and no
    // restorer.
    let act = BionicSigaction { sa_flags: 0x1000_0000, sa_handler: handler, ..SIGACTION_ZERO };
    set_action(sig, Some(act)).map_or(SIG_ERR, |old| old.sa_handler)
}

extern "C" fn cb_sigaction(
    sig: c_int,
    act: *const BionicSigaction,
    oldact: *mut BionicSigaction,
) -> c_int {
    let new = (!act.is_null()).then(|| unsafe { std::ptr::read_unaligned(act) });
    let Some(old) = set_action(sig, new) else { return -1 };
    if !oldact.is_null() {
        unsafe { std::ptr::write_unaligned(oldact, old) };
    }
    0
}

// ---------------------------------------------------------------------------
// Tree / linear search callbacks
// ---------------------------------------------------------------------------

type TsearchFn = unsafe extern "C" fn(
    *const c_void,
    *mut *mut c_void,
    Option<Cmp2>,
) -> *mut c_void;
type TdeleteFn = unsafe extern "C" fn(
    *const c_void,
    *mut *mut c_void,
    Option<Cmp2>,
) -> *mut c_void;
type TwalkFn = unsafe extern "C" fn(
    *const c_void,
    Option<unsafe extern "C" fn(*const c_void, c_int, c_int)>,
);
type TwalkRFn = unsafe extern "C" fn(
    *const c_void,
    Option<unsafe extern "C" fn(*const c_void, c_int, *mut c_void)>,
    *mut c_void,
);
type TdestroyFn = unsafe extern "C" fn(*mut c_void, Option<VoidArgFn>);

extern "C" fn cb_tsearch(
    key: *const c_void,
    rootp: *mut *mut c_void,
    compar: u64,
) -> *mut c_void {
    let Some(f) = host_fn::<TsearchFn>("tsearch") else {
        set_errno(ENOSYS);
        return std::ptr::null_mut();
    };
    let c: Option<Cmp2> = cb_fn(compar, "tsearch comparator");
    unsafe { f(key, rootp, c) }
}

extern "C" fn cb_tfind(
    key: *const c_void,
    rootp: *mut *mut c_void,
    compar: u64,
) -> *mut c_void {
    let Some(f) = host_fn::<TsearchFn>("tfind") else {
        set_errno(ENOSYS);
        return std::ptr::null_mut();
    };
    let c: Option<Cmp2> = cb_fn(compar, "tfind comparator");
    unsafe { f(key, rootp, c) }
}

extern "C" fn cb_tdelete(
    key: *const c_void,
    rootp: *mut *mut c_void,
    compar: u64,
) -> *mut c_void {
    let Some(f) = host_fn::<TdeleteFn>("tdelete") else {
        set_errno(ENOSYS);
        return std::ptr::null_mut();
    };
    let c: Option<Cmp2> = cb_fn(compar, "tdelete comparator");
    unsafe { f(key, rootp, c) }
}

type TwalkCb = unsafe extern "C" fn(*const c_void, c_int, c_int);
extern "C" fn cb_twalk(root: *const c_void, action: u64) {
    let Some(f) = host_fn::<TwalkFn>("twalk") else {
        return;
    };
    let cb: Option<TwalkCb> = cb_fn(action, "twalk action");
    unsafe { f(root, cb) }
}

type TwalkRCb = unsafe extern "C" fn(*const c_void, c_int, *mut c_void);
extern "C" fn cb_twalk_r(root: *const c_void, action: u64, closure: *mut c_void) {
    let Some(f) = host_fn::<TwalkRFn>("twalk_r") else {
        // No host twalk_r (older Bionic): fall back to twalk without closure is
        // not usable; just do nothing.
        return;
    };
    let cb: Option<TwalkRCb> = cb_fn(action, "twalk_r action");
    unsafe { f(root, cb, closure) }
}

extern "C" fn cb_tdestroy(root: *mut c_void, free_node: u64) {
    let Some(f) = host_fn::<TdestroyFn>("tdestroy") else {
        return;
    };
    let cb: Option<VoidArgFn> = cb_fn(free_node, "tdestroy free_node");
    unsafe { f(root, cb) }
}

// ---------------------------------------------------------------------------
// Directory scanning callbacks
// ---------------------------------------------------------------------------

type DirentFilter = unsafe extern "C" fn(*const c_void) -> c_int;
type DirentCompar =
    unsafe extern "C" fn(*const *const c_void, *const *const c_void) -> c_int;
type ScandirFn = unsafe extern "C" fn(
    *const c_char,
    *mut *mut *mut c_void,
    Option<DirentFilter>,
    Option<DirentCompar>,
) -> c_int;
type ScandiratFn = unsafe extern "C" fn(
    c_int,
    *const c_char,
    *mut *mut *mut c_void,
    Option<DirentFilter>,
    Option<DirentCompar>,
) -> c_int;

fn scandir_common(
    name: &'static str,
    dirfd: Option<c_int>,
    dirp: *const c_char,
    namelist: *mut *mut *mut c_void,
    filter: u64,
    compar: u64,
) -> c_int {
    let filt: Option<DirentFilter> = cb_fn(filter, "scandir filter");
    let cmp: Option<DirentCompar> = cb_fn(compar, "scandir compar");
    if let Some(fd) = dirfd {
        let Some(f) = host_fn::<ScandiratFn>(name) else {
            set_errno(ENOSYS);
            return -1;
        };
        unsafe { f(fd, dirp, namelist, filt, cmp) }
    } else {
        let Some(f) = host_fn::<ScandirFn>(name) else {
            set_errno(ENOSYS);
            return -1;
        };
        unsafe { f(dirp, namelist, filt, cmp) }
    }
}

extern "C" fn cb_scandir(
    dirp: *const c_char,
    namelist: *mut *mut *mut c_void,
    filter: u64,
    compar: u64,
) -> c_int {
    scandir_common("scandir", None, dirp, namelist, filter, compar)
}

extern "C" fn cb_scandir64(
    dirp: *const c_char,
    namelist: *mut *mut *mut c_void,
    filter: u64,
    compar: u64,
) -> c_int {
    scandir_common("scandir64", None, dirp, namelist, filter, compar)
}

extern "C" fn cb_scandirat(
    dirfd: c_int,
    dirp: *const c_char,
    namelist: *mut *mut *mut c_void,
    filter: u64,
    compar: u64,
) -> c_int {
    scandir_common("scandirat", Some(dirfd), dirp, namelist, filter, compar)
}

extern "C" fn cb_scandirat64(
    dirfd: c_int,
    dirp: *const c_char,
    namelist: *mut *mut *mut c_void,
    filter: u64,
    compar: u64,
) -> c_int {
    scandir_common("scandirat64", Some(dirfd), dirp, namelist, filter, compar)
}

// ---------------------------------------------------------------------------
// glob / fts_open
// ---------------------------------------------------------------------------

/// Host `glob_t` (glibc LP64 is 72 bytes; Bionic LP64 only uses the first
/// three words, so a 72-byte local is safe for both).  Guest entries only
/// receive the first three fields (matching Bionic's 24-byte `glob_t`).
#[repr(C)]
struct HostGlob {
    gl_pathc: usize,
    gl_pathv: *mut *mut c_char,
    gl_offs: usize,
    _extra: [usize; 6],
}

#[repr(C)]
struct GuestGlob {
    gl_pathc: usize,
    gl_pathv: *mut *mut c_char,
    gl_offs: usize,
}

type GlobErrFn = unsafe extern "C" fn(*const c_char, c_int) -> c_int;
type GlobFn = unsafe extern "C" fn(*const c_char, c_int, Option<GlobErrFn>, *mut HostGlob) -> c_int;
type GlobfreeFn = unsafe extern "C" fn(*mut HostGlob);

const GLOB_APPEND: c_int = 0x20;

fn glob_common(
    name: &'static str,
    pattern: *const c_char,
    flags: c_int,
    errfunc: u64,
    pglob: *mut GuestGlob,
) -> c_int {
    let Some(f) = host_fn::<GlobFn>(name) else {
        set_errno(ENOSYS);
        return -1;
    };
    let e: Option<GlobErrFn> = cb_fn(errfunc, "glob errfunc");
    let mut host = HostGlob {
        gl_pathc: 0,
        gl_pathv: std::ptr::null_mut(),
        gl_offs: 0,
        _extra: [0; 6],
    };
    if !pglob.is_null() {
        let g = unsafe { std::ptr::read_unaligned(pglob) };
        host.gl_pathc = g.gl_pathc;
        host.gl_pathv = g.gl_pathv;
        host.gl_offs = g.gl_offs;
    }
    let rc = unsafe { f(pattern, flags, e, &mut host) };
    if !pglob.is_null() {
        let out = GuestGlob {
            gl_pathc: host.gl_pathc,
            gl_pathv: host.gl_pathv,
            gl_offs: host.gl_offs,
        };
        unsafe { std::ptr::write_unaligned(pglob, out) };
    }
    let _ = GLOB_APPEND;
    rc
}

extern "C" fn cb_glob(
    pattern: *const c_char,
    flags: c_int,
    errfunc: u64,
    pglob: *mut GuestGlob,
) -> c_int {
    glob_common("glob", pattern, flags, errfunc, pglob)
}

extern "C" fn cb_glob64(
    pattern: *const c_char,
    flags: c_int,
    errfunc: u64,
    pglob: *mut GuestGlob,
) -> c_int {
    glob_common("glob64", pattern, flags, errfunc, pglob)
}

fn globfree_common(name: &'static str, pglob: *mut GuestGlob) {
    if pglob.is_null() {
        return;
    }
    let Some(f) = host_fn::<GlobfreeFn>(name) else {
        return;
    };
    let g = unsafe { std::ptr::read_unaligned(pglob) };
    let mut host = HostGlob {
        gl_pathc: g.gl_pathc,
        gl_pathv: g.gl_pathv,
        gl_offs: g.gl_offs,
        _extra: [0; 6],
    };
    unsafe { f(&mut host) };
}

extern "C" fn cb_globfree(pglob: *mut GuestGlob) {
    globfree_common("globfree", pglob);
}

extern "C" fn cb_globfree64(pglob: *mut GuestGlob) {
    if host_sym("globfree64") != 0 {
        globfree_common("globfree64", pglob);
    } else {
        globfree_common("globfree", pglob);
    }
}

type FtsCompar = unsafe extern "C" fn(*const *const c_void, *const *const c_void) -> c_int;
type FtsOpenFn = unsafe extern "C" fn(
    *const *const c_char,
    c_int,
    Option<FtsCompar>,
) -> *mut c_void;

extern "C" fn cb_fts_open(
    path_argv: *const *const c_char,
    options: c_int,
    compar: u64,
) -> *mut c_void {
    let Some(f) = host_fn::<FtsOpenFn>("fts_open") else {
        set_errno(ENOSYS);
        return std::ptr::null_mut();
    };
    let c: Option<FtsCompar> = cb_fn(compar, "fts_open comparator");
    unsafe { f(path_argv, options, c) }
}

// ---------------------------------------------------------------------------
// ftw / nftw
//
// Implemented in Rust rather than forwarded because guest callbacks expect
// the arm64 `struct stat` (128 bytes, different field offsets from x86-64
// glibc's 144-byte struct stat).
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct StatArm64 {
    st_dev: u64,
    st_ino: u64,
    st_mode: u32,
    st_nlink: u32,
    st_uid: u32,
    st_gid: u32,
    st_rdev: u64,
    __pad1: u64,
    st_size: i64,
    st_blksize: i32,
    __pad2: i32,
    st_blocks: i64,
    st_atime: i64,
    st_atime_nsec: u64,
    st_mtime: i64,
    st_mtime_nsec: u64,
    st_ctime: i64,
    st_ctime_nsec: u64,
    __unused4: u32,
    __unused5: u32,
}

#[repr(C)]
struct FtwBuffer {
    base: c_int,
    level: c_int,
}

fn stat_from_metadata(m: &std::fs::Metadata) -> StatArm64 {
    use std::os::unix::fs::MetadataExt;
    StatArm64 {
        st_dev: m.dev(),
        st_ino: m.ino(),
        st_mode: m.mode(),
        st_nlink: m.nlink() as u32,
        st_uid: m.uid(),
        st_gid: m.gid(),
        st_rdev: m.rdev(),
        __pad1: 0,
        st_size: m.size() as i64,
        st_blksize: m.blksize() as i32,
        __pad2: 0,
        st_blocks: m.blocks() as i64,
        st_atime: m.atime(),
        st_atime_nsec: m.atime_nsec() as u64,
        st_mtime: m.mtime(),
        st_mtime_nsec: m.mtime_nsec() as u64,
        st_ctime: m.ctime(),
        st_ctime_nsec: m.ctime_nsec() as u64,
        __unused4: 0,
        __unused5: 0,
    }
}

const FTW_F: c_int = 0;
const FTW_D: c_int = 1;
const FTW_DNR: c_int = 2;
const FTW_NS: c_int = 3;
const FTW_SL: c_int = 4;
const FTW_DP: c_int = 5;
const FTW_SLN: c_int = 6;

const FTW_PHYS: c_int = 0x01;
const FTW_MOUNT: c_int = 0x02;
const FTW_DEPTH: c_int = 0x08;
const FTW_ACTIONRETVAL: c_int = 0x10;

const FTW_CONTINUE: c_int = 0;
const FTW_STOP: c_int = 1;
const FTW_SKIP_SUBTREE: c_int = 2;
const FTW_SKIP_SIBLINGS: c_int = 3;

struct FtwCtx {
    thunk: u64,
    nftw: bool,
    phys: bool,
    depth: bool,
    action_retval: bool,
    root_dev: Option<u64>,
    descend: bool,
}

#[derive(PartialEq, Eq)]
enum Flow {
    Continue,
    SkipSiblings,
}

#[inline]
unsafe fn call_thunk3(thunk: u64, a: u64, b: u64, c: u64) -> c_int {
    let f: unsafe extern "C" fn(u64, u64, u64) -> c_int = cast_fn(thunk as usize);
    f(a, b, c)
}

#[inline]
unsafe fn call_thunk4(thunk: u64, a: u64, b: u64, c: u64, d: u64) -> c_int {
    let f: unsafe extern "C" fn(u64, u64, u64, u64) -> c_int = cast_fn(thunk as usize);
    f(a, b, c, d)
}

fn path_base_offset(path: &[u8]) -> c_int {
    match path.iter().rposition(|&b| b == b'/') {
        Some(i) if i + 1 < path.len() => (i + 1) as c_int,
        _ => 0,
    }
}

fn ftw_invoke(
    ctx: &FtwCtx,
    path: &[u8],
    stat: &StatArm64,
    typeflag: c_int,
    level: usize,
) -> c_int {
    let Ok(cpath) = CString::new(path) else {
        return -1;
    };
    if ctx.nftw {
        let mut buf = FtwBuffer {
            base: path_base_offset(path),
            level: level as c_int,
        };
        unsafe {
            call_thunk4(
                ctx.thunk,
                cpath.as_ptr() as usize as u64,
                stat as *const StatArm64 as usize as u64,
                typeflag as u64,
                &mut buf as *mut FtwBuffer as usize as u64,
            )
        }
    } else {
        unsafe {
            call_thunk3(
                ctx.thunk,
                cpath.as_ptr() as usize as u64,
                stat as *const StatArm64 as usize as u64,
                typeflag as u64,
            )
        }
    }
}

/// Interpret a callback return code. Ok(flow) continues; Err(code) stops with code.
fn ftw_control(rc: c_int, ctx: &FtwCtx) -> Result<Flow, c_int> {
    if ctx.action_retval {
        match rc {
            FTW_CONTINUE => Ok(Flow::Continue),
            FTW_STOP => Err(FTW_STOP),
            FTW_SKIP_SUBTREE => Ok(Flow::Continue), // handled by caller for dirs
            FTW_SKIP_SIBLINGS => Ok(Flow::SkipSiblings),
            other => Err(other),
        }
    } else if rc != 0 {
        Err(rc)
    } else {
        Ok(Flow::Continue)
    }
}

fn ftw_visit(path: &[u8], level: usize, ctx: &FtwCtx) -> Result<Flow, c_int> {
    let pathbuf = PathBuf::from(<OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(path));
    let lmeta = match std::fs::symlink_metadata(&pathbuf) {
        Ok(m) => m,
        Err(e) => {
            let code = e.raw_os_error().unwrap_or(5);
            set_errno(code);
            let zero = StatArm64::default();
            let rc = ftw_invoke(ctx, path, &zero, FTW_NS, level);
            return ftw_control(rc, ctx);
        }
    };
    let is_link = lmeta.file_type().is_symlink();
    let (stat, mut typeflag, is_dir_entry) = if is_link && ctx.phys {
        (stat_from_metadata(&lmeta), FTW_SL, false)
    } else if is_link {
        match std::fs::metadata(&pathbuf) {
            Ok(m) => {
                let isdir = m.is_dir();
                (
                    stat_from_metadata(&m),
                    if isdir { FTW_D } else { FTW_F },
                    isdir,
                )
            }
            Err(_) => (stat_from_metadata(&lmeta), FTW_SLN, false),
        }
    } else {
        let isdir = lmeta.is_dir();
        (
            stat_from_metadata(&lmeta),
            if isdir { FTW_D } else { FTW_F },
            isdir,
        )
    };

    // Open the directory before reporting it so unreadable directories get
    // FTW_DNR (matching ftw/nftw semantics).
    let mut dir = None;
    if is_dir_entry && ctx.descend {
        match std::fs::read_dir(&pathbuf) {
            Ok(rd) => dir = Some(rd),
            Err(e) => {
                set_errno(e.raw_os_error().unwrap_or(13));
                typeflag = FTW_DNR;
            }
        }
    }

    let mut skip_subtree = false;
    if !(ctx.depth && is_dir_entry) {
        let rc = ftw_invoke(ctx, path, &stat, typeflag, level);
        match ftw_control(rc, ctx) {
            Ok(Flow::Continue) => {
                if ctx.action_retval && rc == FTW_SKIP_SUBTREE {
                    skip_subtree = true;
                }
            }
            Ok(Flow::SkipSiblings) => return Ok(Flow::SkipSiblings),
            Err(c) => return Err(c),
        }
    }

    if let Some(rd) = dir.take() {
        if !skip_subtree {
            for ent in rd {
                let Ok(ent) = ent else { continue };
                use std::os::unix::ffi::OsStrExt;
                let name = ent.file_name();
                let mut child = path.to_vec();
                if child.last() != Some(&b'/') {
                    child.push(b'/');
                }
                child.extend_from_slice(name.as_bytes());
                // FTW_MOUNT: do not descend into a different filesystem.
                let mut off_mount_dir = false;
                if let Some(root_dev) = ctx.root_dev {
                    if let Ok(m) = std::fs::symlink_metadata(PathBuf::from(
                        <OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(&child),
                    )) {
                        use std::os::unix::fs::MetadataExt;
                        if m.dev() != root_dev && m.is_dir() {
                            off_mount_dir = true;
                        }
                    }
                }
                let flow = if off_mount_dir {
                    let sub = FtwCtx {
                        thunk: ctx.thunk,
                        nftw: ctx.nftw,
                        phys: ctx.phys,
                        depth: ctx.depth,
                        action_retval: ctx.action_retval,
                        root_dev: ctx.root_dev,
                        descend: false,
                    };
                    ftw_visit(&child, level + 1, &sub)?
                } else {
                    ftw_visit(&child, level + 1, ctx)?
                };
                match flow {
                    Flow::Continue => {}
                    Flow::SkipSiblings => break,
                }
            }
        }
    }

    if ctx.depth && is_dir_entry {
        let post_type = if typeflag == FTW_DNR { FTW_DNR } else { FTW_DP };
        let rc = ftw_invoke(ctx, path, &stat, post_type, level);
        match ftw_control(rc, ctx) {
            Ok(Flow::Continue) => {}
            Ok(Flow::SkipSiblings) => return Ok(Flow::SkipSiblings),
            Err(c) => return Err(c),
        }
    }
    Ok(Flow::Continue)
}

fn ftw_common(path: *const c_char, func: u64, flags: c_int, nftw: bool) -> c_int {
    if path.is_null() {
        set_errno(EINVAL);
        return -1;
    }
    let thunk = thunk_for(func, if nftw { "nftw callback" } else { "ftw callback" });
    if thunk == 0 {
        set_errno(EINVAL);
        return -1;
    }
    let bytes = unsafe { CStr::from_ptr(path) }.to_bytes().to_vec();
    let phys = flags & FTW_PHYS != 0;
    let rootbuf = PathBuf::from(<OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(&bytes));
    let root_dev = if flags & FTW_MOUNT != 0 {
        std::fs::symlink_metadata(&rootbuf)
            .ok()
            .map(|m| {
                use std::os::unix::fs::MetadataExt;
                m.dev()
            })
    } else {
        None
    };
    let ctx = FtwCtx {
        thunk,
        nftw,
        phys,
        depth: flags & FTW_DEPTH != 0,
        action_retval: flags & FTW_ACTIONRETVAL != 0,
        root_dev,
        descend: true,
    };
    match ftw_visit(&bytes, 0, &ctx) {
        Ok(_) => 0,
        Err(code) => code,
    }
}

extern "C" fn cb_ftw(path: *const c_char, func: u64, _nopenfd: c_int) -> c_int {
    ftw_common(path, func, 0, false)
}

extern "C" fn cb_nftw(
    path: *const c_char,
    func: u64,
    _nopenfd: c_int,
    flags: c_int,
) -> c_int {
    ftw_common(path, func, flags, true)
}

// ---------------------------------------------------------------------------
// dl_iterate_phdr
// ---------------------------------------------------------------------------

/// Bionic/glibc `struct dl_phdr_info` (identical 64-bit layout).
#[repr(C)]
struct DlPhdrInfo {
    addr: u64,
    name: *const std::ffi::c_char,
    phdr: u64,
    phnum: u16,
    adds: u64,
    subs: u64,
    tls_modid: usize,
    tls_data: *mut c_void,
}

extern "C" fn cb_dl_iterate_phdr(callback: u64, data: *mut c_void) -> c_int {
    let cb: Option<PhdrCb> = cb_fn(callback, "dl_iterate_phdr callback");
    // The guest's own unwinder/loader code must see the guest (AArch64) modules loaded by the
    // bridge; the host's dl_iterate_phdr only knows about host libraries.
    if let Some(f) = cb {
        let mods = tachyon_bridge::elf::guest_modules();
        let names: Vec<std::ffi::CString> = mods
            .iter()
            .map(|m| std::ffi::CString::new(m.path.clone()).unwrap_or_default())
            .collect();
        let n = mods.len() as u64;
        for (i, m) in mods.iter().enumerate() {
            let mut info = DlPhdrInfo {
                addr: m.base,
                name: names[i].as_ptr(),
                phdr: m.phdr,
                phnum: m.phnum,
                adds: n,
                subs: 0,
                tls_modid: 0,
                tls_data: std::ptr::null_mut(),
            };
            let r = unsafe { f(&mut info as *mut DlPhdrInfo as *mut c_void, std::mem::size_of::<DlPhdrInfo>(), data) };
            if r != 0 {
                return r;
            }
        }
    }
    unsafe { dl_iterate_phdr(cb, data) }
}

// ---------------------------------------------------------------------------
// Name -> wrapper address
// ---------------------------------------------------------------------------

pub fn lookup(name: &str) -> Option<u64> {
    let f: usize = match name {
        "qsort" => cb_qsort as *const () as usize,
        "qsort_r" => cb_qsort_r as *const () as usize,
        "bsearch" => cb_bsearch as *const () as usize,
        "lsearch" => cb_lsearch as *const () as usize,
        "lfind" => cb_lfind as *const () as usize,

        "__system_property_read_callback" => cb_property_read_callback as *const () as usize,
        "__system_property_foreach" => cb_property_foreach as *const () as usize,
        "atexit" => cb_atexit as *const () as usize,
        "timer_create" => cb_timer_create as *const () as usize,
        "at_quick_exit" => cb_at_quick_exit as *const () as usize,
        "__cxa_atexit" => cb_cxa_atexit as *const () as usize,
        "__cxa_thread_atexit_impl" => cb_cxa_thread_atexit_impl as *const () as usize,
        "on_exit" => cb_on_exit as *const () as usize,

        "pthread_create" => cb_pthread_create as *const () as usize,
        "pthread_once" => cb_pthread_once as *const () as usize,
        "pthread_key_create" => cb_pthread_key_create as *const () as usize,
        "pthread_atfork" => cb_pthread_atfork as *const () as usize,
        "__register_atfork" => cb_register_atfork as *const () as usize,
        "__pthread_cleanup_push"
        | "_pthread_cleanup_push"
        | "pthread_cleanup_push" => cb_pthread_cleanup_push as *const () as usize,
        "__pthread_cleanup_pop"
        | "_pthread_cleanup_pop"
        | "pthread_cleanup_pop" => cb_pthread_cleanup_pop as *const () as usize,

        "signal" | "bsd_signal" | "sysv_signal" => cb_signal as *const () as usize,
        "sigaction" | "sigaction64" => cb_sigaction as *const () as usize,

        "tsearch" => cb_tsearch as *const () as usize,
        "tfind" => cb_tfind as *const () as usize,
        "tdelete" => cb_tdelete as *const () as usize,
        "twalk" => cb_twalk as *const () as usize,
        "twalk_r" => cb_twalk_r as *const () as usize,
        "tdestroy" => cb_tdestroy as *const () as usize,

        "scandir" => cb_scandir as *const () as usize,
        "scandir64" => cb_scandir64 as *const () as usize,
        "scandirat" => cb_scandirat as *const () as usize,
        "scandirat64" => cb_scandirat64 as *const () as usize,
        "glob" => cb_glob as *const () as usize,
        "glob64" => cb_glob64 as *const () as usize,
        "globfree" => cb_globfree as *const () as usize,
        "globfree64" => cb_globfree64 as *const () as usize,
        "fts_open" => cb_fts_open as *const () as usize,

        "ftw" | "ftw64" => cb_ftw as *const () as usize,
        "nftw" | "nftw64" => cb_nftw as *const () as usize,

        "dl_iterate_phdr" => cb_dl_iterate_phdr as *const () as usize,
        _ => return None,
    };
    Some(f as u64)
}
