//! Interpreter semantics for the `simd_b` instruction group. Owned by one work package.

use crate::cpu::Cpu;
use crate::interp::Fault;
use tachyon_a64::Insn;

/// Execute `insn` if this module handles it. Returns Ok(true) if executed, Ok(false) if not
/// one of ours (the interpreter then tries the next module). Must not touch cpu.pc.
pub fn exec(_cpu: &mut Cpu, _insn: &Insn, _word: u32, _pc: u64) -> Result<bool, Fault> {
    Ok(false)
}
