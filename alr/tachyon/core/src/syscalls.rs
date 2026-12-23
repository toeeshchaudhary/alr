//! Guest `svc #0` handling: process/thread syscalls and pass-through to `tachyon_sys`.
//!
//! Syscall numbers are the arm64 asm-generic ones. `clone`/`clone3` create host threads
//! running fresh interpreter contexts in the same address space; `exit` ends only the
//! calling thread, `exit_group` ends the process. Signal-related syscalls never install
//! guest handler addresses into the host kernel: handlers are recorded in a per-process
//! table and delivery is left for a later task.

use crate::cpu::Cpu;
use crate::threads::{self, ThreadSpawn, EFAULT, EINVAL, ENOSYS};
use tachyon_sys::SigactionArm64;

pub enum SvcOutcome {
    /// Keep running; x0 already holds the result.
    Continue,
    /// The thread (or process) is done with this exit code.
    Exit(i32),
}

/// `mask` without the signals a fault raises: the translator, ART and the graphics drivers rely on their
/// handlers, and a fault that is blocked ends the process.
pub fn without_faults(mask: u64) -> u64 {
    mask & !(1 << 3 | 1 << 4 | 1 << 6 | 1 << 7 | 1 << 10) // ILL, TRAP, BUS, FPE, SEGV
}

/// rt_sigprocmask for the guest, who may ask to block everything.
///
/// # Safety
/// As the system call.
pub unsafe fn sigprocmask(mut args: [u64; 6]) -> isize {
    const SIG_UNBLOCK: u64 = 1;
    let mask;
    if args[1] != 0 && args[0] != SIG_UNBLOCK {
        mask = without_faults(std::ptr::read_unaligned(args[1] as *const u64));
        args[1] = &mask as *const u64 as u64;
    }
    tachyon_sys::translate_and_call(135, args)
}

/// Execute the syscall in x8 with arguments x0..x5; writes the result to x0.
pub fn svc(cpu: &mut Cpu) -> SvcOutcome {
    let nr = cpu.x[8];
    let args = [cpu.x[0], cpu.x[1], cpu.x[2], cpu.x[3], cpu.x[4], cpu.x[5]];
    let r: i64 = match nr {
        // exit: ends only the calling thread (the run loop then does CHILD_CLEARTID).
        93 => {
            let code = args[0] as i32;
            cpu.exit = Some(code);
            return SvcOutcome::Exit(code);
        }
        // exit_group: ends the whole process.
        94 => {
            let code = args[0] as i32;
            if let Some(p) = &cpu.proc {
                p.exit_process(code);
            }
            cpu.exit = Some(code);
            let host_exit = cpu.proc.as_ref().map(|p| p.host_exit_group()).unwrap_or(false);
            if host_exit {
                use std::io::Write;
                let _ = std::io::stdout().flush();
                let _ = std::io::stderr().flush();
                // Never returns: arm64 exit_group -> host x86-64 exit_group.
                tachyon_sys::translate_and_call(94, [code as i64 as u64, 0, 0, 0, 0, 0]);
            }
            return SvcOutcome::Exit(code);
        }
        220 => do_clone(cpu, args[0], args[1], args[2], args[3], args[4]),
        435 => do_clone3(cpu, args[0], args[1]),
        // set_tid_address: record the address (cleared at guest-thread exit) and return the
        // caller's tid. Not passed through to the host kernel: the host thread's own
        // clear_child_tid is owned by the host runtime (std::thread join relies on it).
        96 => {
            cpu.clear_child_tid = args[0];
            tachyon_sys::translate_and_call(178, [0; 6]) as i64
        }
        // gettid, futex: pass straight through (guest pids/tids == host pids/tids, memory
        // is identity-mapped so host futex works on guest addresses).
        178 => tachyon_sys::translate_and_call(178, args) as i64,
        98 => tachyon_sys::translate_and_call(98, args) as i64,
        // rt_sigaction: record in the guest table; do not install into the host kernel.
        134 => do_rt_sigaction(cpu, &args),
        // SAFETY: the pointers are the guest's own, as for every other call.
        135 => (unsafe { sigprocmask(args) }) as i64,
        // sigaltstack: pass through via tachyon_sys.
        132 => tachyon_sys::translate_and_call(132, args) as i64,
        // kill (129) and tgkill (131): signals to our own process are recorded as pending.
        129 => do_kill(cpu, args[0], args[1]),
        131 => do_tgkill(cpu, args[0], args[1], args[2]),
        _ => {
            // Guest code mappings changing under translated code: munmap, mremap, mprotect and
            // executable mmap. Only invalidates when translated pages are involved.
            let touches_code = match nr {
                215 | 226 => crate::jit::invalidate_code_range(args[0], args[1]),
                216 => crate::jit::invalidate_code_range(args[0], args[1]),
                222 => args[2] & 4 != 0 && crate::jit::invalidate_code_range(args[0], args[1]),
                _ => false,
            };
            if touches_code {
                cpu.flush_jit = true;
            }
            // SAFETY: the guest's own system call.
            unsafe { crate::guestmem::syscall(nr, args) as i64 }
        }
    };
    cpu.x[0] = r as u64;
    SvcOutcome::Continue
}

/// arm64 clone(flags, child_stack, parent_tid, tls, child_tid).
fn do_clone(cpu: &mut Cpu, flags: u64, child_stack: u64, parent_tid: u64, tls: u64, child_tid: u64) -> i64 {
    let proc = match &cpu.proc {
        Some(p) => p.clone(),
        None => return -ENOSYS,
    };
    let s = ThreadSpawn {
        flags,
        child_stack,
        parent_tid,
        tls,
        child_tid,
        entry_pc: cpu.pc.wrapping_add(4),
    };
    threads::spawn(&proc, cpu, s)
}

/// arm64 clone3(struct clone_args *cl_args, size_t size).
fn do_clone3(cpu: &mut Cpu, args_ptr: u64, size: u64) -> i64 {
    let proc = match &cpu.proc {
        Some(p) => p.clone(),
        None => return -ENOSYS,
    };
    if args_ptr == 0 {
        return -EFAULT;
    }
    let ca_size = std::mem::size_of::<tachyon_sys::CloneArgs>() as u64;
    if size < ca_size {
        return -EINVAL;
    }
    let ca = unsafe { std::ptr::read_unaligned(args_ptr as *const tachyon_sys::CloneArgs) };
    // Requesting specific TIDs is not supported (guest tids are host tids).
    if ca.set_tid != 0 || ca.set_tid_size != 0 {
        return -EINVAL;
    }
    // We do not allocate pidfds; report the request as unsupported rather than lying.
    if ca.pidfd != 0 {
        return -ENOSYS;
    }
    // clone3: `stack` is the lowest address and `stack_size` its size; the child's SP
    // starts at the top (stack + stack_size). A zero stack inherits the parent's SP.
    let child_stack = if ca.stack == 0 {
        0
    } else if ca.stack_size != 0 {
        ca.stack.wrapping_add(ca.stack_size)
    } else {
        ca.stack
    };
    let s = ThreadSpawn {
        flags: ca.flags,
        child_stack,
        parent_tid: ca.parent_tid,
        tls: ca.tls,
        child_tid: ca.child_tid,
        entry_pc: cpu.pc.wrapping_add(4),
    };
    threads::spawn(&proc, cpu, s)
}

/// rt_sigaction(sig, act, oldact, sigsetsize): record the guest handler, never install
/// it into the host kernel. Queries return the recorded action.
fn do_rt_sigaction(cpu: &mut Cpu, args: &[u64; 6]) -> i64 {
    let sig = args[0] as i32;
    if !(1..=64).contains(&sig) {
        return -EINVAL;
    }
    if args[3] != 8 {
        return -EINVAL;
    }
    let proc = match &cpu.proc {
        Some(p) => p.clone(),
        None => return -ENOSYS,
    };
    if args[1] != 0 {
        let act = unsafe { std::ptr::read_unaligned(args[1] as *const SigactionArm64) };
        proc.set_handler(sig, act);
    }
    if args[2] != 0 {
        let old = proc.handler(sig).unwrap_or_default();
        unsafe { std::ptr::write_unaligned(args[2] as *mut SigactionArm64, old) };
    }
    0
}

/// kill(pid, sig): a signal to our own process (pid == getpid() or the process group
/// pid == 0) is recorded as pending instead of being sent to the host kernel.
fn do_kill(cpu: &mut Cpu, pid: u64, sig: u64) -> i64 {
    let sig = sig as i32;
    if !(0..=64).contains(&sig) {
        return -EINVAL;
    }
    let pid = pid as i32;
    let mypid = threads::host_getpid() as i32;
    if pid == mypid || pid == 0 {
        if let Some(p) = &cpu.proc {
            if sig != 0 {
                p.raise_pending(sig);
            }
            return 0;
        }
    }
    tachyon_sys::translate_and_call(129, [pid as i64 as u64, sig as i64 as u64, 0, 0, 0, 0]) as i64
}

/// tgkill(tgid, tid, sig): any thread of our own process is ours to record.
fn do_tgkill(cpu: &mut Cpu, tgid: u64, tid: u64, sig: u64) -> i64 {
    let sig = sig as i32;
    if !(0..=64).contains(&sig) {
        return -EINVAL;
    }
    if (tid as i32) <= 0 {
        return -EINVAL;
    }
    let mypid = threads::host_getpid() as i32;
    if tgid as i32 == mypid {
        if let Some(p) = &cpu.proc {
            if sig != 0 {
                p.raise_pending(sig);
            }
            return 0;
        }
    }
    tachyon_sys::translate_and_call(
        131,
        [tgid, tid, sig as i64 as u64, 0, 0, 0],
    ) as i64
}
