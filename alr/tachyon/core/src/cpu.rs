//! Guest (AArch64) architectural state.

use crate::threads::Process;
use std::sync::Arc;

/// Architectural register state of one guest thread.
///
/// `nzcv` uses PSTATE bit positions: N = bit 31, Z = bit 30, C = bit 29, V = bit 28.
#[derive(Clone)]
pub struct Cpu {
    pub x: [u64; 31],
    pub sp: u64,
    pub pc: u64,
    pub nzcv: u32,
    pub fpcr: u64,
    pub fpsr: u64,
    pub v: [u128; 32],
    pub tpidr_el0: u64,
    /// Exclusive monitor: (address, size in bytes, value observed by the load-exclusive).
    pub excl: Option<(u64, u8, u128)>,
    /// Set when the thread executed exit/exit_group; the run loop stops.
    pub exit: Option<i32>,
    /// Shared per-process state (is_guest predicate, guest signal-handler table, exit
    /// status). Set by `Machine` and inherited by guest threads created with `clone`.
    pub proc: Option<Arc<Process>>,
    /// Guest address to clear on thread exit (`CLONE_CHILD_CLEARTID` / `set_tid_address`).
    pub clear_child_tid: u64,
}

impl Default for Cpu {
    fn default() -> Self {
        Cpu {
            x: [0; 31],
            sp: 0,
            pc: 0,
            nzcv: 0,
            fpcr: 0,
            fpsr: 0,
            v: [0; 32],
            tpidr_el0: 0,
            excl: None,
            exit: None,
            proc: None,
            clear_child_tid: 0,
        }
    }
}

impl Cpu {
    /// Read general register `r` where 31 means XZR.
    #[inline(always)]
    pub fn rx(&self, r: u8) -> u64 {
        if r == 31 { 0 } else { self.x[r as usize] }
    }
    /// Write general register `r` where 31 means XZR (write discarded).
    #[inline(always)]
    pub fn wx(&mut self, r: u8, v: u64) {
        if r != 31 {
            self.x[r as usize] = v;
        }
    }
    /// Read where 31 means SP.
    #[inline(always)]
    pub fn rsp(&self, r: u8) -> u64 {
        if r == 31 { self.sp } else { self.x[r as usize] }
    }
    /// Write where 31 means SP.
    #[inline(always)]
    pub fn wsp(&mut self, r: u8, v: u64) {
        if r == 31 {
            self.sp = v;
        } else {
            self.x[r as usize] = v;
        }
    }
}
