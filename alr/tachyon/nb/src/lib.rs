//! libtachyon.so: the Android native bridge. Loads ARM64 libraries (via tachyon-bridge) and
//! runs their code on the Tachyon interpreter (tachyon-core).
//!
//! ART opens this library by name (`-XX:NativeBridge=libtachyon.so` or `ro.dalvik.vm.native.bridge`),
//! reads the exported `NativeBridgeItf`, and every guest call lands in [`Interp`].

use std::ffi::c_void;
use std::io::Write;
use tachyon_bridge as bridge;
use tachyon_bridge::executor::{CallInfo, CallKind, Executor, HostArgs, HostRet};
use tachyon_core::Machine;

/// Opt-in trace: only writes if /data/tachyon-bridge.log already exists.
fn trace(msg: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open("/data/tachyon-bridge.log") {
        let _ = writeln!(f, "[tachyon] {msg}");
    }
}

/// TACHYON_TRACE_CALLS=1: log every guest call with its result (megabytes per second).
fn trace_calls() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("TACHYON_TRACE_CALLS").is_some())
}

static GUEST_CODE: std::sync::RwLock<Vec<(u64, u64)>> = std::sync::RwLock::new(Vec::new());

/// Whether a function pointer leads into an ARM64 library rather than to host code.
pub(crate) fn is_guest_code(addr: u64) -> bool {
    GUEST_CODE.read().unwrap_or_else(|e| e.into_inner()).iter().any(|&(start, end)| start <= addr && addr < end)
}

mod diag;
mod jni_va;
mod jumps;
mod va_format;
mod overrides;
mod heap;
mod overrides_abi;
pub mod overrides_cb;
pub mod overrides_ndk;

pub(crate) struct Interp;

impl Interp {
    /// Turn a guest function address into a host-callable SysV thunk.  Used by
    /// callback wrappers (qsort comparators, pthread start routines, ...).
    pub(crate) fn make_thunk(entry: u64, name: &str) -> Result<u64, String> {
        use std::sync::Arc;
        let ctx = tachyon_bridge::thunk::TrampolineCtx {
            executor: Arc::new(Interp),
            handle: std::ptr::null_mut(),
            entry,
            name: name.to_string(),
            shorty: String::new(),
            len: 0,
            jni_call_type: tachyon_bridge::abi::JNI_CALL_TYPE_REGULAR,
            kind: CallKind::Callback,
        };
        let p = tachyon_bridge::thunk::make_trampoline(ctx)?;
        Ok(p as usize as u64)
    }

    fn run(&self, entry: u64, x: [u64; 8], v: [u128; 8], stack: &[u64], what: &str) -> (u64, u128) {
        // One Machine (stack, JIT, code cache) per host thread, reused across calls so hot guest
        // code stays translated and the guest's TLS block is stable. Re-entrant calls (a guest
        // callback invoked while another guest call is on this thread's stack) take another one
        // from the pool and share the thread's TLS.
        prepare_thread();
        diag::start_stall_dumper();
        let mut m = POOL.with(|p| p.borrow_mut().pop()).unwrap_or_else(|| {
            let mut m = Machine::new(bridge::is_bridge_function_pointer);
            if std::path::Path::new("/data/tachyon-nojit").exists() {
                m.use_interpreter(true);
            }
            m.tpidr_el0 = THREAD_TLS.with(|t| t.get());
            m
        });
        let result = m.call(entry, x, v, stack);
        let steps = m.steps;
        THREAD_TLS.with(|t| {
            if t.get() == 0 {
                t.set(m.tpidr_el0);
            }
        });
        POOL.with(|p| p.borrow_mut().push(m));
        match result {
            Ok(r) => {
                if trace_calls() {
                    trace(&format!("{what}: entry={entry:#x} -> x0={:#x} ({steps} blocks)", r.x0));
                }
                (r.x0, r.v0)
            }
            Err(fault) => {
                trace(&format!("{what}: entry={entry:#x} FAULT {fault:?}"));
                (0, 0)
            }
        }
    }
}

thread_local! {
    static POOL: std::cell::RefCell<Vec<Machine>> = const { std::cell::RefCell::new(Vec::new()) };
    static THREAD_TLS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// This thread's guest TLS block address, or 0 before its first guest call.
pub(crate) fn thread_tls() -> u64 {
    THREAD_TLS.with(|t| t.get())
}

/// Once per thread, before its first guest code: a game's garbage collector cannot know the thread
/// yet, so nothing here can wait for a thread it has stopped.
fn prepare_thread() {
    thread_local!(static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    if DONE.with(|d| d.replace(true)) {
        return;
    }
    tachyon_core::prepare_thread();
    diag::prepare_thread();
    overrides_abi::prepare_thread();
    overrides_cb::prepare_thread();
    crash::ensure_altstack();
}

impl Interp {
    /// YouTube registers its `elements.interfaces.*` natives from `JNI_OnLoad_libelements2` (exported by
    /// libgoogle3), reached through libelements2.so, which the app's Java code never loads here.
    /// Run it right after libelements' own `JNI_OnLoad`. ALR_ELEMENTS2=0 disables.
    fn load_elements2(&self, x: [u64; 8]) {
        if std::env::var("ALR_ELEMENTS2").as_deref() == Ok("0") {
            return;
        }
        let Some(Ok(h)) = tachyon_bridge::guest_dlopen("libgoogle3.so", 2) else { return };
        let Some(entry) = tachyon_bridge::guest_dlsym(h, "JNI_OnLoad_libelements2") else { return };
        let (r, _) = self.run(entry, x, [0; 8], &[0; 6], "JNI_OnLoad_libelements2");
        trace(&format!("[elements2] JNI_OnLoad_libelements2 -> {r:#x}"));
    }
}

impl Executor for Interp {
    fn invoke(&self, call: &CallInfo<'_>, args: &HostArgs) -> HostRet {
        // SysV -> AAPCS64: six integer registers map to x0..x5; SysV stack words continue with
        // the integer arguments (x6, x7) and then genuine stack arguments.
        let host_stack = (args.stack_ptr + 8) as *const u64;
        let word = |i: usize| unsafe { std::ptr::read(host_stack.add(i)) };
        let mut x = [0u64; 8];
        x[..6].copy_from_slice(&args.gpr);
        x[6] = word(0);
        x[7] = word(1);
        // JNI methods can take dozens of arguments (jni_zero thunks); forward a generous run of stack words.
        // Reading past the real arguments is harmless: it is the caller's own stack.
        let extra: Vec<u64> = (2..34).map(word).collect();
        let mut v = [0u128; 8];
        for i in 0..8 {
            v[i] = args.xmm[i][0] as u128 | ((args.xmm[i][1] as u128) << 64);
        }
        // Learn the host JNI table (JavaVM* for JNI_OnLoad, JNIEnv* for native methods) so the
        // va_list variants of the JNI calls can be translated.
        if call.kind != CallKind::Callback {
            jni_va::learn(call.kind == CallKind::JniOnLoad, x[0]);
        }
        if call.kind == CallKind::JniOnLoad {
            let slot6 = if x[0] != 0 { unsafe { *(*(x[0] as *const *const u64)).add(6) } } else { 0 };
            trace(&format!("JNI_OnLoad {} vm={:#x} GetEnv={slot6:#x}", diag::describe(call.entry), x[0]));
        }
        let (x0, v0) = self.run(call.entry, x, v, &extra, call.name);
        if call.kind == CallKind::JniOnLoad && diag::describe(call.entry).starts_with("libelements.so+") {
            self.load_elements2(x);
        }
        if call.name == "ANativeActivity_onCreate" {
            wrap_activity_callbacks(x[0]);
        }
        HostRet { rax: x0, xmm0: [v0 as u64, (v0 >> 64) as u64] }
    }

    fn run_init(&self, _handle: *mut c_void, func: u64) -> Result<(), String> {
        self.run(func, [0; 8], [0; 8], &[], "init");
        Ok(())
    }
}

/// Crash reporter: logs the fault and the last guest CPU state of the crashing thread to the
/// bridge log (async-signal-safe: raw write(2), no allocation).
mod crash {
    use std::ffi::c_void;
    static mut FD: i32 = -1;

    extern "C" {
        fn sigaction(sig: i32, act: *const SigAction, old: *mut SigAction) -> i32;
        fn open(path: *const u8, flags: i32, ...) -> i32;
        fn write(fd: i32, buf: *const c_void, n: usize) -> isize;
        fn read(fd: i32, buf: *mut c_void, n: usize) -> isize;
        fn close(fd: i32) -> i32;
        fn prctl(op: i32, a: usize, b: usize, c: usize, d: usize) -> i32;
        fn dlsym(h: *mut c_void, name: *const u8) -> *mut c_void;
    }
    #[repr(C)]
    struct SigAction {
        handler: usize,
        mask: [u64; 16],
        flags: i32,
        restorer: usize,
    }

    fn put(s: &[u8]) {
        unsafe { write(FD, s.as_ptr() as *const c_void, s.len()) };
    }
    fn hex(v: u64) {
        let mut b = [0u8; 18];
        b[0] = b'0';
        b[1] = b'x';
        for i in 0..16 {
            let n = ((v >> (60 - 4 * i)) & 0xF) as u8;
            b[2 + i] = if n < 10 { b'0' + n } else { b'a' + n - 10 };
        }
        put(&b);
    }

    /// Print the /proc/self/maps line containing `addr` (crash diagnostics; not signal-safe but
    /// we are dying anyway).
    unsafe fn print_map_for(addr: u64) {
        let fd = open(b"/proc/self/maps\0".as_ptr(), 0);
        if fd < 0 {
            return;
        }
        static mut BUF: [u8; 1 << 20] = [0; 1 << 20];
        let mut n = 0usize;
        loop {
            let r = read(fd, (&raw mut BUF as *mut u8).add(n) as *mut c_void, (1 << 20) - n);
            if r <= 0 {
                break;
            }
            n += r as usize;
        }
        close(fd);
        let buf = std::slice::from_raw_parts(&raw const BUF as *const u8, n);
        for line in buf.split(|&b| b == b'\n') {
            let mut parts = line.split(|&b| b == b' ');
            let Some(range) = parts.next() else { continue };
            let mut it = range.split(|&b| b == b'-');
            let (Some(a), Some(b)) = (it.next(), it.next()) else { continue };
            let p = |h: &[u8]| h.iter().fold(0u64, |acc, &c| acc * 16 + (c as char).to_digit(16).unwrap_or(0) as u64);
            if p(a) <= addr && addr < p(b) {
                put(b"[tachyon-crash] map: ");
                put(line);
                put(b"\n");
                return;
            }
        }
        put(b"[tachyon-crash] map: <unmapped>\n");
    }

    extern "C" fn handler(sig: i32, info: *const u64, uc: *const u64) -> bool {
        unsafe {
            put(b"[tachyon-crash] rip ");
            let rip = *uc.add(21); // ucontext: flags,link,stack(3) = 5 words; gregs[16] = RIP
            hex(rip);
            put(b" rsp ");
            hex(*uc.add(20));
            put(b"\n");
            print_map_for(rip);
            put(b"[tachyon-crash] signal ");
            hex(sig as u64);
            put(b" addr ");
            hex(*info.add(2)); // si_addr
            put(b"\n");
            super::trace(&format!("[tachyon-crash] host stack: {}", crate::diag::host_return_addresses(*uc.add(20))));
            let cpu = tachyon_core::jit::last_cpu();
            if !cpu.is_null() {
                let c = &*cpu;
                put(b"[tachyon-crash] guest pc ");
                hex(c.pc);
                put(b" sp ");
                hex(c.sp);
                put(b" tpidr ");
                hex(c.tpidr_el0);
                put(b" thread ");
                let mut name = [0u8; 17];
                prctl(16 /* PR_GET_NAME */, name.as_mut_ptr() as usize, 0, 0, 0);
                let n = name.iter().position(|&b| b == 0).unwrap_or(16);
                put(&name[..n]);
                put(b"\n");
                // Which guest libraries were running (file-backed maps name the .so).
                put(b"[tachyon-crash] guest pc in ");
                print_map_for(c.pc);
                // Fatal anyway: allocating here is acceptable for a readable backtrace.
                super::trace(&format!("[tachyon-crash] guest backtrace: {}", crate::diag::guest_backtrace()));
                super::trace(&format!("[tachyon-crash] guest stack: {}", crate::diag::return_addresses(c.sp)));
                // The code that ran before the fault, as mapped (it can differ from the file:
                // self-decrypting or patched code).
                let lr = c.x[30] & !3;
                if lr > 0x10000 && !crate::diag::describe(lr).starts_with("0x") {
                    let words: Vec<String> = (0..12u64).map(|i| format!("{:08x}", *((lr - 32 + 4 * i) as *const u32))).collect();
                    super::trace(&format!("[tachyon-crash] code at lr-32: {}", words.join(" ")));
                }
                for i in 0..31 {
                    put(b"  x");
                    hex(i as u64);
                    put(b" = ");
                    hex(c.x[i]);
                    put(b"\n");
                }
            }
        }
        false // not handled: let ART / the default action proceed
    }

    extern "C" fn dump_handler(_sig: i32, _info: *const u64, _uc: *const u64) -> bool {
        // SIGPWR: log this thread's guest backtrace (debugging hangs), then carry on. Not when the
        // guest uses the signal itself (Boehm GC suspends threads with it).
        if crate::overrides_cb::guest_handles(30) {
            return false;
        }
        let tid = unsafe { tid() };
        let bt = crate::diag::guest_backtrace();
        let total: u64 = tachyon_core::jit::fallback_report(usize::MAX).iter().map(|e| e.0).sum();
        let (flushes, blocks) = tachyon_core::jit::jit_counters();
        super::trace(&format!("[tachyon-stats] interpreter fallbacks so far: {total}; blocks translated {blocks}, cache flushes {flushes}"));
        for (n, w) in tachyon_core::jit::fallback_report(25) {
            super::trace(&format!("[tachyon-stats] {n:>10}  {w:08x}"));
        }
        super::trace(&format!("[tachyon-dump] tid {tid}: {bt}"));
        true
    }
    unsafe fn tid() -> i64 {
        extern "C" {
            fn gettid() -> i32;
        }
        gettid() as i64
    }

    #[repr(C)]
    struct StackT {
        sp: *mut c_void,
        flags: i32,
        size: usize,
    }
    extern "C" {
        fn sigaltstack(ss: *const StackT, old: *mut StackT) -> i32;
    }

    /// Give the calling thread an alternate signal stack so the crash reporter can run
    /// even after a stack overflow.
    pub fn ensure_altstack() {
        unsafe {
            let mut old = StackT { sp: std::ptr::null_mut(), flags: 0, size: 0 };
            if sigaltstack(std::ptr::null(), &mut old) == 0 && old.flags & 2 == 0 && !old.sp.is_null() {
                return; // already has one (e.g. a Java thread)
            }
            const SZ: usize = 128 << 10;
            let mem = Box::leak(vec![0u8; SZ].into_boxed_slice());
            let ss = StackT { sp: mem.as_mut_ptr() as *mut c_void, flags: 0, size: SZ };
            sigaltstack(&ss, std::ptr::null_mut());
        }
    }

    pub fn install() {
        unsafe {
            FD = open(b"/data/tachyon-bridge.log\0".as_ptr(), 0o2001 | 0o2000, 0o666); // O_WRONLY|O_APPEND
            if FD < 0 {
                return;
            }
            // Register with ART's libsigchain as a *special* handler so it runs before the
            // default action (plain sigaction from here bypasses sigchain).
            #[repr(C)]
            struct SigchainAction {
                f: extern "C" fn(i32, *const u64, *const u64) -> bool,
                mask: u64,
                flags: u64,
            }
            let add = dlsym(std::ptr::null_mut(), b"AddSpecialSignalHandlerFn\0".as_ptr());
            if add.is_null() {
                put(b"[tachyon-crash] libsigchain AddSpecialSignalHandlerFn not found\n");
                return;
            }
            let add: extern "C" fn(i32, *const SigchainAction) = std::mem::transmute(add);
            let act = SigchainAction { f: handler, mask: 0, flags: 0 };
            for sig in [11, 7, 4, 8, 6] {
                add(sig, &act);
            }
            // The histogram takes a global lock on every interpreter fallback: only on request.
            tachyon_core::jit::set_fallback_stats(std::env::var_os("TACHYON_STATS").is_some());
            let dump = SigchainAction { f: dump_handler, mask: 0, flags: 0 };
            add(30, &dump); // SIGPWR
        }
    }
}

/// `ANativeActivity_onCreate` fills `activity->callbacks` (an `ANativeActivityCallbacks` of 16
/// function pointers) with guest addresses that host libandroid later calls directly. Replace
/// each guest pointer with a host-callable thunk that runs it on the translator.
fn wrap_activity_callbacks(activity: u64) {
    if activity == 0 {
        return;
    }
    unsafe {
        let callbacks = *(activity as *const *mut u64);
        if callbacks.is_null() {
            return;
        }
        for i in 0..16 {
            let p = *callbacks.add(i);
            if p != 0 && bridge::is_bridge_function_pointer(p) {
                let t = overrides_cb::thunk_for(p, "ANativeActivity callback");
                if t != 0 {
                    *callbacks.add(i) = t;
                }
            }
        }
    }
    trace("wrapped ANativeActivity callbacks");
}

extern "C" fn install() {
    if std::path::Path::new("/data/tachyon-bridge.log").exists() {
        crash::install();
        trace("crash reporter installed");
    }
    bridge::set_executor(Interp);
    // Translated code calls host functions directly: it must notice when a guest library takes the place of one.
    bridge::on_code_mapped(|start, end| {
        tachyon_core::jit::invalidate_code_range(start, end - start);
        GUEST_CODE.write().unwrap_or_else(|e| e.into_inner()).push((start, end));
    });
    bridge::set_symbol_override(overrides::lookup);
    trace("installed interpreter executor");
}

// Run before ART touches the bridge, so every trampoline gets the interpreter executor.
#[used]
#[link_section = ".init_array"]
static INIT: extern "C" fn() = install;

// Keep the bridge's exported interface alive in this cdylib.
#[used]
static KEEP: &bridge::abi::NativeBridgeCallbacks = &bridge::NativeBridgeItf;
