//! Guest `svc #0` handling. Owned by the threads/syscalls work package.

use crate::cpu::Cpu;

pub enum SvcOutcome {
    /// Keep running; x0 already holds the result.
    Continue,
    /// The thread (or process) is done with this exit code.
    Exit(i32),
}

/// Execute the syscall in x8 with arguments x0..x5; writes the result to x0.
pub fn svc(cpu: &mut Cpu) -> SvcOutcome {
    let args = [cpu.x[0], cpu.x[1], cpu.x[2], cpu.x[3], cpu.x[4], cpu.x[5]];
    let r = tachyon_sys::translate_and_call(cpu.x[8], args);
    cpu.x[0] = r as u64;
    SvcOutcome::Continue
}
