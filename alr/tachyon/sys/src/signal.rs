//! Signal ABI structures and both-way converters:
//! sigset, sigaction (kernel and Bionic user layouts), siginfo, ucontext,
//! sigcontext and FP state (arm64 fpsimd <-> x86-64 FXSAVE).
//!
//! Kernel `rt_sigaction` layout is `{ handler, flags, restorer, mask }` (32
//! bytes) on both arm64 and x86-64; Bionic's user-visible `struct sigaction`
//! has a different field order on LP64 (`{ int flags; pad; handler; mask;
//! restorer; }`), so both conversions are provided.

use core::mem::size_of;
use core::ptr;

use crate::flags::{
    arm64_sa_flags_to_x86, arm64_signal_to_x86, x86_sa_flags_to_arm64, x86_signal_to_arm64,
    AUDIT_ARCH_AARCH64, AUDIT_ARCH_X86_64, SIGSYS,
};

#[inline(always)]
unsafe fn copy_bytes(src: *const u8, dst: *mut u8, len: usize) {
    ptr::copy(src, dst, len)
}

// ---------------------------------------------------------------------------
// sigset
// ---------------------------------------------------------------------------

/// Kernel sigset_t on both 64-bit ABIs: 64 bits, bit (signo - 1).
pub type KernelSigset = u64;
pub const SIGSET_KERNEL_SIZE: usize = 8;
/// glibc's userspace sigset_t on x86-64 is 128 bytes (16 words).
pub const SIGSET_GLIBC_SIZE: usize = 128;
/// Bionic's LP64 userspace sigset_t is the 8-byte kernel type.
pub const SIGSET_BIONIC_SIZE: usize = 8;

#[inline]
pub const fn sigset_kernel_bit(sig: i32) -> u64 {
    if sig >= 1 && sig <= 64 {
        1u64 << (sig - 1)
    } else {
        0
    }
}

#[inline]
pub const fn sigset_kernel_empty() -> u64 {
    0
}

#[inline]
pub const fn sigset_kernel_full() -> u64 {
    u64::MAX
}

#[inline]
pub const fn sigset_kernel_add(set: u64, sig: i32) -> u64 {
    set | sigset_kernel_bit(sig)
}

#[inline]
pub const fn sigset_kernel_del(set: u64, sig: i32) -> u64 {
    set & !sigset_kernel_bit(sig)
}

#[inline]
pub const fn sigset_kernel_has(set: u64, sig: i32) -> bool {
    (set & sigset_kernel_bit(sig)) != 0
}

/// arm64 and x86-64 kernel sigsets have the same 64-bit bit layout.
#[inline]
pub unsafe fn sigset_arm64_to_x86(src: *const KernelSigset, dst: *mut KernelSigset) {
    ptr::write_unaligned(dst, ptr::read_unaligned(src));
}

#[inline]
pub unsafe fn sigset_x86_to_arm64(src: *const KernelSigset, dst: *mut KernelSigset) {
    ptr::write_unaligned(dst, ptr::read_unaligned(src));
}

/// Expand an 8-byte kernel sigset to a 128-byte glibc-style sigset.
///
/// # Safety
/// `src` readable for 8 bytes, `dst` writable for 128 bytes.
#[inline]
pub unsafe fn sigset_kernel_to_glibc(src: *const KernelSigset, dst: *mut u8) {
    ptr::write_bytes(dst, 0, SIGSET_GLIBC_SIZE);
    ptr::write_unaligned(dst as *mut u64, ptr::read_unaligned(src));
}

/// Collapse a 128-byte glibc-style sigset to the 8-byte kernel sigset.
///
/// # Safety
/// `src` readable for 128 bytes, `dst` writable for 8 bytes.
#[inline]
pub unsafe fn sigset_glibc_to_kernel(src: *const u8, dst: *mut KernelSigset) {
    ptr::write_unaligned(dst, ptr::read_unaligned(src as *const u64));
}

/// Bionic LP64 sigset_t == kernel sigset_t.
#[inline]
pub unsafe fn sigset_bionic_to_kernel(src: *const u8, dst: *mut KernelSigset) {
    ptr::write_unaligned(dst, ptr::read_unaligned(src as *const u64));
}

#[inline]
pub unsafe fn sigset_kernel_to_bionic(src: *const KernelSigset, dst: *mut u8) {
    ptr::write_unaligned(dst as *mut u64, ptr::read_unaligned(src));
}

// ---------------------------------------------------------------------------
// sigaction
// ---------------------------------------------------------------------------

/// Kernel `struct __kernel_sigaction` on arm64 (32 bytes).
/// Layout: handler, flags, restorer, mask.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SigactionArm64 {
    pub sa_handler: u64,
    pub sa_flags: u64,
    pub sa_restorer: u64,
    pub sa_mask: u64,
}

/// Kernel `struct __kernel_sigaction` on x86-64 (32 bytes).
/// Same layout as arm64.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SigactionX86 {
    pub sa_handler: u64,
    pub sa_flags: u64,
    pub sa_restorer: u64,
    pub sa_mask: u64,
}

/// Bionic's LP64 userspace `struct sigaction` (32 bytes).
/// Layout: `int sa_flags; pad; union handler; sigset_t sa_mask; restorer`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BionicSigaction {
    pub sa_flags: i32,
    pub _pad: i32,
    pub sa_handler: u64,
    pub sa_mask: u64,
    pub sa_restorer: u64,
}

/// Kernel sigaction -> x86-64 kernel sigaction (translates SA_* flags).
///
/// # Safety
/// Both pointers must be valid for 32 bytes.
#[inline]
pub unsafe fn sigaction_arm64_to_x86(src: *const SigactionArm64, dst: *mut SigactionX86) {
    let s = ptr::read_unaligned(src);
    let d = SigactionX86 {
        sa_handler: s.sa_handler,
        sa_flags: arm64_sa_flags_to_x86(s.sa_flags as u32) as u64,
        sa_restorer: s.sa_restorer,
        sa_mask: s.sa_mask,
    };
    ptr::write_unaligned(dst, d);
}

/// x86-64 kernel sigaction -> arm64 kernel sigaction.
///
/// # Safety
/// Both pointers must be valid for 32 bytes.
#[inline]
pub unsafe fn sigaction_x86_to_arm64(src: *const SigactionX86, dst: *mut SigactionArm64) {
    let s = ptr::read_unaligned(src);
    let d = SigactionArm64 {
        sa_handler: s.sa_handler,
        sa_flags: x86_sa_flags_to_arm64(s.sa_flags as u32) as u64,
        sa_restorer: s.sa_restorer,
        sa_mask: s.sa_mask,
    };
    ptr::write_unaligned(dst, d);
}

/// Convert Bionic's user `struct sigaction` to the kernel syscall layout.
///
/// # Safety
/// Both pointers must be valid for 32 bytes.
#[inline]
pub unsafe fn bionic_sigaction_to_kernel(
    src: *const BionicSigaction,
    dst: *mut SigactionArm64,
) {
    let s = ptr::read_unaligned(src);
    let d = SigactionArm64 {
        sa_handler: s.sa_handler,
        sa_flags: (s.sa_flags as u32) as u64,
        sa_restorer: s.sa_restorer,
        sa_mask: s.sa_mask,
    };
    ptr::write_unaligned(dst, d);
}

/// Convert kernel sigaction layout back to Bionic's user layout.
///
/// # Safety
/// Both pointers must be valid for 32 bytes.
#[inline]
pub unsafe fn kernel_sigaction_to_bionic(
    src: *const SigactionArm64,
    dst: *mut BionicSigaction,
) {
    let s = ptr::read_unaligned(src);
    let d = BionicSigaction {
        sa_flags: s.sa_flags as i32,
        _pad: 0,
        sa_handler: s.sa_handler,
        sa_mask: s.sa_mask,
        sa_restorer: s.sa_restorer,
    };
    ptr::write_unaligned(dst, d);
}

// ---------------------------------------------------------------------------
// stack_t
// ---------------------------------------------------------------------------

/// `stack_t` for sigaltstack (24 bytes, identical on both ABIs).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StackT {
    pub ss_sp: u64,
    pub ss_flags: i32,
    pub _pad: i32,
    pub ss_size: u64,
}

#[inline]
pub unsafe fn stackt_arm64_to_x86(src: *const StackT, dst: *mut StackT) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<StackT>());
}

#[inline]
pub unsafe fn stackt_x86_to_arm64(src: *const StackT, dst: *mut StackT) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<StackT>());
}

// ---------------------------------------------------------------------------
// siginfo
// ---------------------------------------------------------------------------

pub const SI_MAX_SIZE: usize = 128;
pub const SYS_SECCOMP: i32 = 1;
pub const SYS_USER_DISPATCH: i32 = 2;

/// `siginfo_t` (128 bytes, 8-byte aligned, same layout on arm64 and x86-64).
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Siginfo {
    pub si_signo: i32,
    pub si_errno: i32,
    pub si_code: i32,
    pub _pad: i32,
    pub _sifields: [u8; 112],
}

impl Default for Siginfo {
    fn default() -> Self {
        Self {
            si_signo: 0,
            si_errno: 0,
            si_code: 0,
            _pad: 0,
            _sifields: [0; 112],
        }
    }
}

// Offsets inside siginfo_t (verified against asm-generic/siginfo.h with clang)
pub const SI_SIGNO_OFF: usize = 0;
pub const SI_ERRNO_OFF: usize = 4;
pub const SI_CODE_OFF: usize = 8;
pub const SI_FIELDS_OFF: usize = 16;
pub const SI_PID_OFF: usize = 16;
pub const SI_UID_OFF: usize = 20;
pub const SI_STATUS_OFF: usize = 24;
pub const SI_UTIME_OFF: usize = 32;
pub const SI_STIME_OFF: usize = 40;
pub const SI_ADDR_OFF: usize = 16;
pub const SI_TRAPNO_OFF: usize = 24;
pub const SI_ADDR_LSB_OFF: usize = 24;
pub const SI_BAND_OFF: usize = 16;
pub const SI_FD_OFF: usize = 24;
pub const SI_CALL_ADDR_OFF: usize = 16;
pub const SI_SYSCALL_OFF: usize = 24;
pub const SI_ARCH_OFF: usize = 28;
pub const SI_VALUE_OFF: usize = 24;

#[inline]
pub unsafe fn siginfo_signo(p: *const Siginfo) -> i32 {
    ptr::read_unaligned((p as *const u8).add(SI_SIGNO_OFF) as *const i32)
}

#[inline]
pub unsafe fn siginfo_code(p: *const Siginfo) -> i32 {
    ptr::read_unaligned((p as *const u8).add(SI_CODE_OFF) as *const i32)
}

#[inline]
pub unsafe fn siginfo_addr(p: *const Siginfo) -> u64 {
    ptr::read_unaligned((p as *const u8).add(SI_ADDR_OFF) as *const u64)
}

#[inline]
pub unsafe fn siginfo_pid(p: *const Siginfo) -> i32 {
    ptr::read_unaligned((p as *const u8).add(SI_PID_OFF) as *const i32)
}

#[inline]
pub unsafe fn siginfo_uid(p: *const Siginfo) -> u32 {
    ptr::read_unaligned((p as *const u8).add(SI_UID_OFF) as *const u32)
}

#[inline]
pub unsafe fn siginfo_status(p: *const Siginfo) -> i32 {
    ptr::read_unaligned((p as *const u8).add(SI_STATUS_OFF) as *const i32)
}

#[inline]
pub unsafe fn siginfo_set_signo(p: *mut Siginfo, v: i32) {
    ptr::write_unaligned((p as *mut u8).add(SI_SIGNO_OFF) as *mut i32, v);
}

#[inline]
pub unsafe fn siginfo_set_code(p: *mut Siginfo, v: i32) {
    ptr::write_unaligned((p as *mut u8).add(SI_CODE_OFF) as *mut i32, v);
}

#[inline]
pub unsafe fn siginfo_set_addr(p: *mut Siginfo, v: u64) {
    ptr::write_unaligned((p as *mut u8).add(SI_ADDR_OFF) as *mut u64, v);
}

/// x86-64 siginfo -> arm64 siginfo. Layouts are identical except that a
/// SIGSYS/seccomp siginfo carries `si_arch = AUDIT_ARCH_X86_64` and the x86
/// syscall number; both are rewritten to arm64 values.
///
/// # Safety
/// Both pointers must be valid for 128 bytes.
pub unsafe fn siginfo_x86_to_arm64(src: *const Siginfo, dst: *mut Siginfo) {
    copy_bytes(src as *const u8, dst as *mut u8, SI_MAX_SIZE);
    let signo = siginfo_signo(dst);
    if signo == SIGSYS {
        let code = siginfo_code(dst);
        if code == SYS_SECCOMP || code == SYS_USER_DISPATCH || code > 0 {
            let p = dst as *mut u8;
            let arch = ptr::read_unaligned(p.add(SI_ARCH_OFF) as *const u32);
            if arch == AUDIT_ARCH_X86_64 {
                ptr::write_unaligned(p.add(SI_ARCH_OFF) as *mut u32, AUDIT_ARCH_AARCH64);
            }
            let xnr = ptr::read_unaligned(p.add(SI_SYSCALL_OFF) as *const i32) as u32;
            if let Some(arm) = crate::sysnr::x86_nr_to_arm64(xnr) {
                ptr::write_unaligned(p.add(SI_SYSCALL_OFF) as *mut i32, arm as i32);
            }
        }
    }
}

/// arm64 siginfo -> x86-64 siginfo (see [`siginfo_x86_to_arm64`]).
///
/// # Safety
/// Both pointers must be valid for 128 bytes.
pub unsafe fn siginfo_arm64_to_x86(src: *const Siginfo, dst: *mut Siginfo) {
    copy_bytes(src as *const u8, dst as *mut u8, SI_MAX_SIZE);
    let signo = siginfo_signo(dst);
    if signo == SIGSYS {
        let code = siginfo_code(dst);
        if code == SYS_SECCOMP || code == SYS_USER_DISPATCH || code > 0 {
            let p = dst as *mut u8;
            let arch = ptr::read_unaligned(p.add(SI_ARCH_OFF) as *const u32);
            if arch == AUDIT_ARCH_AARCH64 {
                ptr::write_unaligned(p.add(SI_ARCH_OFF) as *mut u32, AUDIT_ARCH_X86_64);
            }
            let anr = ptr::read_unaligned(p.add(SI_SYSCALL_OFF) as *const i32) as u32;
            if let Some(x86) = crate::sysnr::arm64_nr_to_x86_exec(anr) {
                ptr::write_unaligned(p.add(SI_SYSCALL_OFF) as *mut i32, x86 as i32);
            }
        }
    }
}

/// Signal number translation for siginfo si_signo (identity on Linux).
#[inline]
pub unsafe fn siginfo_translate_signo(p: *mut Siginfo) {
    let s = siginfo_signo(p);
    siginfo_set_signo(p, arm64_signal_to_x86(s));
}

#[inline]
pub const fn signo_x86_to_arm64(s: i32) -> i32 {
    x86_signal_to_arm64(s)
}

// ---------------------------------------------------------------------------
// FP state: arm64 fpsimd_context <-> x86-64 FXSAVE area
// ---------------------------------------------------------------------------

pub const FPSIMD_MAGIC: u32 = 0x4650_8001;
pub const ESR_MAGIC: u32 = 0x4553_5201;
pub const POE_MAGIC: u32 = 0x504f_4530;

/// Header of the arm64 extended context records stored in sigcontext.__reserved.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Aarch64Ctx {
    pub magic: u32,
    pub size: u32,
}

/// arm64 `struct fpsimd_context` (528 bytes, 16-byte aligned in practice).
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug)]
pub struct FpsimdContext {
    pub head: Aarch64Ctx,
    pub fpsr: u32,
    pub fpcr: u32,
    pub vregs: [[u64; 2]; 32],
}

impl Default for FpsimdContext {
    fn default() -> Self {
        Self {
            head: Aarch64Ctx {
                magic: FPSIMD_MAGIC,
                size: size_of::<FpsimdContext>() as u32,
            },
            fpsr: 0,
            fpcr: 0,
            vregs: [[0; 2]; 32],
        }
    }
}

pub const FPSIMD_CONTEXT_SIZE: usize = 528;

/// x86-64 `struct _fpstate_64` (FXSAVE area, 512 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FpstateX86 {
    pub cwd: u16,
    pub swd: u16,
    pub twd: u16,
    pub fop: u16,
    pub rip: u64,
    pub rdp: u64,
    pub mxcsr: u32,
    pub mxcsr_mask: u32,
    pub st_space: [u32; 32],
    pub xmm_space: [u32; 64],
    pub reserved2: [u32; 12],
    pub reserved3: [u32; 12],
}

impl Default for FpstateX86 {
    fn default() -> Self {
        Self {
            cwd: 0x037f,
            swd: 0,
            twd: 0,
            fop: 0,
            rip: 0,
            rdp: 0,
            mxcsr: 0x1f80,
            mxcsr_mask: 0xffff,
            st_space: [0; 32],
            xmm_space: [0; 64],
            reserved2: [0; 12],
            reserved3: [0; 12],
        }
    }
}

// mxcsr bit definitions
const MXCSR_IE: u32 = 1 << 0;
const MXCSR_DE: u32 = 1 << 1;
const MXCSR_ZE: u32 = 1 << 2;
const MXCSR_OE: u32 = 1 << 3;
const MXCSR_UE: u32 = 1 << 4;
const MXCSR_PE: u32 = 1 << 5;
const MXCSR_IM: u32 = 1 << 7;
const MXCSR_DM: u32 = 1 << 8;
const MXCSR_ZM: u32 = 1 << 9;
const MXCSR_OM: u32 = 1 << 10;
const MXCSR_UM: u32 = 1 << 11;
const MXCSR_PM: u32 = 1 << 12;
const MXCSR_RC_SHIFT: u32 = 13;
const MXCSR_FZ: u32 = 1 << 15;

// arm64 fpcr/fpsr bit definitions
const FPCR_IOE: u32 = 1 << 8;
const FPCR_DZE: u32 = 1 << 9;
const FPCR_OFE: u32 = 1 << 10;
const FPCR_UFE: u32 = 1 << 11;
const FPCR_IXE: u32 = 1 << 12;
const FPCR_IDE: u32 = 1 << 15;
const FPCR_RMODE_SHIFT: u32 = 22;
const FPCR_FZ: u32 = 1 << 24;
const FPSR_IOC: u32 = 1 << 0;
const FPSR_DZC: u32 = 1 << 1;
const FPSR_OFC: u32 = 1 << 2;
const FPSR_UFC: u32 = 1 << 3;
const FPSR_IXC: u32 = 1 << 4;
const FPSR_IDC: u32 = 1 << 7;

fn arm_rmode_to_x86_rc(rm: u32) -> u32 {
    // arm: 0 RN, 1 RP(+inf), 2 RM(-inf), 3 RZ
    // x86: 0 RN, 1 RD(-inf), 2 RU(+inf), 3 RZ
    match rm & 3 {
        0 => 0,
        1 => 2,
        2 => 1,
        _ => 3,
    }
}

fn x86_rc_to_arm_rmode(rc: u32) -> u32 {
    match rc & 3 {
        0 => 0,
        1 => 2,
        2 => 1,
        _ => 3,
    }
}

/// Approximate FPCR -> MXCSR control-bit conversion (exception enables are
/// inverted into mask bits; rounding mode encoding differs).
pub fn fpcr_to_mxcsr_control(fpcr: u32) -> u32 {
    let mut mx = 0u32;
    if fpcr & FPCR_IOE == 0 {
        mx |= MXCSR_IM;
    }
    if fpcr & FPCR_IDE == 0 {
        mx |= MXCSR_DM;
    }
    if fpcr & FPCR_DZE == 0 {
        mx |= MXCSR_ZM;
    }
    if fpcr & FPCR_OFE == 0 {
        mx |= MXCSR_OM;
    }
    if fpcr & FPCR_UFE == 0 {
        mx |= MXCSR_UM;
    }
    if fpcr & FPCR_IXE == 0 {
        mx |= MXCSR_PM;
    }
    if fpcr & FPCR_FZ != 0 {
        mx |= MXCSR_FZ;
    }
    mx |= arm_rmode_to_x86_rc((fpcr >> FPCR_RMODE_SHIFT) & 3) << MXCSR_RC_SHIFT;
    mx
}

pub fn mxcsr_control_to_fpcr(mx: u32) -> u32 {
    let mut fpcr = 0u32;
    if mx & MXCSR_IM == 0 {
        fpcr |= FPCR_IOE;
    }
    if mx & MXCSR_DM == 0 {
        fpcr |= FPCR_IDE;
    }
    if mx & MXCSR_ZM == 0 {
        fpcr |= FPCR_DZE;
    }
    if mx & MXCSR_OM == 0 {
        fpcr |= FPCR_OFE;
    }
    if mx & MXCSR_UM == 0 {
        fpcr |= FPCR_UFE;
    }
    if mx & MXCSR_PM == 0 {
        fpcr |= FPCR_IXE;
    }
    if mx & MXCSR_FZ != 0 {
        fpcr |= FPCR_FZ;
    }
    fpcr |= x86_rc_to_arm_rmode((mx >> MXCSR_RC_SHIFT) & 3) << FPCR_RMODE_SHIFT;
    fpcr
}

/// Approximate FPSR cumulative flags -> MXCSR status bits.
pub fn fpsr_to_mxcsr_status(fpsr: u32) -> u32 {
    let mut mx = 0u32;
    if fpsr & FPSR_IOC != 0 {
        mx |= MXCSR_IE;
    }
    if fpsr & FPSR_IDC != 0 {
        mx |= MXCSR_DE;
    }
    if fpsr & FPSR_DZC != 0 {
        mx |= MXCSR_ZE;
    }
    if fpsr & FPSR_OFC != 0 {
        mx |= MXCSR_OE;
    }
    if fpsr & FPSR_UFC != 0 {
        mx |= MXCSR_UE;
    }
    if fpsr & FPSR_IXC != 0 {
        mx |= MXCSR_PE;
    }
    mx
}

pub fn mxcsr_status_to_fpsr(mx: u32) -> u32 {
    let mut fpsr = 0u32;
    if mx & MXCSR_IE != 0 {
        fpsr |= FPSR_IOC;
    }
    if mx & MXCSR_DE != 0 {
        fpsr |= FPSR_IDC;
    }
    if mx & MXCSR_ZE != 0 {
        fpsr |= FPSR_DZC;
    }
    if mx & MXCSR_OE != 0 {
        fpsr |= FPSR_OFC;
    }
    if mx & MXCSR_UE != 0 {
        fpsr |= FPSR_UFC;
    }
    if mx & MXCSR_PE != 0 {
        fpsr |= FPSR_IXC;
    }
    fpsr
}

/// Convert arm64 fpsimd_context to x86-64 FXSAVE fpstate.
/// v0..v15 low 128 bits become xmm0..xmm15; v16..v31 and x87 state are lost.
///
/// # Safety
/// Both pointers must be valid for their struct sizes (528 / 512 bytes).
pub unsafe fn fpsimd_to_fpstate_x86(src: *const FpsimdContext, dst: *mut FpstateX86) {
    let f = ptr::read_unaligned(src);
    let mut x = FpstateX86::default();
    x.mxcsr = fpcr_to_mxcsr_control(f.fpcr) | fpsr_to_mxcsr_status(f.fpsr);
    let xmm = x.xmm_space.as_mut_ptr() as *mut u8;
    let mut i = 0;
    while i < 16 {
        let v = f.vregs[i];
        ptr::write_unaligned(xmm.add(i * 16) as *mut u64, v[0]);
        ptr::write_unaligned(xmm.add(i * 16 + 8) as *mut u64, v[1]);
        i += 1;
    }
    ptr::write_unaligned(dst, x);
}

/// Convert x86-64 FXSAVE fpstate to arm64 fpsimd_context.
/// xmm0..xmm15 become v0..v15 low 128 bits; v16..v31 are zeroed; x87 state lost.
///
/// # Safety
/// Both pointers must be valid for their struct sizes (512 / 528 bytes).
pub unsafe fn fpstate_x86_to_fpsimd(src: *const FpstateX86, dst: *mut FpsimdContext) {
    let x = ptr::read_unaligned(src);
    let mut f = FpsimdContext::default();
    f.fpcr = mxcsr_control_to_fpcr(x.mxcsr);
    f.fpsr = mxcsr_status_to_fpsr(x.mxcsr);
    let xmm = x.xmm_space.as_ptr() as *const u8;
    let mut i = 0;
    while i < 16 {
        let lo = ptr::read_unaligned(xmm.add(i * 16) as *const u64);
        let hi = ptr::read_unaligned(xmm.add(i * 16 + 8) as *const u64);
        f.vregs[i] = [lo, hi];
        i += 1;
    }
    ptr::write_unaligned(dst, f);
}

// ---------------------------------------------------------------------------
// sigcontext / ucontext
// ---------------------------------------------------------------------------

/// arm64 kernel `struct sigcontext` (4384 bytes, 16-byte aligned).
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug)]
pub struct SigcontextArm64 {
    pub fault_address: u64,
    pub regs: [u64; 31],
    pub sp: u64,
    pub pc: u64,
    pub pstate: u64,
    pub _pad: u64,
    pub __reserved: [u8; 4096],
}

impl Default for SigcontextArm64 {
    fn default() -> Self {
        Self {
            fault_address: 0,
            regs: [0; 31],
            sp: 0,
            pc: 0,
            pstate: 0,
            _pad: 0,
            __reserved: [0; 4096],
        }
    }
}

/// arm64 kernel `struct ucontext` (4560 bytes, 16-byte aligned).
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug)]
pub struct UcontextArm64 {
    pub uc_flags: u64,
    pub uc_link: u64,
    pub uc_stack: StackT,
    pub uc_sigmask: KernelSigset,
    pub __linux_unused: [u8; 120],
    pub uc_mcontext: SigcontextArm64,
}

impl Default for UcontextArm64 {
    fn default() -> Self {
        Self {
            uc_flags: 0,
            uc_link: 0,
            uc_stack: StackT::default(),
            uc_sigmask: 0,
            __linux_unused: [0; 120],
            uc_mcontext: SigcontextArm64::default(),
        }
    }
}

/// x86-64 kernel `struct sigcontext` (256 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SigcontextX86 {
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rbp: u64,
    pub rbx: u64,
    pub rdx: u64,
    pub rax: u64,
    pub rcx: u64,
    pub rsp: u64,
    pub rip: u64,
    pub eflags: u64,
    pub cs: u16,
    pub gs: u16,
    pub fs: u16,
    pub ss: u16,
    pub err: u64,
    pub trapno: u64,
    pub oldmask: u64,
    pub cr2: u64,
    pub fpstate: u64,
    pub reserved1: [u64; 8],
}

/// x86-64 kernel `struct ucontext` (304 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UcontextX86 {
    pub uc_flags: u64,
    pub uc_link: u64,
    pub uc_stack: StackT,
    pub uc_mcontext: SigcontextX86,
    pub uc_sigmask: KernelSigset,
}

pub const X86_UC_FLAG_FP_XSTATE: u64 = 0x1;
pub const X86_UC_FLAG_SIGCONTEXT_SS: u64 = 0x2;
pub const X86_UC_FLAG_STRICT_RESTORE_SS: u64 = 0x4;

pub const ARM64_FPSIMD_RESERVED_OFF: usize = 288;
pub const X86_USER_CS: u16 = 0x33;
pub const X86_USER_SS: u16 = 0x2b;
pub const X86_USER_RFLAGS: u64 = 0x202;

/// Translate arm64 NZCV in pstate to x86 RFLAGS (SF/ZF/CF/OF).
#[inline]
pub fn pstate_to_eflags(pstate: u64) -> u64 {
    let mut e = X86_USER_RFLAGS;
    if pstate & (1 << 31) != 0 {
        e |= 1 << 7; // N -> SF
    }
    if pstate & (1 << 30) != 0 {
        e |= 1 << 6; // Z -> ZF
    }
    if pstate & (1 << 29) != 0 {
        e |= 1 << 0; // C -> CF
    }
    if pstate & (1 << 28) != 0 {
        e |= 1 << 11; // V -> OF
    }
    e
}

/// Translate x86 RFLAGS (SF/ZF/CF/OF) to arm64 NZCV in pstate.
#[inline]
pub fn eflags_to_pstate(eflags: u64) -> u64 {
    let mut p = 0u64;
    if eflags & (1 << 7) != 0 {
        p |= 1 << 31; // SF -> N
    }
    if eflags & (1 << 6) != 0 {
        p |= 1 << 30; // ZF -> Z
    }
    if eflags & (1 << 0) != 0 {
        p |= 1 << 29; // CF -> C
    }
    if eflags & (1 << 11) != 0 {
        p |= 1 << 28; // OF -> V
    }
    p
}

/// Locate the fpsimd_context inside an arm64 sigcontext (if present).
///
/// # Safety
/// `sc` must be valid for a full `SigcontextArm64`.
pub unsafe fn sigcontext_arm64_fpsimd(sc: *const SigcontextArm64) -> Option<*const FpsimdContext> {
    let base = (sc as *const u8).add(ARM64_FPSIMD_RESERVED_OFF);
    let len = 4096usize;
    let mut off = 0usize;
    while off + 8 <= len {
        let h = ptr::read_unaligned(base.add(off) as *const Aarch64Ctx);
        if h.magic == 0 {
            return None;
        }
        if h.size < 8 || h.size as usize > len - off {
            return None;
        }
        if h.magic == FPSIMD_MAGIC && h.size as usize >= size_of::<FpsimdContext>() {
            return Some(base.add(off) as *const FpsimdContext);
        }
        // ctx records are 16-byte aligned
        off += ((h.size as usize) + 15) & !15;
    }
    None
}

/// Write a fpsimd_context at the start of sigcontext.__reserved and terminate
/// the record list.
///
/// # Safety
/// `sc` must be valid; this zeroes the 4096-byte reserved area.
pub unsafe fn sigcontext_arm64_set_fpsimd(sc: *mut SigcontextArm64, f: *const FpsimdContext) {
    let base = (sc as *mut u8).add(ARM64_FPSIMD_RESERVED_OFF);
    ptr::write_bytes(base, 0, 4096);
    let val = ptr::read_unaligned(f);
    ptr::write_unaligned(base as *mut FpsimdContext, val);
    // Terminator record immediately after fpsimd_context (already zeroed).
}

/// Convert x86-64 sigcontext to arm64 sigcontext.
///
/// Register mapping (fixed, documented, lossy because x86-64 has 16 GPRs and
/// arm64 has 31):
///   rdi->x0, rsi->x1, rdx->x2, rcx->x3, r8->x4, r9->x5,
///   rax->x8, r10->x9, r11->x10,
///   rbx->x19, rbp->x29, r12->x20, r13->x21, r14->x22, r15->x23,
///   rsp->sp, rip->pc, eflags NZCV->pstate, cr2->fault_address.
/// x6,x7,x11..x18,x24..x28,x30 become 0. FP state is converted from the
/// fpstate pointer if it is non-null.
///
/// # Safety
/// `src` valid for SigcontextX86, `dst` valid and writable for SigcontextArm64.
pub unsafe fn sigcontext_x86_to_arm64(src: *const SigcontextX86, dst: *mut SigcontextArm64) {
    let s = ptr::read_unaligned(src);
    let mut d = SigcontextArm64::default();
    d.fault_address = s.cr2;
    d.regs[0] = s.rdi;
    d.regs[1] = s.rsi;
    d.regs[2] = s.rdx;
    d.regs[3] = s.rcx;
    d.regs[4] = s.r8;
    d.regs[5] = s.r9;
    d.regs[8] = s.rax;
    d.regs[9] = s.r10;
    d.regs[10] = s.r11;
    d.regs[19] = s.rbx;
    d.regs[29] = s.rbp;
    d.regs[20] = s.r12;
    d.regs[21] = s.r13;
    d.regs[22] = s.r14;
    d.regs[23] = s.r15;
    d.sp = s.rsp;
    d.pc = s.rip;
    d.pstate = eflags_to_pstate(s.eflags);
    if s.fpstate != 0 {
        let mut f = FpsimdContext::default();
        fpstate_x86_to_fpsimd(s.fpstate as *const FpstateX86, &mut f);
        ptr::copy_nonoverlapping(&f as *const FpsimdContext as *const u8, d.__reserved.as_mut_ptr(), size_of::<FpsimdContext>());
    }
    ptr::write_unaligned(dst, d);
}

/// Convert arm64 sigcontext to x86-64 sigcontext.
/// If `fpstate_out` is non-null it is filled with the converted FXSAVE state
/// and the resulting x86 `fpstate` pointer is set to it; otherwise fpstate is
/// zero. See [`sigcontext_x86_to_arm64`] for the (inverse) register mapping.
///
/// # Safety
/// `src` valid for SigcontextArm64, `dst` valid for SigcontextX86, and
/// `fpstate_out` either null or valid for FpstateX86.
pub unsafe fn sigcontext_arm64_to_x86(
    src: *const SigcontextArm64,
    dst: *mut SigcontextX86,
    fpstate_out: *mut FpstateX86,
) {
    let s = ptr::read_unaligned(src);
    let mut d = SigcontextX86::default();
    d.cr2 = s.fault_address;
    d.rdi = s.regs[0];
    d.rsi = s.regs[1];
    d.rdx = s.regs[2];
    d.rcx = s.regs[3];
    d.r8 = s.regs[4];
    d.r9 = s.regs[5];
    d.rax = s.regs[8];
    d.r10 = s.regs[9];
    d.r11 = s.regs[10];
    d.rbx = s.regs[19];
    d.rbp = s.regs[29];
    d.r12 = s.regs[20];
    d.r13 = s.regs[21];
    d.r14 = s.regs[22];
    d.r15 = s.regs[23];
    d.rsp = s.sp;
    d.rip = s.pc;
    d.eflags = pstate_to_eflags(s.pstate);
    d.cs = X86_USER_CS;
    d.ss = X86_USER_SS;
    if !fpstate_out.is_null() {
        let f = sigcontext_arm64_fpsimd(src);
        if let Some(fp) = f {
            fpsimd_to_fpstate_x86(fp, fpstate_out);
        } else {
            let def = FpsimdContext::default();
            fpsimd_to_fpstate_x86(&def, fpstate_out);
        }
        d.fpstate = fpstate_out as usize as u64;
    } else {
        d.fpstate = 0;
    }
    ptr::write_unaligned(dst, d);
}

/// Convert a host x86-64 kernel ucontext into an arm64 guest ucontext.
///
/// # Safety
/// Both pointers must be valid for their struct sizes.
pub unsafe fn ucontext_x86_to_arm64(src: *const UcontextX86, dst: *mut UcontextArm64) {
    let s = ptr::read_unaligned(src);
    let mut d = UcontextArm64::default();
    d.uc_flags = 0;
    d.uc_link = s.uc_link;
    d.uc_stack = s.uc_stack;
    d.uc_sigmask = s.uc_sigmask;
    sigcontext_x86_to_arm64(&s.uc_mcontext, &mut d.uc_mcontext);
    ptr::write_unaligned(dst, d);
}

/// Convert an arm64 guest ucontext into an x86-64 kernel ucontext.
/// `fpstate_out` receives converted FXSAVE state and is referenced by the
/// x86 `uc_mcontext.fpstate` pointer.
///
/// # Safety
/// `src` valid for UcontextArm64, `dst` valid for UcontextX86, `fpstate_out`
/// valid for FpstateX86.
pub unsafe fn ucontext_arm64_to_x86(
    src: *const UcontextArm64,
    dst: *mut UcontextX86,
    fpstate_out: *mut FpstateX86,
) {
    let s = ptr::read_unaligned(src);
    let mut d = UcontextX86::default();
    d.uc_flags = 0;
    d.uc_link = s.uc_link;
    d.uc_stack = s.uc_stack;
    d.uc_sigmask = s.uc_sigmask;
    sigcontext_arm64_to_x86(&s.uc_mcontext, &mut d.uc_mcontext, fpstate_out);
    ptr::write_unaligned(dst, d);
}

// ---------------------------------------------------------------------------
// compile-time layout checks
// ---------------------------------------------------------------------------

const _: () = {
    assert!(size_of::<SigactionArm64>() == 32);
    assert!(size_of::<SigactionX86>() == 32);
    assert!(size_of::<BionicSigaction>() == 32);
    assert!(size_of::<StackT>() == 24);
    assert!(size_of::<Siginfo>() == 128);
    assert!(size_of::<FpsimdContext>() == 528);
    assert!(size_of::<FpstateX86>() == 512);
    assert!(size_of::<SigcontextArm64>() == 4384);
    assert!(size_of::<UcontextArm64>() == 4560);
    assert!(size_of::<SigcontextX86>() == 256);
    assert!(size_of::<UcontextX86>() == 304);
};

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::offset_of;

    #[test]
    fn signal_layouts() {
        assert_eq!(offset_of!(UcontextArm64, uc_sigmask), 40);
        assert_eq!(offset_of!(UcontextArm64, __linux_unused), 48);
        assert_eq!(offset_of!(UcontextArm64, uc_mcontext), 176);
        assert_eq!(offset_of!(SigcontextArm64, fault_address), 0);
        assert_eq!(offset_of!(SigcontextArm64, regs), 8);
        assert_eq!(offset_of!(SigcontextArm64, sp), 256);
        assert_eq!(offset_of!(SigcontextArm64, pc), 264);
        assert_eq!(offset_of!(SigcontextArm64, pstate), 272);
        assert_eq!(offset_of!(SigcontextArm64, __reserved), 288);

        assert_eq!(offset_of!(UcontextX86, uc_mcontext), 40);
        assert_eq!(offset_of!(UcontextX86, uc_sigmask), 296);
        assert_eq!(offset_of!(SigcontextX86, rip), 128);
        assert_eq!(offset_of!(SigcontextX86, eflags), 136);
        assert_eq!(offset_of!(SigcontextX86, cr2), 176);
        assert_eq!(offset_of!(SigcontextX86, fpstate), 184);

        assert_eq!(offset_of!(FpstateX86, mxcsr), 24);
        assert_eq!(offset_of!(FpstateX86, xmm_space), 160);
        assert_eq!(offset_of!(FpsimdContext, fpsr), 8);
        assert_eq!(offset_of!(FpsimdContext, fpcr), 12);
        assert_eq!(offset_of!(FpsimdContext, vregs), 16);

        assert_eq!(offset_of!(Siginfo, _sifields), 16);
    }

    #[test]
    fn sigset_helpers() {
        let mut s = sigset_kernel_empty();
        assert!(!sigset_kernel_has(s, 9));
        s = sigset_kernel_add(s, 9);
        assert!(sigset_kernel_has(s, 9));
        assert_eq!(s, 1 << 8);
        s = sigset_kernel_add(s, 64);
        assert_eq!(s, (1 << 8) | (1 << 63));
        s = sigset_kernel_del(s, 9);
        assert!(!sigset_kernel_has(s, 9));
        assert!(sigset_kernel_has(s, 64));
        let mut glibc = [0xffu8; SIGSET_GLIBC_SIZE];
        unsafe { sigset_kernel_to_glibc(&s, glibc.as_mut_ptr()) };
        assert_eq!(&glibc[..8], &s.to_ne_bytes());
        assert!(glibc[8..].iter().all(|&b| b == 0));
        let mut back = 0u64;
        unsafe { sigset_glibc_to_kernel(glibc.as_ptr(), &mut back) };
        assert_eq!(back, s);
        let mut bionic = [0u8; 8];
        unsafe { sigset_kernel_to_bionic(&s, bionic.as_mut_ptr()) };
        let mut k2 = 0u64;
        unsafe { sigset_bionic_to_kernel(bionic.as_ptr(), &mut k2) };
        assert_eq!(k2, s);
    }

    #[test]
    fn sigaction_kernel_and_bionic_roundtrip() {
        let a = BionicSigaction {
            sa_flags: (crate::flags::SA_SIGINFO | crate::flags::SA_RESTART) as i32,
            _pad: 0,
            sa_handler: 0x1234_5678,
            sa_mask: 1 << 10,
            sa_restorer: 0xfeed_face,
        };
        let mut k = SigactionArm64::default();
        unsafe { bionic_sigaction_to_kernel(&a, &mut k) };
        assert_eq!(k.sa_handler, a.sa_handler);
        assert_eq!(k.sa_flags, a.sa_flags as u64);
        assert_eq!(k.sa_mask, a.sa_mask);
        assert_eq!(k.sa_restorer, a.sa_restorer);
        let mut b = BionicSigaction::default();
        unsafe { kernel_sigaction_to_bionic(&k, &mut b) };
        assert_eq!(a, b);

        let mut x = SigactionX86::default();
        unsafe { sigaction_arm64_to_x86(&k, &mut x) };
        assert_eq!(x.sa_handler, k.sa_handler);
        assert_eq!(x.sa_flags, k.sa_flags);
        assert_eq!(x.sa_mask, k.sa_mask);
        assert_eq!(x.sa_restorer, k.sa_restorer);
        let mut k2 = SigactionArm64::default();
        unsafe { sigaction_x86_to_arm64(&x, &mut k2) };
        assert_eq!(k, k2);
    }

    #[test]
    fn fp_conversion_maps_xmm_and_fpcr() {
        let mut f = FpsimdContext::default();
        f.fpcr = FPCR_IOE | FPCR_FZ | (1 << FPCR_RMODE_SHIFT); // RP
        f.fpsr = FPSR_DZC | FPSR_IXC;
        for i in 0..32 {
            f.vregs[i] = [0x1000 + i as u64, 0x2000 + i as u64];
        }
        let mut x = FpstateX86::default();
        unsafe { fpsimd_to_fpstate_x86(&f, &mut x) };
        assert_eq!(x.mxcsr & MXCSR_IM, 0); // IOE set -> unmasked
        assert_eq!(x.mxcsr & MXCSR_ZM, MXCSR_ZM); // DZE clear -> masked
        assert_eq!(x.mxcsr & MXCSR_FZ, MXCSR_FZ);
        assert_eq!((x.mxcsr >> MXCSR_RC_SHIFT) & 3, 2); // RP -> RU
        assert_eq!(x.mxcsr & MXCSR_ZE, MXCSR_ZE);
        assert_eq!(x.mxcsr & MXCSR_PE, MXCSR_PE);
        for i in 0..16 {
            let lo = x.xmm_space[i * 4] as u64 | ((x.xmm_space[i * 4 + 1] as u64) << 32);
            let hi = x.xmm_space[i * 4 + 2] as u64 | ((x.xmm_space[i * 4 + 3] as u64) << 32);
            assert_eq!(lo, f.vregs[i][0]);
            assert_eq!(hi, f.vregs[i][1]);
        }
        let mut f2 = FpsimdContext::default();
        unsafe { fpstate_x86_to_fpsimd(&x, &mut f2) };
        assert_eq!(f2.head, f.head);
        assert_eq!(f2.fpcr, f.fpcr);
        assert_eq!(f2.fpsr, f.fpsr);
        for i in 0..16 {
            assert_eq!(f2.vregs[i], f.vregs[i]);
        }
        for i in 16..32 {
            assert_eq!(f2.vregs[i], [0, 0]);
        }
    }

    #[test]
    fn pstate_eflags_roundtrip() {
        let p = (1 << 31) | (1 << 29); // N and C
        let e = pstate_to_eflags(p);
        assert!(e & (1 << 7) != 0);
        assert!(e & (1 << 0) != 0);
        assert_eq!(eflags_to_pstate(e), p);
        let p2 = (1 << 30) | (1 << 28); // Z and V
        assert_eq!(eflags_to_pstate(pstate_to_eflags(p2)), p2);
    }

    #[test]
    fn ucontext_roundtrip_via_x86() {
        let mut a = UcontextArm64::default();
        a.uc_flags = 0;
        a.uc_link = 0x1234;
        a.uc_stack = StackT {
            ss_sp: 0x7fff_0000,
            ss_flags: 0,
            _pad: 0,
            ss_size: 0x8000,
        };
        a.uc_sigmask = 0x55;
        for i in 0..31 {
            a.uc_mcontext.regs[i] = 0xa000 + i as u64;
        }
        a.uc_mcontext.sp = 0x7fff_1234;
        a.uc_mcontext.pc = 0x4000_1000;
        a.uc_mcontext.pstate = (1 << 31) | (1 << 30);
        a.uc_mcontext.fault_address = 0xdead_beef;
        let mut fps = FpsimdContext::default();
        fps.fpcr = 0;
        fps.fpsr = FPSR_OFC;
        fps.vregs[0] = [0x1111_2222_3333_4444, 0x5555_6666_7777_8888];
        unsafe { sigcontext_arm64_set_fpsimd(&mut a.uc_mcontext, &fps) };

        let mut x = UcontextX86::default();
        let mut fpx = FpstateX86::default();
        unsafe { ucontext_arm64_to_x86(&a, &mut x, &mut fpx) };
        assert_eq!(x.uc_mcontext.rdi, 0xa000);
        assert_eq!(x.uc_mcontext.rsp, 0x7fff_1234);
        assert_eq!(x.uc_mcontext.rip, 0x4000_1000);
        assert_eq!(x.uc_mcontext.cr2, 0xdead_beef);
        assert_eq!(x.uc_mcontext.fpstate, &fpx as *const _ as u64);
        assert_eq!(x.uc_sigmask, 0x55);
        assert_eq!(x.uc_mcontext.eflags & (1 << 7), 1 << 7);
        assert_eq!(x.uc_mcontext.eflags & (1 << 6), 1 << 6);

        // now convert back, pointing x86 fpstate at the same fpx
        let mut a2 = UcontextArm64::default();
        unsafe { ucontext_x86_to_arm64(&x, &mut a2) };
        assert_eq!(a2.uc_stack, a.uc_stack);
        assert_eq!(a2.uc_sigmask, a.uc_sigmask);
        assert_eq!(a2.uc_mcontext.sp, a.uc_mcontext.sp);
        assert_eq!(a2.uc_mcontext.pc, a.uc_mcontext.pc);
        assert_eq!(a2.uc_mcontext.pstate, a.uc_mcontext.pstate);
        assert_eq!(a2.uc_mcontext.fault_address, a.uc_mcontext.fault_address);
        assert_eq!(a2.uc_mcontext.regs[0], a.uc_mcontext.regs[0]);
        assert_eq!(a2.uc_mcontext.regs[5], a.uc_mcontext.regs[5]);
        assert_eq!(a2.uc_mcontext.regs[19], a.uc_mcontext.regs[19]);
        assert_eq!(a2.uc_mcontext.regs[29], a.uc_mcontext.regs[29]);
        // fpsimd was preserved through xmm0
        let f2 = unsafe { sigcontext_arm64_fpsimd(&a2.uc_mcontext) }
            .map(|p| unsafe { ptr::read_unaligned(p) })
            .unwrap();
        assert_eq!(f2.vregs[0], [0x1111_2222_3333_4444, 0x5555_6666_7777_8888]);
        assert_eq!(f2.fpsr, FPSR_OFC);
    }

    #[test]
    fn siginfo_identity_and_sigsys_translation() {
        let mut s = Siginfo::default();
        unsafe {
            siginfo_set_signo(&mut s, crate::flags::SIGSEGV);
            siginfo_set_code(&mut s, 1); // SEGV_MAPERR
            siginfo_set_addr(&mut s, 0xdead_0000);
        }
        let mut s2 = Siginfo::default();
        unsafe { siginfo_x86_to_arm64(&s, &mut s2) };
        assert_eq!(s, s2);
        unsafe { siginfo_arm64_to_x86(&s, &mut s2) };
        assert_eq!(s, s2);

        // SIGSYS carried through seccomp: x86 arch/syscall -> arm64
        let mut sigsys = Siginfo::default();
        unsafe {
            siginfo_set_signo(&mut sigsys, SIGSYS);
            siginfo_set_code(&mut sigsys, SYS_SECCOMP);
            let p = &mut sigsys as *mut Siginfo as *mut u8;
            ptr::write_unaligned(p.add(SI_ARCH_OFF) as *mut u32, AUDIT_ARCH_X86_64);
            ptr::write_unaligned(p.add(SI_SYSCALL_OFF) as *mut i32, 1); // x86 write
        }
        let mut arm = Siginfo::default();
        unsafe { siginfo_x86_to_arm64(&sigsys, &mut arm) };
        let p = &arm as *const Siginfo as *const u8;
        assert_eq!(unsafe { ptr::read_unaligned(p.add(SI_ARCH_OFF) as *const u32) }, AUDIT_ARCH_AARCH64);
        assert_eq!(unsafe { ptr::read_unaligned(p.add(SI_SYSCALL_OFF) as *const i32) }, 64); // arm64 write

        let mut back = Siginfo::default();
        unsafe { siginfo_arm64_to_x86(&arm, &mut back) };
        let p = &back as *const Siginfo as *const u8;
        assert_eq!(unsafe { ptr::read_unaligned(p.add(SI_ARCH_OFF) as *const u32) }, AUDIT_ARCH_X86_64);
        assert_eq!(unsafe { ptr::read_unaligned(p.add(SI_SYSCALL_OFF) as *const i32) }, 1);
    }

    #[test]
    fn fpsimd_scan_respects_terminator() {
        let mut sc = SigcontextArm64::default();
        // empty reserved area -> no fpsimd
        assert!(unsafe { sigcontext_arm64_fpsimd(&sc) }.is_none());
        let f = FpsimdContext::default();
        unsafe { sigcontext_arm64_set_fpsimd(&mut sc, &f) };
        let got = unsafe { sigcontext_arm64_fpsimd(&sc) }.unwrap();
        let g = unsafe { ptr::read_unaligned(got) };
        assert_eq!(g.head.magic, FPSIMD_MAGIC);
        assert_eq!(g.head.size as usize, 528);
    }

    // silence unused import warnings for constants that are part of the public
    // re-export surface but not all exercised here
    #[test]
    fn flag_constants_are_wired() {
        use crate::flags::{
            SA_RESTORER, SIG_BLOCK, SIG_SETMASK, SIG_UNBLOCK, SS_AUTODISARM, SS_DISABLE,
            SS_ONSTACK,
        };
        let _ = SIG_BLOCK + SIG_UNBLOCK + SIG_SETMASK;
        let _ = SS_ONSTACK + SS_DISABLE + SS_AUTODISARM;
        let _ = SA_RESTORER;
    }
}
