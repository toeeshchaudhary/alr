//! Guest (AArch64) architectural state.

use crate::threads::Process;
use std::sync::Arc;

/// Architectural register state of one guest thread.
///
/// `nzcv` uses PSTATE bit positions: N = bit 31, Z = bit 30, C = bit 29, V = bit 28.
///
/// Translated code reaches the first 256 bytes, which are x0-x30 and sp, with a one-byte
/// displacement: three bytes less in almost every instruction it is made of.
#[derive(Clone)]
#[repr(C)]
pub struct Cpu {
    pub x: [u64; 31],
    pub sp: u64,
    pub v: [u128; 32],
    pub pc: u64,
    pub nzcv: u32,
    pub fpcr: u64,
    pub fpsr: u64,
    pub tpidr_el0: u64,
    /// Exclusive monitor, flat so JIT code can reach it: armed address (0 = disarmed), size in
    /// bytes, and the value (low/high halves) observed by the load-exclusive.
    pub xaddr: u64,
    pub xsize: u64,
    pub xval_lo: u64,
    pub xval_hi: u64,
    /// Set when the thread executed exit/exit_group; the run loop stops.
    pub exit: Option<i32>,
    /// Shared per-process state (is_guest predicate, guest signal-handler table, exit
    /// status). Set by `Machine` and inherited by guest threads created with `clone`.
    pub proc: Option<Arc<Process>>,
    /// Guest address to clear on thread exit (`CLONE_CHILD_CLEARTID` / `set_tid_address`).
    pub clear_child_tid: u64,
    /// Set when guest code mappings changed (munmap/mprotect/exec mmap, `ic`): the JIT must drop
    /// its translations before running anything else.
    pub flush_jit: bool,
    /// Which state of the process's guest code this thread's translations were made for (see `jit`).
    pub(crate) jit_epoch: u64,
    /// Newest entry of the translated code's return stack (see `jit::Returns`).
    pub returns: u64,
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
            xaddr: 0,
            xsize: 0,
            xval_lo: 0,
            xval_hi: 0,
            exit: None,
            proc: None,
            clear_child_tid: 0,
            flush_jit: false,
            jit_epoch: 0,
            returns: 0,
        }
    }
}

impl Cpu {
    /// Arm the exclusive monitor.
    pub fn excl_arm(&mut self, addr: u64, size: u8, val: u128) {
        self.xaddr = addr;
        self.xsize = size as u64;
        self.xval_lo = val as u64;
        self.xval_hi = (val >> 64) as u64;
    }

    /// Disarm the monitor, returning what was armed (address, size, observed value).
    pub fn excl_take(&mut self) -> Option<(u64, u8, u128)> {
        if self.xaddr == 0 {
            return None;
        }
        let r = (self.xaddr, self.xsize as u8, self.xval_lo as u128 | (self.xval_hi as u128) << 64);
        self.xaddr = 0;
        Some(r)
    }

    pub fn excl_clear(&mut self) {
        self.xaddr = 0;
    }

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
