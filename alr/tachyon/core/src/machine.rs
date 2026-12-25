//! Running guest functions: stack setup, the run loop and guest -> host calls.

use crate::cpu::Cpu;
use crate::hostcall::host_call;
use crate::interp::Fault;
use crate::jit::ThreadJit;
use crate::threads::{self, GuestTls, Process};
use std::sync::Arc;

/// Address guest code "returns" to when a top-level call finishes. Not mapped anywhere.
pub const SENTINEL: u64 = 0x0000_7FFF_FFFF_0000;

/// Guest stack per host thread. Guest code runs on this, not on the host thread's own stack, so it
/// must be as deep as an Android thread can be: the main thread and engine threads (Unity's
/// UnityMain) get 8 MiB on a device. Zeroed large allocations are mmap'd, so untouched pages cost
/// nothing.
const STACK_BYTES: usize = 8 << 20;

thread_local! {
    /// This thread's guest stack, created on its first guest call and kept for the thread's life:
    /// code that records its stack bounds once (a garbage collector registering the thread) must
    /// find every later guest frame inside them.
    static THREAD_STACK: std::cell::OnceCell<Box<[u8]>> = const { std::cell::OnceCell::new() };
    /// The guest CPU currently running on this thread (innermost call), or null.
    static RUNNING: std::cell::Cell<*const Cpu> = const { std::cell::Cell::new(std::ptr::null()) };
}

pub(crate) fn prepare_thread() {
    THREAD_STACK.with(|_| ());
    RUNNING.with(|_| ());
}

fn thread_stack() -> (u64, u64) {
    THREAD_STACK.with(|s| {
        let s = s.get_or_init(|| vec![0u8; STACK_BYTES].into_boxed_slice());
        let lo = s.as_ptr() as u64;
        (lo, lo + STACK_BYTES as u64)
    })
}

/// Bounds `(low, high)` of the guest stack of the call running on this thread, or None when no
/// guest call is active here (`pthread_getattr_np` reports these to guest code).
pub fn guest_stack_range() -> Option<(u64, u64)> {
    if RUNNING.with(|r| r.get()).is_null() {
        return None;
    }
    THREAD_STACK.with(|s| s.get().map(|s| (s.as_ptr() as u64, s.as_ptr() as u64 + STACK_BYTES as u64)))
}

/// Result of a top-level guest call.
#[derive(Debug, Clone, Copy)]
pub struct CallResult {
    pub x0: u64,
    pub x1: u64,
    pub v0: u128,
}

/// A guest execution context: owns a guest stack and decides which addresses are guest code.
pub struct Machine {
    /// Taken at the first call.
    jit: Option<ThreadJit>,
    interpret: bool,
    /// Shared per-process state handed to every guest thread.
    proc: Arc<Process>,
    /// Guest TLS block (Bionic TCB) for the main thread.
    tls: GuestTls,
    pub tpidr_el0: u64,
    /// Instructions executed by the last call; handy for tests and profiling.
    pub steps: u64,
}

impl Machine {
    /// `is_guest(addr)` must be true for every address that holds translated (AArch64) code;
    /// a branch to any other address is treated as a call into x86-64 host code.
    pub fn new(is_guest: impl Fn(u64) -> bool + Send + Sync + 'static) -> Machine {
        Machine {
            jit: None,
            interpret: std::env::var_os("TACHYON_NO_JIT").is_some(),
            proc: Arc::new(Process::new(is_guest)),
            tls: GuestTls::new(),
            tpidr_el0: 0,
            steps: 0,
        }
    }

    /// Force the interpreter (true) or the JIT (false) regardless of the environment.
    pub fn use_interpreter(&mut self, yes: bool) {
        self.interpret = yes;
        self.jit = None;
    }

    /// Per-process state shared by all guest threads.
    pub fn process(&self) -> &Arc<Process> {
        &self.proc
    }

    /// Guest address of the main thread's TLS block (what `tpidr_el0` starts as).
    pub fn tls_addr(&self) -> u64 {
        self.tls.addr()
    }

    /// Stack-protector canary stored in the main thread's TLS block at offset 0x28.
    pub fn tls_canary(&self) -> u64 {
        self.tls.canary()
    }

    /// Whether `exit_group` really terminates the host process (default true). When false,
    /// `exit_group` only records the exit code and stops guest threads.
    pub fn set_host_exit_group(&self, on: bool) {
        self.proc.set_host_exit_group(on);
    }

    /// Call the guest function at `entry` with AAPCS64 arguments `x[0..8]`, `v[0..8]` and extra
    /// stack words. Returns when the function returns to [`SENTINEL`].
    pub fn call(&mut self, entry: u64, x: [u64; 8], v: [u128; 8], stack_args: &[u64]) -> Result<CallResult, Fault> {
        let mut cpu = Cpu::default();
        cpu.x[..8].copy_from_slice(&x);
        cpu.v[..8].copy_from_slice(&v);
        cpu.tpidr_el0 = if self.tpidr_el0 != 0 { self.tpidr_el0 } else { self.tls.addr() };
        cpu.proc = Some(self.proc.clone());
        // One guest stack per thread. A call made while another guest call is running here (a
        // host function the guest called, calling back into guest code) continues below the
        // interrupted frame, as on hardware; otherwise start at the top. Room for the stack
        // arguments and some slack above them; 16-aligned.
        let outer = RUNNING.with(|r| r.get());
        let top = if outer.is_null() {
            (thread_stack().1 - 512) & !0xF
        } else {
            (unsafe { (*outer).sp } - 512) & !0xF
        };
        if !outer.is_null() {
            // The outer call's registers exist only in its Cpu. Spill them into the slack, so a
            // garbage collector scanning this stack finds pointers held in them (on hardware the
            // host frames in between would have saved the callee-saved ones).
            unsafe { std::ptr::write(top as *mut [u64; 31], (*outer).x) };
        }
        let n = stack_args.len() as u64;
        let sp = (top - n * 8) & !0xF;
        // Published before the stack arguments are written: a signal handler starts below the
        // sp of the running call.
        cpu.sp = sp;
        RUNNING.with(|r| r.set(&cpu as *const Cpu));
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
        for (i, w) in stack_args.iter().enumerate() {
            unsafe { std::ptr::write((sp + 8 * i as u64) as *mut u64, *w) };
        }
        cpu.x[30] = SENTINEL;
        cpu.pc = entry;
        self.steps = 0;
        if self.jit.is_none() && !self.interpret {
            self.jit = Some(ThreadJit::take(entry));
        }
        crate::jit::set_last_cpu(&cpu as *const Cpu);
        // Restore the outer call's CPU on every exit path (also a fault): crash reporters and
        // nested calls read it.
        struct Restore(*const Cpu);
        impl Drop for Restore {
            fn drop(&mut self) {
                RUNNING.with(|r| r.set(self.0));
                if !self.0.is_null() {
                    crate::jit::set_last_cpu(self.0);
                }
            }
        }
        let _restore = Restore(outer);
        let _live = LiveGuard::enter(&cpu);
        let mut prev_pc = 0u64;
        loop {
            let pc = cpu.pc;
            if pc == SENTINEL || cpu.exit.is_some() || self.proc.exited() {
                break;
            }
            if !self.proc.is_guest(pc) {
                if pc < 0x10000 {
                    report_null_call(prev_pc, &cpu);
                }
                if let Some(j) = self.jit.as_mut() {
                    j.note_host(pc);
                }
                crate::jit::fold_mxcsr(&mut cpu);
                host_call_at(&mut cpu);
                prev_pc = pc;
                continue;
            }
            prev_pc = pc;
            let before = cpu.tpidr_el0;
            match self.jit.as_mut() {
                Some(j) => j.step_block(&mut cpu)?,
                None => cpu.step()?,
            }
            if cpu.tpidr_el0 != before && check_tpidr() {
                report_tpidr(pc, before, &cpu, self.jit.is_some());
            }
            self.steps += 1;
        }
        crate::jit::fold_mxcsr(&mut cpu);
        // Thread exit (exit / exit_group): perform CHILD_CLEARTID for this thread.
        if cpu.exit.is_some() || self.proc.exited() {
            threads::clear_child_tid(cpu.clear_child_tid);
        }
        self.tpidr_el0 = cpu.tpidr_el0;
        Ok(CallResult { x0: cpu.x[0], x1: cpu.x[1], v0: cpu.v[0] })
    }
}

/// arm64 `ucontext_t` as the kernel lays it out: uc_mcontext at 176, its `__reserved` extension
/// area at 464 (one fpsimd_context, then a zero terminator).
const UC_SIZE: u64 = 4560;
const UC_SIGMASK: u64 = 40;
const UC_MCONTEXT: u64 = 176;
const UC_RESERVED: u64 = 464;
const FPSIMD_MAGIC: u32 = 0x4650_8001;

/// Run the guest signal handler `entry(sig, info, ucontext)` on this thread, from inside a host
/// signal handler. The interrupted code may be anything on this thread (translated code, the
/// translator, the host allocator), so this must stay async-signal-safe: interpreter only, no
/// allocation, no locks. Exceptions are a thread that never ran guest code, which has no guest
/// stack or TLS yet, and a fault in the handler.
///
/// The handler gets a copy of the interrupted guest registers in its ucontext; changes it makes
/// there are not applied on return.
///
/// # Safety
/// `gregs` is what the host's registers were, from the host's ucontext. `info` must be null or a siginfo_t (same layout on both architectures); `entry` guest code.
pub unsafe fn run_signal_handler(
    is_guest: fn(u64) -> bool,
    entry: u64,
    sig: i32,
    info: u64,
    sigmask: u64,
    tpidr_el0: u64,
    gregs: &[u64; 17],
) -> Result<(), Fault> {
    let outer = RUNNING.with(|r| r.get());
    let mut own_tls = None;
    let mut cpu = Cpu::default();
    let top = if outer.is_null() {
        cpu.tpidr_el0 = if tpidr_el0 != 0 { tpidr_el0 } else { own_tls.insert(GuestTls::new()).addr() };
        thread_stack().1 - 512
    } else {
        cpu.tpidr_el0 = (*outer).tpidr_el0;
        cpu.proc = (*outer).proc.clone();
        cpu.x[29] = (*outer).x[29];
        // The interrupted block can be halfway through a pre-indexed store (up to 1024 bytes
        // below sp) that has written memory but not yet moved sp.
        (*outer).sp - 2048
    };
    let uc = (top - UC_SIZE) & !0xF;
    std::ptr::write_bytes(uc as *mut u8, 0, UC_SIZE as usize);
    std::ptr::write((uc + UC_SIGMASK) as *mut u64, sigmask);
    if !outer.is_null() {
        let mc = uc + UC_MCONTEXT;
        std::ptr::write((mc + 8) as *mut [u64; 31], crate::jit::registers_at(&*outer, gregs));
        std::ptr::write((mc + 256) as *mut u64, (*outer).sp);
        std::ptr::write((mc + 264) as *mut u64, (*outer).pc);
        std::ptr::write((mc + 272) as *mut u64, (*outer).nzcv as u64);
        let fp = uc + UC_RESERVED;
        std::ptr::write(fp as *mut [u32; 4], [FPSIMD_MAGIC, 528, (*outer).fpsr as u32, (*outer).fpcr as u32]);
        std::ptr::write_unaligned((fp + 16) as *mut [u128; 32], (*outer).v);
    }
    cpu.sp = uc;
    cpu.x[0] = sig as u64;
    cpu.x[1] = info;
    cpu.x[2] = uc;
    cpu.x[30] = SENTINEL;
    cpu.pc = entry;
    struct Restore(*const Cpu);
    impl Drop for Restore {
        fn drop(&mut self) {
            RUNNING.with(|r| r.set(self.0));
        }
    }
    let _restore = Restore(outer);
    RUNNING.with(|r| r.set(&cpu as *const Cpu));
    while cpu.pc != SENTINEL && cpu.exit.is_none() {
        if is_guest(cpu.pc) || crate::guestmem::is_code(cpu.pc) {
            cpu.step()?;
        } else {
            host_call_at(&mut cpu);
        }
    }
    Ok(())
}

/// Optional interception of guest->host calls (e.g. the JNI `...V` functions, whose AAPCS64
/// `va_list` argument the host's SysV implementation cannot read). The hook inspects `cpu.pc`
/// (the host function being called); if it handles the call it sets x0/v0, `pc = x30` and
/// returns true.
pub type HostCallHook = fn(&mut Cpu) -> bool;
static HOST_CALL_HOOK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn set_host_call_hook(hook: HostCallHook) {
    HOST_CALL_HOOK.store(hook as usize, std::sync::atomic::Ordering::Release);
}

/// Guest stack words offered to a host function: with x0-x7, 70 integer arguments.
const STACK_WORDS: usize = 62;

/// Whether the `words` words at `sp` are sure to be there: within the page sp points into, or
/// within this thread's guest stack.
#[inline]
fn stack_there(sp: u64, words: usize) -> bool {
    let bytes = words as u64 * 8;
    sp & 0xFFF <= 0x1000 - bytes || guest_stack_range().is_some_and(|(lo, hi)| sp >= lo && sp + bytes <= hi)
}

/// Copy the words at `sp` that are there to be read, not all of which need be; returns how many.
#[cold]
fn stack_words(sp: u64, out: &mut [std::mem::MaybeUninit<u64>]) -> usize {
    let bytes = out.len() as u64 * 8;
    // Near the end of a stack the guest made itself (a coroutine), what follows may be unmapped.
    #[repr(C)]
    struct IoVec(u64, usize);
    extern "C" {
        fn process_vm_readv(pid: i32, l: *const IoVec, ln: u64, r: *const IoVec, rn: u64, flags: u64) -> isize;
        fn getpid() -> i32;
    }
    let first = ((0x1000 - (sp & 0xFFF)) & !7) as usize;
    let to = out.as_mut_ptr() as u64;
    let local = IoVec(to, bytes as usize);
    let remote = [IoVec(sp, first), IoVec(sp + first as u64, bytes as usize - first)];
    // SAFETY: writes at most `bytes` into `out`; an unreadable source only shortens the result.
    let n = unsafe { process_vm_readv(getpid(), &local, 1, remote.as_ptr(), 2, 0) };
    if n >= 0 {
        return n as usize / 8;
    }
    for (i, w) in out[..first / 8].iter_mut().enumerate() {
        // SAFETY: up to the end of the page sp points into.
        w.write(unsafe { std::ptr::read((sp + 8 * i as u64) as *const u64) });
    }
    first / 8
}

/// Guest branched to a host address: perform the call using the guest argument registers,
/// put the result in x0/v0 and "return" through x30.
pub(crate) fn host_call_at(cpu: &mut Cpu) {
    let hook = HOST_CALL_HOOK.load(std::sync::atomic::Ordering::Acquire);
    if hook != 0 {
        let hook: HostCallHook = unsafe { std::mem::transmute(hook) };
        if hook(cpu) {
            return;
        }
    }
    let f = cpu.pc;
    // Outgoing arguments lie below the frame record x29 points to: the caller's, or an outer
    // function's when the caller keeps none. An x29 elsewhere is no frame pointer. How many the
    // callee takes is unknown: a variadic one (sscanf over /proc/self/stat) can take dozens.
    let most = match cpu.x[29].checked_sub(cpu.sp) {
        Some(b) => (b / 8).next_multiple_of(2).min(STACK_WORDS as u64) as usize,
        None => STACK_WORDS,
    };
    if stack_there(cpu.sp, most) {
        // SAFETY: the words are there, and `most` is even.
        unsafe { crate::hostcall::tachyon_guest_call(cpu.x.as_mut_ptr(), cpu.v.as_mut_ptr(), f, cpu.sp as *const u64, most as u64) };
        cpu.pc = cpu.x[30];
        return;
    }
    let gp = [cpu.x[0], cpu.x[1], cpu.x[2], cpu.x[3], cpu.x[4], cpu.x[5]];
    let mut xmm = [[0u64; 2]; 8];
    for i in 0..8 {
        xmm[i] = [cpu.v[i] as u64, (cpu.v[i] >> 64) as u64];
    }
    // x6, x7, then guest stack words.
    let mut stack = [std::mem::MaybeUninit::<u64>::uninit(); 2 + STACK_WORDS];
    stack[0].write(cpu.x[6]);
    stack[1].write(cpu.x[7]);
    let n = 2 + stack_words(cpu.sp, &mut stack[2..2 + most]);
    // SAFETY: stack_words wrote the words it counted.
    let stack = unsafe { std::slice::from_raw_parts(stack.as_ptr() as *const u64, n) };
    let (rax, x0) = unsafe { host_call(f, &gp, &xmm, stack) };
    cpu.x[0] = rax;
    cpu.v[0] = (x0[0] as u128) | ((x0[1] as u128) << 64);
    cpu.pc = cpu.x[30];
}

/// TACHYON_CHECK_TPIDR=1: report every block that changes TPIDR_EL0 (only `msr tpidr_el0`, which
/// the interpreter runs, may) to /data/tachyon-tpidr.log. Debug aid for translator state corruption.
fn check_tpidr() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("TACHYON_CHECK_TPIDR").is_some())
}

fn report_tpidr(pc: u64, before: u64, cpu: &Cpu, jit: bool) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open("/data/tachyon-tpidr.log") {
        let _ = writeln!(f, "tpidr {before:#x} -> {:#x} in block at pc {pc:#x} (next pc {:#x}, sp {:#x}, jit {jit})",
            cpu.tpidr_el0, cpu.pc, cpu.sp);
    }
}

/// Guest CPUs currently executing, per host thread (innermost call last), for stall diagnostics.
/// Only maintained when TACHYON_STALL_DUMP is set.
static LIVE: std::sync::Mutex<Vec<(i32, usize)>> = std::sync::Mutex::new(Vec::new());

fn stall_dump_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("TACHYON_STALL_DUMP").is_some())
}

struct LiveGuard(Option<usize>);

impl LiveGuard {
    fn enter(cpu: &Cpu) -> LiveGuard {
        if !stall_dump_on() {
            return LiveGuard(None);
        }
        let key = cpu as *const Cpu as usize;
        let tid = crate::threads::host_gettid() as i32;
        let _hold = crate::hold::Hold::new();
        LIVE.lock().unwrap_or_else(|e| e.into_inner()).push((tid, key));
        LiveGuard(Some(key))
    }
}

impl Drop for LiveGuard {
    fn drop(&mut self) {
        if let Some(key) = self.0 {
            let _hold = crate::hold::Hold::new();
            let mut v = LIVE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(i) = v.iter().rposition(|&(_, k)| k == key) {
                v.remove(i);
            }
        }
    }
}

/// Snapshot of (host tid, pc, lr, fp, sp) of every live guest call. Reads another thread's state
/// without synchronisation: diagnostics only.
pub fn try_live_cpus() -> Option<Vec<(i32, u64, u64, u64, u64)>> {
    let _hold = crate::hold::Hold::new();
    let v = match LIVE.try_lock() {
        Ok(v) => v,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return None,
    };
    Some(v.iter()
        .map(|&(tid, k)| {
            let c = unsafe { &*(k as *const Cpu) };
            unsafe {
                (
                    tid,
                    std::ptr::read_volatile(&c.pc),
                    std::ptr::read_volatile(&c.x[30]),
                    std::ptr::read_volatile(&c.x[29]),
                    std::ptr::read_volatile(&c.sp),
                )
            }
        })
        .collect())
}

/// A guest branch to an address below 64 KiB (a null function pointer) is about to fault on the
/// host: record which guest block (or host function) it came from, to /data/tachyon-null.log.
fn report_null_call(prev_pc: u64, cpu: &Cpu) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open("/data/tachyon-null.log") {
        let _ = writeln!(f, "null call to {:#x} after block {prev_pc:#x}: x={:x?} sp={:#x}", cpu.pc, &cpu.x, cpu.sp);
    }
}
