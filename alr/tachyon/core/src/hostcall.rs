//! Calling x86-64 (host) functions from translated AArch64 code.
//!
//! AAPCS64 passes x0-x7 / v0-v7; SysV passes six integer registers and xmm0-xmm7. Guest x6/x7
//! and further guest stack words are placed on the host stack in order, which is exactly where
//! SysV expects integer arguments seven and up. Floating-point arguments occupy xmm0-xmm7 in
//! both ABIs, so they map one to one.

use std::arch::global_asm;

global_asm!(
    ".text",
    ".globl tachyon_host_call",
    ".type tachyon_host_call,@function",
    "tachyon_host_call:",
    // rdi=f  rsi=gp[6]  rdx=xmm[8][16B]  rcx=stack words  r8=count  r9=out[3 x u64]
    "push rbp",
    "mov rbp, rsp",
    "push r12",
    "push r13",
    "mov r12, r9",
    "mov r10, rdi",
    "mov r11, rsi",
    "mov rax, rdx",
    "lea r13, [r8*8 + 15]",
    "and r13, -16",
    "sub rsp, r13",
    // Whole pairs of words; the space is rounded up, and so is the source.
    "xor r13, r13",
    "2:",
    "cmp r13, r8",
    "jae 3f",
    "movups xmm0, [rcx + r13*8]",
    "movaps [rsp + r13*8], xmm0",
    "add r13, 2",
    "jmp 2b",
    "3:",
    "movups xmm0, [rax]",
    "movups xmm1, [rax + 16]",
    "movups xmm2, [rax + 32]",
    "movups xmm3, [rax + 48]",
    "movups xmm4, [rax + 64]",
    "movups xmm5, [rax + 80]",
    "movups xmm6, [rax + 96]",
    "movups xmm7, [rax + 112]",
    "mov rdi, [r11]",
    "mov rsi, [r11 + 8]",
    "mov rdx, [r11 + 16]",
    "mov rcx, [r11 + 24]",
    "mov r8,  [r11 + 32]",
    "mov r9,  [r11 + 40]",
    "mov eax, 8",
    "call r10",
    "mov [r12], rax",
    "movups [r12 + 8], xmm0",
    "lea rsp, [rbp - 16]",
    "pop r13",
    "pop r12",
    "pop rbp",
    "ret",
    ".size tachyon_host_call, .-tachyon_host_call",
);

// The same straight from and to guest state. Words are copied the size they were most likely
// stored in: a wider load that spans recent stores has to wait until they reach the cache.
global_asm!(
    ".text",
    ".globl tachyon_guest_call",
    ".type tachyon_guest_call,@function",
    "tachyon_guest_call:",
    // rdi=x[31]  rsi=v[32]  rdx=f  rcx=guest stack words  r8=count, even
    "push rbp",
    "mov rbp, rsp",
    "push r12",
    "push r13",
    "mov r12, rdi",
    "mov r13, rsi",
    "mov r10, rdx",
    "lea rax, [r8*8 + 16]",
    "sub rsp, rax",
    "mov rax, [rdi + 48]",
    "mov r9, [rdi + 56]",
    "mov [rsp], rax",
    "mov [rsp + 8], r9",
    "xor eax, eax",
    "2:",
    "cmp rax, r8",
    "jae 4f",
    "mov r9, [rcx + rax*8]",
    "mov r11, [rcx + rax*8 + 8]",
    "mov [rsp + rax*8 + 16], r9",
    "mov [rsp + rax*8 + 24], r11",
    "add rax, 2",
    "cmp rax, 8",
    "jb 2b",
    // Further away than most arguments, and most stores that are still under way.
    "3:",
    "cmp rax, r8",
    "jae 4f",
    "movups xmm0, [rcx + rax*8]",
    "movaps [rsp + rax*8 + 16], xmm0",
    "add rax, 2",
    "jmp 3b",
    "4:",
    "movaps xmm0, [r13]",
    "movaps xmm1, [r13 + 16]",
    "movaps xmm2, [r13 + 32]",
    "movaps xmm3, [r13 + 48]",
    "movaps xmm4, [r13 + 64]",
    "movaps xmm5, [r13 + 80]",
    "movaps xmm6, [r13 + 96]",
    "movaps xmm7, [r13 + 112]",
    "mov rdi, [r12]",
    "mov rsi, [r12 + 8]",
    "mov rdx, [r12 + 16]",
    "mov rcx, [r12 + 24]",
    "mov r8,  [r12 + 32]",
    "mov r9,  [r12 + 40]",
    "mov eax, 8",
    "call r10",
    "mov [r12], rax",
    "movaps [r13], xmm0",
    "lea rsp, [rbp - 16]",
    "pop r13",
    "pop r12",
    "pop rbp",
    "ret",
    ".size tachyon_guest_call, .-tachyon_guest_call",
);

extern "C" {
    /// Call the host function `f` with the arguments in the guest registers `x` and `v` and `n`
    /// (even) words of guest stack at `stack`, and put what it returns in x0 and v0.
    pub(crate) fn tachyon_guest_call(x: *mut u64, v: *mut u128, f: u64, stack: *const u64, n: u64);
    fn tachyon_host_call(f: u64, gp: *const u64, xmm: *const [u64; 2], stack: *const u64, n: u64, out: *mut u64);
}

/// Call the x86-64 function at `f`. `gp` are the six SysV integer argument registers,
/// `xmm` the eight vector argument registers, `stack` extra stack arguments.
/// Returns (rax, xmm0 as two u64).
///
/// # Safety
/// `f` must be a valid host function accepting these arguments.
pub unsafe fn host_call(f: u64, gp: &[u64; 6], xmm: &[[u64; 2]; 8], stack: &[u64]) -> (u64, [u64; 2]) {
    let mut out = [0u64; 3];
    // The copy goes by pairs: an odd last word is moved to a pair of its own.
    let mut padded;
    let stack = if stack.len() % 2 == 1 {
        padded = [0u64; 64];
        assert!(stack.len() < padded.len());
        padded[..stack.len()].copy_from_slice(stack);
        &padded[..stack.len() + 1]
    } else {
        stack
    };
    tachyon_host_call(f, gp.as_ptr(), xmm.as_ptr(), stack.as_ptr(), stack.len() as u64, out.as_mut_ptr());
    (out[0], [out[1], out[2]])
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn sum8(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64) -> u64 {
        a + 2 * b + 3 * c + 4 * d + 5 * e + 6 * f + 7 * g + 8 * h
    }
    extern "C" fn mix(a: u64, x: f64, b: u64, y: f64) -> f64 {
        a as f64 * x + b as f64 * y
    }
    extern "C" fn ret_big(a: u64) -> u64 {
        a ^ 0xDEAD_BEEF_0000_0001
    }

    #[test]
    fn integer_args_beyond_six_use_the_stack() {
        let gp = [1, 2, 3, 4, 5, 6];
        let xmm = [[0u64; 2]; 8];
        let (r, _) = unsafe { host_call(sum8 as usize as u64, &gp, &xmm, &[7, 8]) };
        assert_eq!(r, 1 + 4 + 9 + 16 + 25 + 36 + 49 + 64);
    }

    #[test]
    fn floats_travel_in_xmm_and_return_in_xmm0() {
        let gp = [3, 4, 0, 0, 0, 0];
        let mut xmm = [[0u64; 2]; 8];
        xmm[0][0] = 1.5f64.to_bits();
        xmm[1][0] = 2.0f64.to_bits();
        let (_, x0) = unsafe { host_call(mix as usize as u64, &gp, &xmm, &[]) };
        // mix(a=3, x=1.5, b=4, y=2.0) = 4.5 + 8.0
        assert_eq!(f64::from_bits(x0[0]), 12.5);
    }

    #[test]
    fn odd_stack_counts_keep_alignment() {
        for n in 0..9u64 {
            let stack = vec![0u64; n as usize];
            let (r, _) = unsafe { host_call(ret_big as usize as u64, &[5, 0, 0, 0, 0, 0], &[[0; 2]; 8], &stack) };
            assert_eq!(r, 5 ^ 0xDEAD_BEEF_0000_0001);
        }
    }
}
