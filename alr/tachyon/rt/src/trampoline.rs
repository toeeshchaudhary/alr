//! Hand-encoded x86-64 enter/exit trampoline stubs written into the code cache.
//!
//! # Calling convention
//!
//! `enter` is an `extern "C"` function:
//!
//! ```c
//! uint64_t enter(ThreadContext *ctx /* rdi */, uint64_t entry_rx /* rsi */);
//! ```
//!
//! Enter stub (all bytes listed so an assembler cross-check is unnecessary):
//!
//! ```text
//! push rbx; push rbp; push r12; push r13; push r14; push r15
//! sub rsp, 8
//! mov r15, rdi          ; context pointer convention
//! jmp rsi               ; tail-jump into translated code (rdi = ctx)
//! ```
//!
//! Exit stub:
//!
//! ```text
//! add rsp, 8
//! pop r15; pop r14; pop r13; pop r12; pop rbp; pop rbx
//! ret
//! ```
//!
//! A translated block returns by jumping to the exit stub address stored in
//! `ctx.exit_stub`, with `rax` = result and the stack exactly as at entry.
//! `rsp % 16 == 0` at translated entry and on exit (so SysV `call`s from
//! translated code work directly).

use crate::codecache::CodeCache;
use crate::ctx::ThreadContext;
use crate::RtError;

/// enter stub bytes (position independent).
pub const ENTER_STUB: [u8; 19] = [
    0x53, // push rbx
    0x55, // push rbp
    0x41, 0x54, // push r12
    0x41, 0x55, // push r13
    0x41, 0x56, // push r14
    0x41, 0x57, // push r15
    0x48, 0x83, 0xEC, 0x08, // sub rsp, 8
    0x49, 0x89, 0xFF, // mov r15, rdi
    0xFF, 0xE6, // jmp rsi
];

/// exit stub bytes (position independent).
pub const EXIT_STUB: [u8; 15] = [
    0x48, 0x83, 0xC4, 0x08, // add rsp, 8
    0x41, 0x5F, // pop r15
    0x41, 0x5E, // pop r14
    0x41, 0x5D, // pop r13
    0x41, 0x5C, // pop r12
    0x5D, // pop rbp
    0x5B, // pop rbx
    0xC3, // ret
];

#[derive(Clone, Copy, Debug)]
pub struct Trampoline {
    pub enter_rx: u64,
    pub enter_rw: u64,
    pub exit_rx: u64,
    pub exit_rw: u64,
}

impl Trampoline {
    /// Emit the trampoline stubs into `cache`.
    pub fn emit(cache: &CodeCache) -> Result<Trampoline, RtError> {
        let enter = cache

            .alloc(ENTER_STUB.len(), 16)
            .ok_or(RtError::OutOfCache)?;
        let exit = cache.alloc(EXIT_STUB.len(), 16).ok_or(RtError::OutOfCache)?;
        cache
            .write(enter.offset, &ENTER_STUB)
            .ok_or(RtError::OutOfCache)?;
        cache
            .write(exit.offset, &EXIT_STUB)
            .ok_or(RtError::OutOfCache)?;
        cache.flush();
        Ok(Trampoline {
            enter_rx: enter.rx_addr(),
            enter_rw: enter.rw_addr(),
            exit_rx: exit.rx_addr(),
            exit_rw: exit.rw_addr(),
        })
    }

    /// Raw call into a translated entry point (does not update `ctx.exit_stub`).
    #[inline]
    pub unsafe fn enter_raw(&self, ctx: *mut ThreadContext, entry_rx: u64) -> u64 {
        let f: extern "C" fn(*mut ThreadContext, u64) -> u64 =
            core::mem::transmute(self.enter_rx as usize);
        f(ctx, entry_rx)
    }

    /// Set `ctx.exit_stub` and call into translated code. The callee must
    /// return by `jmp [ctx.exit_stub]` (via a register) with `rax` set.
    #[inline]
    pub fn call(&self, ctx: &mut ThreadContext, entry_rx: u64) -> u64 {
        ctx.exit_stub = self.exit_rx;
        unsafe { self.enter_raw(ctx as *mut ThreadContext, entry_rx) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::*;
    use crate::mem::PAGE_SIZE;

    /// Hand-assembled host wrapper:
    /// `extern "C" fn host_wrap(enter: u64, ctx: *mut ThreadContext, target: u64) -> u64`
    ///
    /// Sets rbx/rbp/r12..r15 to sentinel constants, calls `enter(ctx, target)`,
    /// and returns `(preserved_mask << 32) | result`, where bit i of the mask is
    /// set if callee-saved register i was *not* restored. (Built with GNU as,
    /// verified with objdump.)
    pub const HOST_WRAP: [u8; 231] = [
        0x53, 0x55, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57, 0x48, 0x83, 0xEC, 0x08, 0x49,
        0x89, 0xFB, 0x48, 0x89, 0xF7, 0x48, 0x89, 0xD6, 0x48, 0xBB, 0x11, 0x11, 0x11, 0x11, 0x11,
        0x11, 0x11, 0x11, 0x48, 0xBD, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x49, 0xBC,
        0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x49, 0xBD, 0x44, 0x44, 0x44, 0x44, 0x44,
        0x44, 0x44, 0x44, 0x49, 0xBE, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x49, 0xBF,
        0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x41, 0xFF, 0xD3, 0x48, 0x89, 0xC1, 0x48,
        0x31, 0xD2, 0x48, 0xB8, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x48, 0x39, 0xC3,
        0x74, 0x04, 0x48, 0x83, 0xCA, 0x01, 0x48, 0xB8, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22,
        0x22, 0x48, 0x39, 0xC5, 0x74, 0x04, 0x48, 0x83, 0xCA, 0x02, 0x48, 0xB8, 0x33, 0x33, 0x33,
        0x33, 0x33, 0x33, 0x33, 0x33, 0x49, 0x39, 0xC4, 0x74, 0x04, 0x48, 0x83, 0xCA, 0x04, 0x48,
        0xB8, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x49, 0x39, 0xC5, 0x74, 0x04, 0x48,
        0x83, 0xCA, 0x08, 0x48, 0xB8, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x49, 0x39,
        0xC6, 0x74, 0x04, 0x48, 0x83, 0xCA, 0x10, 0x48, 0xB8, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
        0x66, 0x66, 0x49, 0x39, 0xC7, 0x74, 0x04, 0x48, 0x83, 0xCA, 0x20, 0x48, 0xC1, 0xE2, 0x20,
        0x48, 0x89, 0xC8, 0x48, 0x09, 0xD0, 0x48, 0x83, 0xC4, 0x08, 0x41, 0x5F, 0x41, 0x5E, 0x41,
        0x5D, 0x41, 0x5C, 0x5D, 0x5B, 0xC3,
    ];

    /// Hand-assembled translated block:
    ///   x1 = x0 * 3 + 5
    ///   r15 == rdi ? [ctx.host_scratch] = 1 : 0
    ///   clobbers rbx, rbp, r12, r13, r14, r15
    ///   rax = x1; jmp [ctx.exit_stub]
    ///
    /// Offsets are the CTX_* constants verified in ctx.rs tests.
    fn translated_block_bytes() -> Vec<u8> {
        let mut b = Vec::new();
        let off_x = CTX_X_OFF as i32;
        let off_exit = CTX_EXIT_STUB_OFF as i32;
        let off_scratch = CTX_HOST_SCRATCH_OFF as i32;
        // mov rax, [rdi + off_x]            48 8B 87 disp32
        b.extend_from_slice(&[0x48, 0x8B, 0x87]);
        b.extend_from_slice(&off_x.to_le_bytes());
        // lea rax, [rax + rax*2 + 5]       48 8D 44 40 05
        b.extend_from_slice(&[0x48, 0x8D, 0x44, 0x40, 0x05]);
        // mov [rdi + off_x + 8], rax       48 89 87 disp32
        b.extend_from_slice(&[0x48, 0x89, 0x87]);
        b.extend_from_slice(&(off_x + 8).to_le_bytes());
        // xor ecx, ecx                     31 C9
        b.extend_from_slice(&[0x31, 0xC9]);
        // cmp r15, rdi                     49 39 FF? (cmp r/m64, r64: 39 /r, reg=rdi(7), rm=r15(7) REX.W+B=0x49) -> 49 39 FF? ModRM 11 111 111=FF; yes
        b.extend_from_slice(&[0x49, 0x39, 0xFF]);
        // sete cl                          0F 94 C1
        b.extend_from_slice(&[0x0F, 0x94, 0xC1]);
        // mov [rdi + off_scratch], rcx     48 89 8F disp32
        b.extend_from_slice(&[0x48, 0x89, 0x8F]);
        b.extend_from_slice(&off_scratch.to_le_bytes());
        // mov r11, [rdi + off_exit]        4C 8B 9F disp32
        b.extend_from_slice(&[0x4C, 0x8B, 0x9F]);
        b.extend_from_slice(&off_exit.to_le_bytes());
        // clobber rbx, rbp, r12, r13, r14, r15
        b.extend_from_slice(&[0x48, 0xBB, 1, 2, 3, 4, 5, 6, 7, 8]); // mov rbx, imm64
        b.extend_from_slice(&[0x48, 0xBD, 1, 2, 3, 4, 5, 6, 7, 8]); // mov rbp, imm64
        b.extend_from_slice(&[0x49, 0xBC, 1, 2, 3, 4, 5, 6, 7, 8]); // mov r12, imm64
        b.extend_from_slice(&[0x49, 0xBD, 1, 2, 3, 4, 5, 6, 7, 8]); // mov r13, imm64
        b.extend_from_slice(&[0x49, 0xBE, 1, 2, 3, 4, 5, 6, 7, 8]); // mov r14, imm64
        b.extend_from_slice(&[0x49, 0xBF, 1, 2, 3, 4, 5, 6, 7, 8]); // mov r15, imm64
        // jmp r11                          41 FF E3
        b.extend_from_slice(&[0x41, 0xFF, 0xE3]);
        b
    }

    #[test]
    fn enter_exit_roundtrip_and_context_convention() {
        let cache = CodeCache::new(PAGE_SIZE * 4).unwrap();
        let tramp = Trampoline::emit(&cache).unwrap();
        assert_eq!(tramp.enter_rx % 16, 0);
        assert_eq!(tramp.exit_rx % 16, 0);
        assert_ne!(tramp.enter_rx, tramp.exit_rx);

        let block = translated_block_bytes();
        let a = cache.alloc(block.len(), 16).unwrap();
        cache.write_and_flush(a.offset, &block).unwrap();

        let mut ctx = Box::new(ThreadContext::new());
        ctx.set_x(0, 7);
        ctx.host_scratch = 0xFFFF;
        let ret = tramp.call(&mut ctx, a.rx_addr());
        assert_eq!(ret, 26);
        assert_eq!(ctx.x(1), 26);
        assert_eq!(ctx.host_scratch, 1, "r15 must equal the context pointer");
        assert_eq!(ctx.exit_stub, tramp.exit_rx);

        // Different input
        ctx.set_x(0, 100);
        let ret = tramp.call(&mut ctx, a.rx_addr());
        assert_eq!(ret, 305);
        assert_eq!(ctx.x(1), 305);
    }

    #[test]
    fn trampoline_preserves_host_callee_saved_registers() {
        let cache = CodeCache::new(PAGE_SIZE * 4).unwrap();
        let tramp = Trampoline::emit(&cache).unwrap();
        let block = translated_block_bytes();
        let a = cache.alloc(block.len(), 16).unwrap();
        cache.write_and_flush(a.offset, &block).unwrap();

        let wrap = cache.alloc(HOST_WRAP.len(), 16).unwrap();
        cache.write_and_flush(wrap.offset, &HOST_WRAP).unwrap();
        let wrap_f: extern "C" fn(u64, *mut ThreadContext, u64) -> u64 =
            unsafe { core::mem::transmute(wrap.rx_addr() as usize) };

        let mut ctx = Box::new(ThreadContext::new());
        ctx.set_x(0, 9);
        ctx.exit_stub = tramp.exit_rx;
        let r = wrap_f(tramp.enter_rx, &mut *ctx as *mut ThreadContext, a.rx_addr());
        let preserved_mask = r >> 32;
        let result = r & 0xFFFF_FFFF;
        assert_eq!(preserved_mask, 0, "host callee-saved regs were not restored");
        assert_eq!(result, 32);
        assert_eq!(ctx.x(1), 32);
        assert_eq!(ctx.host_scratch, 1);
    }
}
