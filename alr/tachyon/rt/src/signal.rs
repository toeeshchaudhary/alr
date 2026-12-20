//! Signal handling: SIGSEGV/SIGBUS/SIGILL/SIGFPE via `sigaction`.
//!
//! Responsibilities:
//! * Catch write faults on guest code pages we write-protected, invalidate all
//!   translated blocks on that page, restore the page's write permission, and
//!   resume the faulting instruction.
//! * Expose faulting address, host RIP and a mutable `ucontext_t` to an
//!   optional user fault hook (which can modify registers or skip instructions).
//! * Map the host RIP back to a guest PC via the block registry.
//! * Chain to any previously installed signal handler if unhandled.

use crate::libc::*;
use crate::registry::{GuestLocation, PAGE_FLAG_PROTECTED};
use crate::runtime::{RuntimeCore, FAULT_HANDLED};
use crate::RtError;
use core::cell::Cell;
use core::ffi::c_int;
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU64, AtomicUsize, Ordering};

/// The four signals installed by this crate.
pub const SIGNALS: [c_int; 4] = [SIGSEGV, SIGBUS, SIGILL, SIGFPE];

/// `FaultSummary::handled_by` values.
pub const HANDLED_BY_PAGE_INVALIDATION: u64 = 1;
pub const HANDLED_BY_HOOK: u64 = 2;
pub const HANDLED_BY_FALLBACK: u64 = 3;

/// Handle to the currently installed runtime (used by the signal handler).
static ACTIVE_RT: AtomicPtr<RuntimeCore> = AtomicPtr::new(core::ptr::null_mut());

// ---------------------------------------------------------------------------
// Last fault record (lock-free seqlock snapshot)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultSummary {
    pub signal: i32,
    pub fault_addr: u64,
    pub host_rip: u64,
    pub guest_pc: u64,
    pub has_guest: bool,
    pub block_start: u64,
    pub block_end: u64,
    pub host_offset: u64,
    pub block_alive: bool,
    pub handled_by: u64,
}

struct LastFault {
    seq: AtomicU64,
    signal: AtomicI32,
    fault_addr: AtomicU64,
    host_rip: AtomicU64,
    has_guest: AtomicU64,
    guest_pc: AtomicU64,
    block_start: AtomicU64,
    block_end: AtomicU64,
    host_offset: AtomicU64,
    block_alive: AtomicU64,
    handled_by: AtomicU64,
}

static LAST_FAULT: LastFault = LastFault {
    seq: AtomicU64::new(0),
    signal: AtomicI32::new(0),
    fault_addr: AtomicU64::new(0),
    host_rip: AtomicU64::new(0),
    has_guest: AtomicU64::new(0),
    guest_pc: AtomicU64::new(0),
    block_start: AtomicU64::new(0),
    block_end: AtomicU64::new(0),
    host_offset: AtomicU64::new(0),
    block_alive: AtomicU64::new(0),
    handled_by: AtomicU64::new(0),
};

fn record_fault(
    sig: i32,
    addr: u64,
    rip: u64,
    loc: Option<GuestLocation>,
    handled_by: u64,
) {
    let seq = LAST_FAULT.seq.fetch_add(1, Ordering::AcqRel);
    LAST_FAULT.signal.store(sig, Ordering::Relaxed);
    LAST_FAULT.fault_addr.store(addr, Ordering::Relaxed);
    LAST_FAULT.host_rip.store(rip, Ordering::Relaxed);
    match loc {
        Some(l) => {
            LAST_FAULT.has_guest.store(1, Ordering::Relaxed);
            LAST_FAULT.guest_pc.store(l.guest_pc, Ordering::Relaxed);
            LAST_FAULT.block_start.store(l.host_start, Ordering::Relaxed);
            LAST_FAULT.block_end.store(l.host_end, Ordering::Relaxed);
            LAST_FAULT.host_offset.store(l.offset, Ordering::Relaxed);
            LAST_FAULT
                .block_alive
                .store(l.alive as u64, Ordering::Relaxed);
        }
        None => {
            LAST_FAULT.has_guest.store(0, Ordering::Relaxed);
            LAST_FAULT.guest_pc.store(0, Ordering::Relaxed);
            LAST_FAULT.block_start.store(0, Ordering::Relaxed);
            LAST_FAULT.block_end.store(0, Ordering::Relaxed);
            LAST_FAULT.host_offset.store(0, Ordering::Relaxed);
            LAST_FAULT.block_alive.store(0, Ordering::Relaxed);
        }
    }
    LAST_FAULT.handled_by.store(handled_by, Ordering::Relaxed);
    LAST_FAULT.seq.store(seq.wrapping_add(1), Ordering::Release);
}

/// Snapshot of the most recent fault handled by the runtime, if any.
pub fn last_fault() -> Option<FaultSummary> {
    for _ in 0..8 {
        let s1 = LAST_FAULT.seq.load(Ordering::Acquire);
        if s1 == 0 {
            return None;
        }
        if s1 & 1 != 0 {
            continue;
        }
        let summary = FaultSummary {
            signal: LAST_FAULT.signal.load(Ordering::Relaxed),
            fault_addr: LAST_FAULT.fault_addr.load(Ordering::Relaxed),
            host_rip: LAST_FAULT.host_rip.load(Ordering::Relaxed),
            guest_pc: LAST_FAULT.guest_pc.load(Ordering::Relaxed),
            has_guest: LAST_FAULT.has_guest.load(Ordering::Relaxed) != 0,
            block_start: LAST_FAULT.block_start.load(Ordering::Relaxed),
            block_end: LAST_FAULT.block_end.load(Ordering::Relaxed),
            host_offset: LAST_FAULT.host_offset.load(Ordering::Relaxed),
            block_alive: LAST_FAULT.block_alive.load(Ordering::Relaxed) != 0,
            handled_by: LAST_FAULT.handled_by.load(Ordering::Relaxed),
        };
        let s2 = LAST_FAULT.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Some(summary);
        }
    }
    // Writer racing for too long: return a relaxed best-effort snapshot.
    Some(FaultSummary {
        signal: LAST_FAULT.signal.load(Ordering::Relaxed),
        fault_addr: LAST_FAULT.fault_addr.load(Ordering::Relaxed),
        host_rip: LAST_FAULT.host_rip.load(Ordering::Relaxed),
        guest_pc: LAST_FAULT.guest_pc.load(Ordering::Relaxed),
        has_guest: LAST_FAULT.has_guest.load(Ordering::Relaxed) != 0,
        block_start: LAST_FAULT.block_start.load(Ordering::Relaxed),
        block_end: LAST_FAULT.block_end.load(Ordering::Relaxed),
        host_offset: LAST_FAULT.host_offset.load(Ordering::Relaxed),
        block_alive: LAST_FAULT.block_alive.load(Ordering::Relaxed) != 0,
        handled_by: LAST_FAULT.handled_by.load(Ordering::Relaxed),
    })
}

/// Reset the last-fault record to "none".
pub fn clear_last_fault() {
    LAST_FAULT.seq.store(0, Ordering::Release);
}

// ---------------------------------------------------------------------------
// FaultContext exposed to the user hook
// ---------------------------------------------------------------------------

/// Argument passed to a [`FaultHook`]. `FaultHook` may inspect and modify the
/// `ucontext` (e.g. change RIP or registers) and return `FAULT_HANDLED`.
#[repr(C)]
pub struct FaultContext {
    pub signal: i32,
    _pad: i32,
    pub fault_addr: u64,
    pub host_rip: u64,
    /// Guest PC mapped from `host_rip`, or `u64::MAX` if the fault was not in
    /// a registered block.
    pub guest_pc: u64,
    pub block_start: u64,
    pub block_end: u64,
    pub host_offset: u64,
    pub siginfo: *const SigInfo,
    pub ucontext: *mut UContext,
}

impl FaultContext {
    #[inline]
    pub fn has_guest(&self) -> bool {
        self.guest_pc != u64::MAX
    }
    /// Mutable access to the saved signal context (linux x86-64 `ucontext_t`).
    #[inline]
    pub unsafe fn uc(&mut self) -> &mut UContext {
        &mut *self.ucontext
    }
    #[inline]
    pub fn rip(&self) -> u64 {
        if self.ucontext.is_null() {
            0
        } else {
            unsafe { (*self.ucontext).rip() }
        }
    }
    #[inline]
    pub fn set_rip(&mut self, rip: u64) {
        if !self.ucontext.is_null() {
            unsafe { (*self.ucontext).set_rip(rip) }
        }
    }
    #[inline]
    pub fn skip(&mut self, n: u64) {
        let r = self.rip();
        self.set_rip(r.wrapping_add(n));
    }
    #[inline]
    pub fn reg(&self, idx: usize) -> u64 {
        if self.ucontext.is_null() {
            0
        } else {
            unsafe { (*self.ucontext).reg(idx) }
        }
    }
    #[inline]
    pub fn set_reg(&mut self, idx: usize, v: u64) {
        if !self.ucontext.is_null() {
            unsafe { (*self.ucontext).set_reg(idx, v) }
        }
    }
}

/// Hook invoked for faults that are not guest code-page write protections.
/// Return `FAULT_HANDLED` (0) to resume from the (possibly modified) ucontext,
/// or `FAULT_FALLBACK` (1) to chain to the previous signal handler.
pub type FaultHook = extern "C" fn(*mut FaultContext) -> i32;

// ---------------------------------------------------------------------------
// SignalState stored inside RuntimeCore
// ---------------------------------------------------------------------------

pub struct SignalState {
    installed: AtomicBool,
    hook: AtomicUsize,
    /// Previous dispositions saved at install time (indexed like SIGNALS).
    old_actions: core::cell::UnsafeCell<[SigAction; 4]>,
}

unsafe impl Sync for SignalState {}

impl SignalState {
    pub const fn new() -> Self {
        SignalState {
            installed: AtomicBool::new(false),
            hook: AtomicUsize::new(0),
            old_actions: core::cell::UnsafeCell::new([SigAction::empty(); 4]),
        }
    }

    #[inline]
    pub fn is_installed(&self) -> bool {
        self.installed.load(Ordering::Acquire)
    }

    pub fn set_hook(&self, hook: Option<FaultHook>) {
        self.hook
            .store(hook.map(|f| f as usize).unwrap_or(0), Ordering::Release);
    }

    #[inline]
    pub fn hook_ptr(&self) -> usize {
        self.hook.load(Ordering::Acquire)
    }

    /// Install handlers for SIGSEGV, SIGBUS, SIGILL, SIGFPE.
    pub fn install(&self, core: &RuntimeCore) -> Result<(), RtError> {
        if self.installed.swap(true, Ordering::AcqRel) {
            return Err(RtError::AlreadyInstalled);
        }
        // Publish the active runtime before installing handlers.
        ACTIVE_RT.store(core as *const RuntimeCore as *mut RuntimeCore, Ordering::Release);
        for (i, &sig) in SIGNALS.iter().enumerate() {
            let mut act = SigAction::empty();
            act.sa_handler = tachyon_signal_handler as *const () as usize;
            act.sa_flags = SA_SIGINFO;
            let mut old = SigAction::empty();
            let r = unsafe { sigaction(sig, &act, &mut old) };
            if r != 0 {
                let e = errno();
                // Roll back the signals already installed.
                for (j, &s) in SIGNALS.iter().enumerate().take(i) {
                    let prev = unsafe { (*self.old_actions.get())[j] };
                    unsafe {
                        sigaction(s, &prev, core::ptr::null_mut());
                    }
                }
                ACTIVE_RT.store(core::ptr::null_mut(), Ordering::Release);
                self.installed.store(false, Ordering::Release);
                return Err(RtError::Os(e));
            }
            unsafe {
                (*self.old_actions.get())[i] = old;
            }
        }
        Ok(())
    }

    /// Restore the previous handlers.
    pub fn uninstall(&self, _core: &RuntimeCore) {
        if !self.installed.swap(false, Ordering::AcqRel) {
            return;
        }
        ACTIVE_RT.store(core::ptr::null_mut(), Ordering::Release);
        for (i, &sig) in SIGNALS.iter().enumerate() {
            let old = unsafe { (*self.old_actions.get())[i] };
            unsafe {
                sigaction(sig, &old, core::ptr::null_mut());
            }
        }
    }
}

impl Default for SignalState {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// Handler
// ---------------------------------------------------------------------------

thread_local! {
    static IN_HANDLER: Cell<bool> = const { Cell::new(false) };
}

extern "C" fn tachyon_signal_handler(sig: c_int, info: *mut SigInfo, uctx: *mut UContext) {
    let rt_ptr = ACTIVE_RT.load(Ordering::Acquire);
    if rt_ptr.is_null() {
        return;
    }
    let rt = unsafe { &*rt_ptr };
    let nested = IN_HANDLER.with(|c| {
        let v = c.get();
        c.set(true);
        v
    });
    if nested {
        unsafe {
            chain(rt, sig, info, uctx);
        }
        return;
    }
    handle_fault(rt, sig, info, uctx);
    IN_HANDLER.with(|c| c.set(false));
}

fn signal_index(sig: c_int) -> Option<usize> {
    SIGNALS.iter().position(|&s| s == sig)
}

/// Chain to the previous signal handler saved at install time.
unsafe fn chain(rt: &RuntimeCore, sig: c_int, info: *mut SigInfo, uctx: *mut UContext) {
    let Some(idx) = signal_index(sig) else { return };
    let old = (*rt.signal.old_actions.get())[idx];
    let h = old.sa_handler;
    if h == SIG_IGN {
        return;
    }
    if h == SIG_DFL {
        // Restore default disposition and return: the faulting instruction
        // re-executes and the process takes the default action.
        let dfl = SigAction::empty();
        sigaction(sig, &dfl, core::ptr::null_mut());
        return;
    }
    if old.sa_flags & SA_SIGINFO != 0 {
        let f: extern "C" fn(c_int, *mut SigInfo, *mut UContext) = core::mem::transmute(h);
        f(sig, info, uctx);
    } else {
        let f: extern "C" fn(c_int) = core::mem::transmute(h);
        f(sig);
    }
}

fn handle_fault(rt: &RuntimeCore, sig: c_int, info: *mut SigInfo, uctx: *mut UContext) {
    let (addr, rip, err) = if !uctx.is_null() {
        let uc = unsafe { &*uctx };
        let a = if !info.is_null() {
            unsafe { (*info).addr() }
        } else {
            uc.cr2()
        };
        (a, uc.rip(), uc.err())
    } else {
        (0, 0, 0)
    };

    rt.stats.faults_total.fetch_add(1, Ordering::Relaxed);

    // Map host RIP -> guest block (even before handling; always useful).
    let loc = rt.registry.find_host(rip);

    // 1) Guest code page write protection?
    //    A real hardware write fault has bit 1 set in the page-fault error code.
    if sig == SIGSEGV && (err & 2) != 0 && addr != 0 {
        let page_num = addr >> 12;
        if let Some(entry) = rt.pages.find(page_num) {
            if entry.flags.load(Ordering::Acquire) & PAGE_FLAG_PROTECTED != 0 {
                rt.invalidate_page_entry(page_num, entry);
                rt.stats.guest_write_faults.fetch_add(1, Ordering::Relaxed);
                record_fault(
                    sig,
                    addr,
                    rip,
                    loc,
                    HANDLED_BY_PAGE_INVALIDATION,
                );
                return;
            }
        }
    }

    // 2) User fault hook.
    let hp = rt.signal.hook_ptr();
    if hp != 0 {
        let mut fc = FaultContext {
            signal: sig,
            _pad: 0,
            fault_addr: addr,
            host_rip: rip,
            guest_pc: loc.map(|l| l.guest_pc).unwrap_or(u64::MAX),
            block_start: loc.map(|l| l.host_start).unwrap_or(0),
            block_end: loc.map(|l| l.host_end).unwrap_or(0),
            host_offset: loc.map(|l| l.offset).unwrap_or(0),
            siginfo: info,
            ucontext: uctx,
        };
        let f: FaultHook = unsafe { core::mem::transmute(hp) };
        let action = f(&mut fc);
        if action == FAULT_HANDLED {
            rt.stats.hook_faults.fetch_add(1, Ordering::Relaxed);
            record_fault(sig, addr, rip, loc, HANDLED_BY_HOOK);
            return;
        }
    }

    // 3) Unhandled: chain to previous handler / default.
    rt.stats.fallback_faults.fetch_add(1, Ordering::Relaxed);
    record_fault(sig, addr, rip, loc, HANDLED_BY_FALLBACK);
    unsafe {
        chain(rt, sig, info, uctx);
    }
}
