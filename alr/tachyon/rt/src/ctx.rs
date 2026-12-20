//! Guest thread context and context-pointer convention.
//!
//! # Convention
//!
//! * Host register **r15** holds a pointer to the current [`ThreadContext`]
//!   while translated code runs (saved/restored by the trampoline).
//! * On entry to a translated block, **rdi** also holds the same context
//!   pointer (so blocks can follow the SysV convention for the context arg).
//! * **rsp is 16-byte aligned** at translated entry (the trampoline arranges
//!   this), so translated code can `call` SysV helpers directly.
//! * Guest x0..x30, sp, pc, NZCV, TPIDR_EL0, FPCR/FPSR and v0..v31 live in
//!   [`ThreadContext`]. Field offsets are exported as `CTX_OFF_*` constants
//!   (generated from `offset_of!`) for the code emitter.
//! * A block returns to the host by jumping to the address in
//!   `ctx.exit_stub` (the trampoline's exit stub), with the return value in
//!   `rax` and the stack balanced to its entry state.

use core::mem::offset_of;

#[repr(C, align(64))]
pub struct ThreadContext {
    /// Guest GPRs x0..x30 (`x[i]` = x_i).
    pub x: [u64; 31],
    /// Guest stack pointer (SP_EL0).
    pub sp: u64,
    /// Guest instruction pointer / current block guest PC.
    pub pc: u64,
    /// Guest NZCV in bits 31..28 (N=31,Z=30,C=29,V=28).
    pub nzcv: u64,
    /// Guest TPIDR_EL0 (TLS base).
    pub tpidr_el0: u64,
    pub fpcr: u32,
    pub fpsr: u32,
    pub _pad0: u64,
    /// Guest SIMD/FP registers v0..v31; each is [low u64, high u64].
    pub v: [[u64; 2]; 32],
    /// Address of the trampoline exit stub (jmp here to leave translated code).
    pub exit_stub: u64,
    /// Guest PC associated with the current block (set by trampoline users).
    pub guest_pc: u64,
    /// Scratch pointer used by host <-> translated glue (unused by the
    /// trampoline itself; free for the translator/runtime).
    pub host_scratch: u64,
    /// Extra reserved fields for future runtime use (e.g. host_sp, inline cache
    /// base, fault recovery slots). Not touched by the trampoline.
    pub reserved: [u64; 8],
}

pub const CTX_X_OFF: usize = offset_of!(ThreadContext, x);
pub const CTX_SP_OFF: usize = offset_of!(ThreadContext, sp);
pub const CTX_PC_OFF: usize = offset_of!(ThreadContext, pc);
pub const CTX_NZCV_OFF: usize = offset_of!(ThreadContext, nzcv);
pub const CTX_TPIDR_EL0_OFF: usize = offset_of!(ThreadContext, tpidr_el0);
pub const CTX_FPCR_OFF: usize = offset_of!(ThreadContext, fpcr);
pub const CTX_FPSR_OFF: usize = offset_of!(ThreadContext, fpsr);
pub const CTX_V_OFF: usize = offset_of!(ThreadContext, v);
pub const CTX_EXIT_STUB_OFF: usize = offset_of!(ThreadContext, exit_stub);
pub const CTX_GUEST_PC_OFF: usize = offset_of!(ThreadContext, guest_pc);
pub const CTX_HOST_SCRATCH_OFF: usize = offset_of!(ThreadContext, host_scratch);
pub const CTX_RESERVED_OFF: usize = offset_of!(ThreadContext, reserved);

/// Host register number (x86-64 encoding) reserved for the context pointer.
pub const CONTEXT_POINTER_REG: u8 = 15;

impl ThreadContext {
    pub const fn new() -> Self {
        ThreadContext {
            x: [0; 31],
            sp: 0,
            pc: 0,
            nzcv: 0,
            tpidr_el0: 0,
            fpcr: 0,
            fpsr: 0,
            _pad0: 0,
            v: [[0; 2]; 32],
            exit_stub: 0,
            guest_pc: 0,
            host_scratch: 0,
            reserved: [0; 8],
        }
    }

    #[inline]
    pub fn x(&self, i: usize) -> u64 {
        self.x[i]
    }
    #[inline]
    pub fn set_x(&mut self, i: usize, v: u64) {
        self.x[i] = v;
    }
    #[inline]
    pub fn q(&self, i: usize) -> u128 {
        self.v[i][0] as u128 | ((self.v[i][1] as u128) << 64)
    }
    #[inline]
    pub fn set_q(&mut self, i: usize, v: u128) {
        self.v[i][0] = v as u64;
        self.v[i][1] = (v >> 64) as u64;
    }

    /// Byte offset of guest `xN` inside the context.
    #[inline]
    pub const fn off_x(i: usize) -> usize {
        CTX_X_OFF + i * 8
    }
    /// Byte offset of guest `vN` inside the context.
    #[inline]
    pub const fn off_v(i: usize) -> usize {
        CTX_V_OFF + i * 16
    }
}

impl Default for ThreadContext {
    fn default() -> Self {
        Self::new()
    }
}

/// Read the context pointer from r15 (translated-code convention).
///
/// Reliable while executing translated code (and in hand-written stubs that
/// keep r15). Inside a C/Rust signal handler the compiler may use r15 as a
/// callee-saved local across a call, so read the saved value from the
/// ucontext instead (`(*uctx).r15()`).
#[inline]
pub unsafe fn current_context() -> *mut ThreadContext {
    let p: u64;
    core::arch::asm!("mov {}, r15", out(reg) p, options(nomem, nostack, preserves_flags));
    p as *mut ThreadContext
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_offsets() {
        // Layout that generated code and the hand-written test stubs rely on.
        assert_eq!(CTX_X_OFF, 0);
        assert_eq!(CTX_SP_OFF, 31 * 8);
        assert_eq!(CTX_PC_OFF, 32 * 8);
        assert_eq!(CTX_NZCV_OFF, 33 * 8);
        assert_eq!(CTX_TPIDR_EL0_OFF, 34 * 8);
        assert_eq!(CTX_FPCR_OFF, 35 * 8);
        assert_eq!(CTX_FPSR_OFF, 35 * 8 + 4);
        assert_eq!(CTX_V_OFF, 37 * 8);
        assert_eq!(CTX_EXIT_STUB_OFF, CTX_V_OFF + 32 * 16);
        assert_eq!(CTX_GUEST_PC_OFF, CTX_EXIT_STUB_OFF + 8);
        assert_eq!(CTX_HOST_SCRATCH_OFF, CTX_GUEST_PC_OFF + 8);
        assert_eq!(CTX_RESERVED_OFF, CTX_HOST_SCRATCH_OFF + 8);
        assert_eq!(core::mem::align_of::<ThreadContext>(), 64);
        assert_eq!(CTX_X_OFF, ThreadContext::off_x(0));
        assert_eq!(ThreadContext::off_x(3), CTX_X_OFF + 24);
        assert_eq!(CTX_V_OFF, ThreadContext::off_v(0));
        assert_eq!(ThreadContext::off_v(31), CTX_V_OFF + 31 * 16);
    }

    #[test]
    fn x_and_q_accessors() {
        let mut c = ThreadContext::new();
        c.set_x(30, 0xDEAD_BEEF);
        assert_eq!(c.x(30), 0xDEAD_BEEF);
        c.set_q(20, 0x0123456789ABCDEF_FEDCBA9876543210);
        assert_eq!(c.q(20), 0x0123456789ABCDEF_FEDCBA9876543210);
        assert_eq!(c.v[20][0], 0xFEDCBA9876543210);
        assert_eq!(c.v[20][1], 0x0123456789ABCDEF);
        assert_eq!(core::mem::size_of::<ThreadContext>() % 64, 0);
    }
}
