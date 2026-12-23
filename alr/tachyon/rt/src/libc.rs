//! Minimal Linux x86-64 libc bindings (extern "C" declarations only, no libc crate).
//!
//! All struct layouts were verified against glibc headers on x86-64 Linux
//! (`offsetof`/`sizeof` program, see REPORT.md).

#![allow(non_camel_case_types, non_upper_case_globals)]

use core::ffi::{c_char, c_int, c_long, c_uint, c_void};

pub type size_t = usize;
pub type off_t = i64;
pub type pid_t = i32;

// ---------------------------------------------------------------------------
// Constants (Linux x86-64)
// ---------------------------------------------------------------------------

pub const PROT_NONE: c_int = 0;
pub const PROT_READ: c_int = 1;
pub const PROT_WRITE: c_int = 2;
pub const PROT_EXEC: c_int = 4;

pub const MAP_PRIVATE: c_int = 0x02;
pub const MAP_FIXED: c_int = 0x10;
pub const MAP_ANONYMOUS: c_int = 0x20;
pub const MAP_NORESERVE: c_int = 0x4000;
pub const MAP_FIXED_NOREPLACE: c_int = 0x100000;
pub const MAP_SHARED: c_int = 0x01;

pub const MFD_CLOEXEC: c_uint = 1;

pub const SIGILL: c_int = 4;
pub const SIGTRAP: c_int = 5;
pub const SIGBUS: c_int = 7;
pub const SIGFPE: c_int = 8;
pub const SIGKILL: c_int = 9;
pub const SIGSEGV: c_int = 11;

pub const SA_SIGINFO: c_int = 4;
pub const SA_ONSTACK: c_int = 0x08000000;
pub const SA_RESTART: c_int = 0x10000000;

pub const SIG_DFL: usize = 0;
pub const SIG_IGN: usize = 1;

pub const SYS_mprotect: c_long = 10;
pub const SYS_munmap: c_long = 11;

// x86-64 ucontext greg indices (verified against sys/ucontext.h).
pub const REG_R8: usize = 0;
pub const REG_R9: usize = 1;
pub const REG_R10: usize = 2;
pub const REG_R11: usize = 3;
pub const REG_R12: usize = 4;
pub const REG_R13: usize = 5;
pub const REG_R14: usize = 6;
pub const REG_R15: usize = 7;
pub const REG_RDI: usize = 8;
pub const REG_RSI: usize = 9;
pub const REG_RBP: usize = 10;
pub const REG_RBX: usize = 11;
pub const REG_RDX: usize = 12;
pub const REG_RAX: usize = 13;
pub const REG_RCX: usize = 14;
pub const REG_RSP: usize = 15;
pub const REG_RIP: usize = 16;
pub const REG_EFL: usize = 17;
pub const REG_CSGSFS: usize = 18;
pub const REG_ERR: usize = 19;
pub const REG_TRAPNO: usize = 20;
pub const REG_OLDMASK: usize = 21;
pub const REG_CR2: usize = 22;
pub const NGREG: usize = 23;

// ---------------------------------------------------------------------------
// Structs
// ---------------------------------------------------------------------------

/// glibc `sigset_t` on x86-64: 1024 bits = 128 bytes.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SigSet {
    pub val: [u64; 16],
}

impl SigSet {
    pub const fn empty() -> Self {
        SigSet { val: [0; 16] }
    }
}

/// glibc `struct sigaction` on x86-64 (sizeof 152, verified):
/// sa_handler@0, sa_mask@8 (128 bytes), sa_flags@136, sa_restorer@144.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SigAction {
    pub sa_handler: usize,
    pub sa_mask: SigSet,
    pub sa_flags: c_int,
    pub sa_restorer: usize,
}

impl SigAction {
    pub const fn empty() -> Self {
        SigAction {
            sa_handler: SIG_DFL,
            sa_mask: SigSet::empty(),
            sa_flags: 0,
            sa_restorer: 0,
        }
    }
}

/// Kernel/glibc `siginfo_t` (sizeof 128). Only the fields we use are named.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SigInfo {
    pub si_signo: c_int,
    pub si_errno: c_int,
    pub si_code: c_int,
    pub _pad0: c_int,
    /// Union member `si_addr` at offset 16.
    pub si_addr: usize,
    _rest: [u8; 104],
}

impl SigInfo {
    pub fn addr(&self) -> u64 {
        self.si_addr as u64
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct StackT {
    pub ss_sp: usize,
    pub ss_flags: c_int,
    _pad: c_int,
    pub ss_size: usize,
}

/// `mcontext_t` on x86-64: gregs[23] (184 bytes) + fpregs ptr + reserved[8] = 256.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MContext {
    pub gregs: [i64; NGREG],
    pub fpregs: usize,
    pub _reserved1: [u64; 8],
}

/// `ucontext_t` on x86-64 (sizeof 968, verified offsets):
/// uc_flags@0, uc_link@8, uc_stack@16 (24 bytes), uc_mcontext@40 (256 bytes),
/// uc_sigmask@296 (128 bytes), rest @424..968.
#[repr(C)]
pub struct UContext {
    pub uc_flags: u64,
    pub uc_link: usize,
    pub uc_stack: StackT,
    pub uc_mcontext: MContext,
    pub uc_sigmask: SigSet,
    _unused: [u8; 544],
}

impl UContext {
    #[inline]
    pub fn reg(&self, idx: usize) -> u64 {
        self.uc_mcontext.gregs[idx] as u64
    }
    #[inline]
    pub fn set_reg(&mut self, idx: usize, v: u64) {
        self.uc_mcontext.gregs[idx] = v as i64;
    }
    #[inline]
    pub fn rip(&self) -> u64 {
        self.reg(REG_RIP)
    }
    #[inline]
    pub fn set_rip(&mut self, v: u64) {
        self.set_reg(REG_RIP, v)
    }
    #[inline]
    pub fn rsp(&self) -> u64 {
        self.reg(REG_RSP)
    }
    #[inline]
    pub fn set_rsp(&mut self, v: u64) {
        self.set_reg(REG_RSP, v)
    }
    #[inline]
    pub fn rax(&self) -> u64 {
        self.reg(REG_RAX)
    }
    #[inline]
    pub fn set_rax(&mut self, v: u64) {
        self.set_reg(REG_RAX, v)
    }
    #[inline]
    pub fn rdi(&self) -> u64 {
        self.reg(REG_RDI)
    }
    #[inline]
    pub fn set_rdi(&mut self, v: u64) {
        self.set_reg(REG_RDI, v)
    }
    #[inline]
    pub fn rsi(&self) -> u64 {
        self.reg(REG_RSI)
    }
    #[inline]
    pub fn rdx(&self) -> u64 {
        self.reg(REG_RDX)
    }
    #[inline]
    pub fn rcx(&self) -> u64 {
        self.reg(REG_RCX)
    }
    #[inline]
    pub fn rbx(&self) -> u64 {
        self.reg(REG_RBX)
    }
    #[inline]
    pub fn rbp(&self) -> u64 {
        self.reg(REG_RBP)
    }
    #[inline]
    pub fn r8(&self) -> u64 {
        self.reg(REG_R8)
    }
    #[inline]
    pub fn r9(&self) -> u64 {
        self.reg(REG_R9)
    }
    #[inline]
    pub fn r10(&self) -> u64 {
        self.reg(REG_R10)
    }
    #[inline]
    pub fn r11(&self) -> u64 {
        self.reg(REG_R11)
    }
    #[inline]
    pub fn r12(&self) -> u64 {
        self.reg(REG_R12)
    }
    #[inline]
    pub fn r13(&self) -> u64 {
        self.reg(REG_R13)
    }
    #[inline]
    pub fn r14(&self) -> u64 {
        self.reg(REG_R14)
    }
    #[inline]
    pub fn r15(&self) -> u64 {
        self.reg(REG_R15)
    }
    /// Page-fault error code (`REG_ERR`): bit 0 = protection violation, bit 1 = write.
    #[inline]
    pub fn err(&self) -> u64 {
        self.reg(REG_ERR)
    }
    #[inline]
    pub fn trapno(&self) -> u64 {
        self.reg(REG_TRAPNO)
    }
    #[inline]
    pub fn cr2(&self) -> u64 {
        self.reg(REG_CR2)
    }
}

// ---------------------------------------------------------------------------
// extern "C" declarations
// ---------------------------------------------------------------------------

extern "C" {
    pub fn mmap(
        addr: *mut c_void,
        len: size_t,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        offset: off_t,
    ) -> *mut c_void;
    pub fn munmap(addr: *mut c_void, len: size_t) -> c_int;
    pub fn mprotect(addr: *mut c_void, len: size_t, prot: c_int) -> c_int;
    pub fn memfd_create(name: *const c_char, flags: c_uint) -> c_int;
    pub fn ftruncate(fd: c_int, len: off_t) -> c_int;
    pub fn close(fd: c_int) -> c_int;
    pub fn dup3(from: c_int, to: c_int, flags: c_int) -> c_int;
    pub fn lseek(fd: c_int, offset: off_t, whence: c_int) -> off_t;
    pub fn pipe2(ends: *mut c_int, flags: c_int) -> c_int;
    pub fn read(fd: c_int, buf: *mut c_void, len: size_t) -> isize;
    pub fn syscall(num: c_long, ...) -> c_long;
    #[cfg_attr(target_os = "android", link_name = "__errno")]
    pub fn __errno_location() -> *mut c_int;
    pub fn sigaction(sig: c_int, act: *const SigAction, old: *mut SigAction) -> c_int;
    pub fn sigaltstack(ss: *const StackT, old: *mut StackT) -> c_int;
    pub fn sigemptyset(set: *mut SigSet) -> c_int;
    pub fn raise(sig: c_int) -> c_int;
    pub fn getpid() -> pid_t;
    pub fn fork() -> pid_t;
    pub fn waitpid(pid: pid_t, status: *mut c_int, options: c_int) -> pid_t;
    pub fn _exit(status: c_int) -> !;
    pub fn getpagesize() -> c_int;
}

#[inline]
pub fn errno() -> c_int {
    unsafe { *__errno_location() }
}

/// Raw `mprotect` syscall: usable from a signal handler (no libc state).
#[inline]
pub unsafe fn raw_mprotect(addr: u64, len: usize, prot: c_int) -> i64 {
    syscall(SYS_mprotect, addr as c_long, len as c_long, prot as c_long) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struct_layout_matches_glibc_x86_64() {
        use core::mem::{align_of, offset_of, size_of};
        assert_eq!(size_of::<SigSet>(), 128);
        assert_eq!(size_of::<SigAction>(), 152);
        assert_eq!(offset_of!(SigAction, sa_handler), 0);
        assert_eq!(offset_of!(SigAction, sa_mask), 8);
        assert_eq!(offset_of!(SigAction, sa_flags), 136);
        assert_eq!(offset_of!(SigAction, sa_restorer), 144);
        assert_eq!(size_of::<SigInfo>(), 128);
        assert_eq!(offset_of!(SigInfo, si_signo), 0);
        assert_eq!(offset_of!(SigInfo, si_errno), 4);
        assert_eq!(offset_of!(SigInfo, si_code), 8);
        assert_eq!(offset_of!(SigInfo, si_addr), 16);
        assert_eq!(size_of::<StackT>(), 24);
        assert_eq!(size_of::<MContext>(), 256);
        assert_eq!(offset_of!(MContext, gregs), 0);
        assert_eq!(offset_of!(MContext, fpregs), 184);
        assert_eq!(size_of::<UContext>(), 968);
        assert_eq!(offset_of!(UContext, uc_flags), 0);
        assert_eq!(offset_of!(UContext, uc_link), 8);
        assert_eq!(offset_of!(UContext, uc_stack), 16);
        assert_eq!(offset_of!(UContext, uc_mcontext), 40);
        assert_eq!(offset_of!(UContext, uc_sigmask), 296);
        assert!(align_of::<UContext>() >= 8);
        assert_eq!(NGREG, 23);
    }
}
