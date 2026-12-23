//! Guest threads: shared per-process state, guest TLS blocks and `clone` thread creation.
//!
//! TACHYON runs the guest inside the host process and guest virtual addresses are the
//! host virtual addresses (identity mapping). A guest thread is therefore a host
//! [`std::thread`] running its own interpreter [`Cpu`] in the same address space, sharing
//! the `is_guest` predicate and the guest signal-handler table through [`Process`].

use crate::cpu::Cpu;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use tachyon_sys::SigactionArm64;

// clone(2) flag bits (arch-independent values, asm-generic).
pub const CLONE_VM: u64 = 0x0000_0100;
pub const CLONE_FS: u64 = 0x0000_0200;
pub const CLONE_FILES: u64 = 0x0000_0400;
pub const CLONE_SIGHAND: u64 = 0x0000_0800;
pub const CLONE_THREAD: u64 = 0x0001_0000;
pub const CLONE_SYSVSEM: u64 = 0x0004_0000;
pub const CLONE_SETTLS: u64 = 0x0008_0000;
pub const CLONE_PARENT_SETTID: u64 = 0x0010_0000;
pub const CLONE_CHILD_CLEARTID: u64 = 0x0020_0000;
pub const CLONE_CHILD_SETTID: u64 = 0x0100_0000;

/// The clone flags this implementation understands. A clone with any other flag
/// (e.g. a separate address space via `CLONE_NEWNS`, or a fork-like clone without
/// `CLONE_VM`) is reported as `-ENOSYS` rather than silently mishandled.
pub const SUPPORTED_FLAGS: u64 = CLONE_VM
    | CLONE_FS
    | CLONE_FILES
    | CLONE_SIGHAND
    | CLONE_THREAD
    | CLONE_SYSVSEM
    | CLONE_SETTLS
    | CLONE_PARENT_SETTID
    | CLONE_CHILD_CLEARTID
    | CLONE_CHILD_SETTID;

pub const ENOSYS: i64 = 38;
pub const EINVAL: i64 = 22;
pub const EFAULT: i64 = 14;

// ---------------------------------------------------------------------------
// Guest TLS block
// ---------------------------------------------------------------------------

/// Size of the per-thread guest TLS block.
pub const TLS_BLOCK_SIZE: usize = 4096;
/// Offset 0: Bionic `TLS_SLOT_SELF` — pointer to this block itself.
pub const TLS_SELF_OFFSET: usize = 0x00;
/// Offset 0x28: stack-protector canary.
pub const TLS_CANARY_OFFSET: usize = 0x28;

/// Offset of Bionic's `TLS_SLOT_THREAD_ID` (slot 1) in the guest TLS block.
pub const TLS_THREAD_ID_OFFSET: usize = 0x08;

extern "C" {
    fn pthread_self() -> usize;
}

/// A zeroed 4 KiB guest TLS block (Bionic TCB) owned by a thread.
///
/// Layout (only the slots TACHYON needs are populated; everything else stays zero):
///
/// | offset | meaning                                  |
/// |--------|------------------------------------------|
/// | 0x00   | self pointer = address of this block     |
/// | 0x08   | TLS_SLOT_THREAD_ID: the owning host thread's `pthread_self()` |
/// | 0x28   | 64-bit random stack-protector canary     |
///
/// Slot 1 must be unique and non-zero per thread: code reads it directly as the thread's
/// identity (mimalloc's `_mi_thread_id()` is `tpidr_el0[1]`, and a zero id marks a segment
/// abandoned, so every allocation took a fresh segment and memory grew without bound). The
/// host value is what Bionic itself keeps there, and what bridged `pthread_self()` returns.
/// Create the block on the thread that will use it.
pub struct GuestTls {
    block: Box<[u8; TLS_BLOCK_SIZE]>,
}

impl Default for GuestTls {
    fn default() -> Self {
        Self::new()
    }
}

impl GuestTls {
    pub fn new() -> GuestTls {
        let mut block = Box::new([0u8; TLS_BLOCK_SIZE]);
        let addr = block.as_ptr() as u64;
        unsafe {
            std::ptr::write_unaligned(block.as_mut_ptr() as *mut u64, addr);
            std::ptr::write_unaligned(block.as_mut_ptr().add(TLS_THREAD_ID_OFFSET) as *mut u64, pthread_self() as u64);
            let canary = random_u64() | 1; // never zero so a zeroed slot is detectable
            std::ptr::write_unaligned(
                block.as_mut_ptr().add(TLS_CANARY_OFFSET) as *mut u64,
                canary,
            );
        }
        GuestTls { block }
    }

    /// Guest address (`tpidr_el0`) of the block.
    pub fn addr(&self) -> u64 {
        self.block.as_ptr() as u64
    }

    /// Current value of the stack canary stored at offset 0x28.
    pub fn canary(&self) -> u64 {
        unsafe {
            std::ptr::read_unaligned(self.block.as_ptr().add(TLS_CANARY_OFFSET) as *const u64)
        }
    }
}

/// Random 64-bit value from std's OS-seeded `RandomState` plus a monotonic counter.
fn random_u64() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let c = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(c);
    h.write_u64(0x9e37_79b9_7f4a_7c15);
    h.finish()
}

// ---------------------------------------------------------------------------
// Shared per-process state
// ---------------------------------------------------------------------------

/// Sentinel for "process still running" in [`Process::exit_code`].
const NO_EXIT: i32 = i32::MIN;

/// State shared by every guest thread of a process (held behind an `Arc` by `Machine`
/// and reachable from each [`Cpu`]).
pub struct Process {
    is_guest: Box<dyn Fn(u64) -> bool + Send + Sync>,
    /// Guest-installed signal actions, indexed by signal number (1..=64). Signal delivery
    /// is a later task; handlers are recorded here and never installed in the host kernel.
    handlers: Mutex<[SigactionArm64; 65]>,
    /// Signals raised against our own process (`kill`/`tgkill` to self) awaiting delivery.
    pending: Mutex<Vec<u32>>,
    /// `exit_group` code, or `NO_EXIT` while running.
    exit_code: AtomicI32,
    /// If true (default), `exit_group` really calls the host `exit_group`, terminating the
    /// host process. Tests disable it to observe the exit code instead; other guest threads then
    /// stop at their next system call (a loop without one keeps running).
    host_exit_group: AtomicBool,
    /// Guest threads currently alive (spawned children; decremented when they finish).
    live_threads: AtomicU64,
    /// First interpreter fault seen on a spawned child thread (for diagnostics/tests).
    child_fault: Mutex<Option<String>>,
}

impl Process {
    pub fn new(is_guest: impl Fn(u64) -> bool + Send + Sync + 'static) -> Process {
        Process {
            is_guest: Box::new(is_guest),
            handlers: Mutex::new([SigactionArm64::default(); 65]),
            pending: Mutex::new(Vec::new()),
            exit_code: AtomicI32::new(NO_EXIT),
            host_exit_group: AtomicBool::new(true),
            live_threads: AtomicU64::new(0),
            child_fault: Mutex::new(None),
        }
    }

    /// True if `addr` holds guest (AArch64) code.
    pub fn is_guest(&self, addr: u64) -> bool {
        (self.is_guest)(addr) || crate::guestmem::is_code(addr)
    }

    pub fn exited(&self) -> bool {
        self.exit_code.load(Ordering::SeqCst) != NO_EXIT
    }

    /// The `exit_group` exit code once the process has been asked to exit.
    pub fn exit_code(&self) -> Option<i32> {
        let v = self.exit_code.load(Ordering::SeqCst);
        if v == NO_EXIT { None } else { Some(v) }
    }

    /// Record a process exit from `exit_group`.
    pub fn exit_process(&self, code: i32) {
        let _ = self
            .exit_code
            .compare_exchange(NO_EXIT, code, Ordering::SeqCst, Ordering::SeqCst);
    }

    pub fn host_exit_group(&self) -> bool {
        self.host_exit_group.load(Ordering::SeqCst)
    }

    pub fn set_host_exit_group(&self, on: bool) {
        self.host_exit_group.store(on, Ordering::SeqCst);
    }

    pub fn set_handler(&self, sig: i32, act: SigactionArm64) {
        if (1..=64).contains(&sig) {
            self.handlers.lock().unwrap_or_else(|e| e.into_inner())[sig as usize] = act;
        }
    }

    /// Recorded guest action for `sig` (SIG_DFL-style zero action if never set).
    pub fn handler(&self, sig: i32) -> Option<SigactionArm64> {
        if (1..=64).contains(&sig) {
            Some(self.handlers.lock().unwrap_or_else(|e| e.into_inner())[sig as usize])
        } else {
            None
        }
    }

    pub fn raise_pending(&self, sig: i32) {
        if sig > 0 {
            self.pending.lock().unwrap_or_else(|e| e.into_inner()).push(sig as u32);
        }
    }

    /// Signals raised against our own process that have not been delivered yet.
    pub fn pending_signals(&self) -> Vec<u32> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Number of spawned guest threads that are still alive.
    pub fn live_threads(&self) -> u64 {
        self.live_threads.load(Ordering::SeqCst)
    }

    /// Fault recorded by a spawned guest thread, if any.
    pub fn child_fault(&self) -> Option<String> {
        self.child_fault.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

// ---------------------------------------------------------------------------
// Host helpers
// ---------------------------------------------------------------------------

/// Host thread id (the guest's `getpid`/`gettid` pass through, so guest tids are host tids).
pub fn host_gettid() -> u64 {
    tachyon_sys::translate_and_call(178, [0; 6]) as u64
}

/// Host process id.
pub fn host_getpid() -> u64 {
    tachyon_sys::translate_and_call(172, [0; 6]) as u64
}

/// CHILD_CLEARTID / `set_tid_address` semantics: store 0 to the guest int at `addr`,
/// then futex-wake waiters (both private and shared futex keys) so that a guest
/// `pthread_join` sleeping in `futex(&tid, FUTEX_WAIT*, ...)` wakes up.
pub fn clear_child_tid(addr: u64) {
    if addr == 0 {
        return;
    }
    unsafe {
        std::ptr::write_volatile(addr as *mut u32, 0);
    }
    std::sync::atomic::fence(Ordering::SeqCst);
    for op in [1u64 /* FUTEX_WAKE */, 129u64 /* FUTEX_WAKE_PRIVATE */] {
        tachyon_sys::translate_and_call(98, [addr, op, i32::MAX as u64, 0, 0, 0]);
    }
}

// ---------------------------------------------------------------------------
// Thread creation
// ---------------------------------------------------------------------------

/// Parameters of one guest `clone`/`clone3` thread creation.
pub struct ThreadSpawn {
    pub flags: u64,
    /// Child stack pointer (0 means "inherit the parent's SP", like the kernel).
    pub child_stack: u64,
    pub parent_tid: u64,
    pub tls: u64,
    pub child_tid: u64,
    /// First instruction the child executes (the instruction after the `svc`).
    pub entry_pc: u64,
}

/// Create a guest thread by spawning a host thread.
///
/// The child gets a copy of the parent's register state (`Cpu::clone`) with `x0 = 0`,
/// `sp = child_stack`, `pc = entry_pc`, a fresh TLS block (`tpidr_el0`) unless
/// `CLONE_SETTLS` supplied one, and `CHILD_CLEARTID` bookkeeping. Returns the child tid
/// (positive) or a negative errno.
pub fn spawn(proc: &Arc<Process>, parent: &Cpu, s: ThreadSpawn) -> i64 {
    if s.flags & !SUPPORTED_FLAGS != 0 || s.flags & CLONE_VM == 0 {
        return -ENOSYS;
    }

    // Fresh Cpu: start from a copy of the parent's architectural state, like the kernel.
    let mut child = parent.clone();
    child.x[0] = 0;
    if s.child_stack != 0 {
        child.sp = s.child_stack;
    }
    child.pc = s.entry_pc;
    child.excl_clear(); // exclusive monitor is per-thread
    child.exit = None;
    child.clear_child_tid = if s.flags & CLONE_CHILD_CLEARTID != 0 { s.child_tid } else { 0 };
    child.proc = Some(proc.clone());
    let caller_tls = s.flags & CLONE_SETTLS != 0 && s.tls != 0;
    if caller_tls {
        child.tpidr_el0 = s.tls;
    }

    let (tid_tx, tid_rx) = mpsc::channel::<u64>();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let proc2 = proc.clone();
    let spawned = std::thread::Builder::new()
        .name("tachyon-guest".to_string())
        .spawn(move || {
            let mut child = child;
            // Allocate a guest TLS block unless the caller supplied one via CLONE_SETTLS.
            let tls = if caller_tls { None } else { Some(GuestTls::new()) };
            if let Some(t) = &tls {
                child.tpidr_el0 = t.addr();
            }
            let tid = host_gettid();
            if tid_tx.send(tid).is_err() {
                return;
            }
            // Wait until the parent has written parent_tid/child_tid and is about to
            // return to the guest, so the child cannot clear child_tid before it is set.
            if go_rx.recv().is_err() {
                return;
            }
            run_guest_thread(&mut child, &proc2);
            proc2.live_threads.fetch_sub(1, Ordering::SeqCst);
            drop(tls);
        });
    if spawned.is_err() {
        return -ENOSYS;
    }

    let tid = match tid_rx.recv() {
        Ok(t) => t,
        Err(_) => return -ENOSYS,
    };
    if s.flags & CLONE_PARENT_SETTID != 0 && s.parent_tid != 0 {
        unsafe { std::ptr::write_unaligned(s.parent_tid as *mut u32, tid as u32) };
    }
    if s.flags & CLONE_CHILD_SETTID != 0 && s.child_tid != 0 {
        unsafe { std::ptr::write_unaligned(s.child_tid as *mut u32, tid as u32) };
    }
    proc.live_threads.fetch_add(1, Ordering::SeqCst);
    let _ = go_tx.send(());
    tid as i64
}

/// Run one spawned guest thread until it exits (or the process exits), then perform
/// CHILD_CLEARTID.
fn run_guest_thread(cpu: &mut Cpu, proc: &Arc<Process>) {
    // Each thread owns its JIT while it runs (no shared mutable translation state).
    let mut jit = if std::env::var_os("TACHYON_NO_JIT").is_some() { None } else { Some(crate::jit::ThreadJit::take(cpu.pc)) };
    loop {
        if cpu.exit.is_some() || proc.exited() {
            break;
        }
        let pc = cpu.pc;
        if !proc.is_guest(pc) {
            if let Some(j) = jit.as_mut() {
                j.note_host(pc);
            }
            crate::jit::fold_mxcsr(cpu);
            crate::machine::host_call_at(cpu);
            continue;
        }
        let r = match jit.as_mut() { Some(j) => j.step_block(cpu), None => cpu.step() };
        if let Err(f) = r {
            *proc.child_fault.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("{f:?}"));
            break;
        }
    }
    if cpu.exit.is_some() || proc.exited() {
        clear_child_tid(cpu.clear_child_tid);
    }
}
