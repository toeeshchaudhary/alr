//! Running guest functions: stack setup, the run loop and guest -> host calls.

use crate::cpu::Cpu;
use crate::hostcall::host_call;
use crate::interp::Fault;
use crate::jit::Jit;
use crate::threads::{self, GuestTls, Process};
use std::sync::Arc;

/// Address guest code "returns" to when a top-level call finishes. Not mapped anywhere.
pub const SENTINEL: u64 = 0x0000_7FFF_FFFF_0000;

const STACK_BYTES: usize = 1 << 20;

/// Result of a top-level guest call.
#[derive(Debug, Clone, Copy)]
pub struct CallResult {
    pub x0: u64,
    pub x1: u64,
    pub v0: u128,
}

/// A guest execution context: owns a guest stack and decides which addresses are guest code.
pub struct Machine {
    stack: Box<[u8]>,
    jit: Option<Jit>,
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
            stack: vec![0u8; STACK_BYTES].into_boxed_slice(),
            jit: if std::env::var_os("TACHYON_NO_JIT").is_some() { None } else { Some(Jit::new()) },
            proc: Arc::new(Process::new(is_guest)),
            tls: GuestTls::new(),
            tpidr_el0: 0,
            steps: 0,
        }
    }

    /// Force the interpreter (true) or the JIT (false) regardless of the environment.
    pub fn use_interpreter(&mut self, yes: bool) {
        self.jit = if yes { None } else { Some(Jit::new()) };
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
        // Stack top, 16-aligned, with room for the stack arguments and some slack above them.
        let top = (self.stack.as_ptr() as u64 + STACK_BYTES as u64 - 512) & !0xF;
        let n = stack_args.len() as u64;
        let sp = (top - n * 8) & !0xF;
        for (i, w) in stack_args.iter().enumerate() {
            unsafe { std::ptr::write((sp + 8 * i as u64) as *mut u64, *w) };
        }
        cpu.sp = sp;
        cpu.x[30] = SENTINEL;
        cpu.pc = entry;
        self.steps = 0;
        crate::jit::set_last_cpu(&cpu as *const Cpu);
        loop {
            let pc = cpu.pc;
            if pc == SENTINEL || cpu.exit.is_some() || self.proc.exited() {
                break;
            }
            if !self.proc.is_guest(pc) {
                host_call_at(&mut cpu);
                continue;
            }
            match self.jit.as_mut() {
                Some(j) => j.step_block(&mut cpu)?,
                None => cpu.step()?,
            }
            self.steps += 1;
        }
        // Thread exit (exit / exit_group): perform CHILD_CLEARTID for this thread.
        if cpu.exit.is_some() || self.proc.exited() {
            threads::clear_child_tid(cpu.clear_child_tid);
        }
        self.tpidr_el0 = cpu.tpidr_el0;
        Ok(CallResult { x0: cpu.x[0], x1: cpu.x[1], v0: cpu.v[0] })
    }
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
    let gp = [cpu.x[0], cpu.x[1], cpu.x[2], cpu.x[3], cpu.x[4], cpu.x[5]];
    let mut xmm = [[0u64; 2]; 8];
    for i in 0..8 {
        xmm[i] = [cpu.v[i] as u64, (cpu.v[i] >> 64) as u64];
    }
    // x6, x7, then the first guest stack words (a callee only reads as many as it takes).
    let mut stack = [0u64; 8];
    stack[0] = cpu.x[6];
    stack[1] = cpu.x[7];
    for i in 0..6 {
        stack[2 + i] = unsafe { std::ptr::read((cpu.sp + 8 * i as u64) as *const u64) };
    }
    let (rax, x0) = unsafe { host_call(f, &gp, &xmm, &stack) };
    cpu.x[0] = rax;
    cpu.v[0] = (x0[0] as u128) | ((x0[1] as u128) << 64);
    cpu.pc = cpu.x[30];
}
