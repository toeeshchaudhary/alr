//! Syscall dispatcher: arm64 Linux/Bionic syscall number + arguments in,
//! host x86-64 syscall performed, raw Linux return value (-errno on error) out.

use core::arch::global_asm;
use core::mem::size_of;
use core::ptr;

use crate::errno::{E2BIG, EINVAL, ENOSYS};
use crate::flags::{
    arm64_open_flags_to_x86, arm64_prot_to_x86, prctl_is_arm64_only, x86_open_flags_to_arm64,
    SA_RESTORER,
};
use crate::signal::{
    sigaction_arm64_to_x86, sigaction_x86_to_arm64, SigactionArm64, SigactionX86,
};
use crate::structs::{
    epoll_event_arm64_to_x86, epoll_events_x86_inplace_expand, stat_x86_to_arm64, EpollEventArm64,
    EpollEventX86, OpenHow, StatArm64, StatX86,
};
use crate::sysnr::{lookup, Action, Handler};

// x86-64 signal restorer: the x86-64 kernel requires a valid restorer address
// for handlers installed with SA_RESTORER. It is just `rt_sigreturn`.
global_asm!(
    r#"
    .text
    .globl tachyon_x86_restore_rt
    .type tachyon_x86_restore_rt, @function
tachyon_x86_restore_rt:
    mov rax, 15
    syscall
    .size tachyon_x86_restore_rt, .-tachyon_x86_restore_rt
    .section .note.GNU-stack,"",@progbits
"#
);

extern "C" {
    fn tachyon_x86_restore_rt();
}

/// Address of the built-in x86-64 rt_sigreturn restorer.
#[inline]
pub fn host_restore_rt_addr() -> u64 {
    tachyon_x86_restore_rt as *const () as usize as u64
}

/// Perform a raw x86-64 syscall with six register arguments.
///
/// Returns the raw kernel return value: non-negative on success, `-errno`
/// (range [-4095, -1]) on failure. Clobbers rcx and r11 as required by the
/// x86-64 syscall ABI.
#[inline(always)]
pub unsafe fn raw_syscall6(
    nr: usize,
    a1: usize,
    a2: usize,
    a3: usize,
    a4: usize,
    a5: usize,
    a6: usize,
) -> isize {
    let ret: isize;
    core::arch::asm!(
        "syscall",
        inlateout("rax") nr => ret,
        in("rdi") a1,
        in("rsi") a2,
        in("rdx") a3,
        in("r10") a4,
        in("r8") a5,
        in("r9") a6,
        out("rcx") _,
        out("r11") _,
        options(nostack)
    );
    ret
}

#[inline(always)]
unsafe fn syscall6(nr: u32, args: &[u64; 6]) -> isize {
    raw_syscall6(
        nr as usize,
        args[0] as usize,
        args[1] as usize,
        args[2] as usize,
        args[3] as usize,
        args[4] as usize,
        args[5] as usize,
    )
}

#[inline(always)]
unsafe fn syscall4(nr: u32, a1: u64, a2: u64, a3: u64, a4: u64) -> isize {
    raw_syscall6(
        nr as usize,
        a1 as usize,
        a2 as usize,
        a3 as usize,
        a4 as usize,
        0,
        0,
    )
}

#[inline(always)]
unsafe fn syscall3(nr: u32, a1: u64, a2: u64, a3: u64) -> isize {
    raw_syscall6(nr as usize, a1 as usize, a2 as usize, a3 as usize, 0, 0, 0)
}

// ---------------------------------------------------------------------------
// handlers
// ---------------------------------------------------------------------------

/// arm64 fstat (80) -> x86-64 fstat (5), converting `struct stat`.
unsafe fn h_fstat(a: &[u64; 6]) -> isize {
    let out = a[1] as *mut StatArm64;
    if out.is_null() {
        return syscall3(5, a[0], 0, 0);
    }
    let mut tmp = [0u8; size_of::<StatX86>()];
    let r = syscall3(5, a[0], tmp.as_mut_ptr() as u64, 0);
    if r == 0 {
        stat_x86_to_arm64(tmp.as_ptr() as *const StatX86, out);
    }
    r
}

/// arm64 newfstatat (79) -> x86-64 newfstatat (262), converting `struct stat`.
unsafe fn h_fstatat(a: &[u64; 6]) -> isize {
    let out = a[2] as *mut StatArm64;
    if out.is_null() {
        return syscall4(262, a[0], a[1], 0, a[3]);
    }
    let mut tmp = [0u8; size_of::<StatX86>()];
    let r = syscall4(262, a[0], a[1], tmp.as_mut_ptr() as u64, a[3]);
    if r == 0 {
        stat_x86_to_arm64(tmp.as_ptr() as *const StatX86, out);
    }
    r
}

/// arm64 openat (56) -> x86-64 openat (257), translating open flags.
unsafe fn h_openat(a: &[u64; 6]) -> isize {
    let x86_flags = arm64_open_flags_to_x86(a[2] as u32) as u64;
    let fd = syscall4(257, a[0], a[1], x86_flags, a[3]);
    // The kernel has read the path, so it can be read here.
    if fd >= 0 && core::ffi::CStr::from_ptr(a[1] as *const core::ffi::c_char) == c"/proc/self/auxv" {
        return arm64_auxv(fd, x86_flags);
    }
    fd
}

/// What the translated CPU can do, as AT_HWCAP: FP, ASIMD, AES,
/// PMULL, SHA1, SHA2, CRC32, ATOMICS (LSE), ASIMDRDM, ASIMDDP: what Tachyon implements and verifies against qemu.
/// Deliberately absent: FPHP/ASIMDHP, SHA3/SHA512/SM3/SM4, SVE*, BF16, I8MM, CPUID (mrs ID-register emulation), EVTSTRM.
pub const AARCH64_HWCAP: u64 =
    (1 << 0) | (1 << 1) | (1 << 3) | (1 << 4) | (1 << 5) | (1 << 6) | (1 << 7) | (1 << 8) | (1 << 12) | (1 << 20);

/// A copy of the opened /proc/self/auxv with the CPU features of the guest. Go's runtime reads the file itself,
/// and would take the x86 bits for ARM ones.
unsafe fn arm64_auxv(fd: isize, flags: u64) -> isize {
    let mut pairs = [[0u64; 2]; 64];
    let n = syscall4(0, fd as u64, pairs.as_mut_ptr() as u64, size_of_val(&pairs) as u64, 0); // read
    if n < 0 {
        return fd;
    }
    for pair in &mut pairs {
        match pair[0] {
            16 => pair[1] = AARCH64_HWCAP,
            26 | 29 | 30 => pair[1] = 0, // AT_HWCAP2 to 4
            _ => {}
        }
    }
    let cloexec = (flags >> 19) & 1; // O_CLOEXEC to MFD_CLOEXEC
    let copy = syscall4(319, c"auxv".as_ptr() as u64, cloexec, 0, 0); // memfd_create
    syscall4(3, fd as u64, 0, 0, 0); // close
    if copy >= 0 {
        syscall4(1, copy as u64, pairs.as_ptr() as u64, n as u64, 0); // write
        syscall4(8, copy as u64, 0, 0, 0); // lseek
    }
    copy
}

/// arm64 openat2 (437) -> x86-64 openat2 (437), translating `open_how.flags`.
unsafe fn h_openat2(a: &[u64; 6]) -> isize {
    let how_ptr = a[2] as *const u8;
    let size = a[3] as usize;
    if how_ptr.is_null() || size < size_of::<OpenHow>() {
        return syscall4(437, a[0], a[1], a[2], a[3]);
    }
    if size > (1 << 20) {
        return -(E2BIG as isize);
    }
    let src = ptr::read_unaligned(how_ptr as *const OpenHow);
    let x86_how = OpenHow {
        flags: arm64_open_flags_to_x86(src.flags as u32) as u64 | (src.flags & !0xffff_ffff),
        mode: src.mode,
        resolve: src.resolve,
    };
    if size <= 64 {
        let mut buf = [0u8; 64];
        ptr::write_unaligned(buf.as_mut_ptr() as *mut OpenHow, x86_how);
        if size > size_of::<OpenHow>() {
            ptr::copy_nonoverlapping(
                how_ptr.add(size_of::<OpenHow>()),
                buf.as_mut_ptr().add(size_of::<OpenHow>()),
                size - size_of::<OpenHow>(),
            );
        }
        syscall4(437, a[0], a[1], buf.as_ptr() as u64, size as u64)
    } else {
        // open_how is 24 bytes today; structs beyond 64 bytes are unknown extensions.
        // Reject like the kernel does for unsupported sizes (no heap in no_std builds).
        -7 // -E2BIG
    }
}

/// arm64 fcntl (25) -> x86-64 fcntl (72), translating O_* flags on
/// F_GETFL/F_SETFL.
unsafe fn h_fcntl(a: &[u64; 6]) -> isize {
    let cmd = a[1] as i32;
    match cmd {
        crate::flags::F_GETFL => {
            let r = syscall3(72, a[0], a[1], a[2]);
            if r >= 0 {
                x86_open_flags_to_arm64(r as u32) as isize
            } else {
                r
            }
        }
        crate::flags::F_SETFL => {
            let f = arm64_open_flags_to_x86(a[2] as u32) as u64;
            syscall3(72, a[0], a[1], f)
        }
        _ => syscall3(72, a[0], a[1], a[2]),
    }
}

/// arm64 pipe2 (59) -> x86-64 pipe2 (293), translating O_DIRECT/O_LARGEFILE
/// positions in the flags argument.
unsafe fn h_pipe2(a: &[u64; 6]) -> isize {
    let flags = arm64_open_flags_to_x86(a[1] as u32) as u64;
    syscall3(293, a[0], flags, 0)
}

/// arm64 epoll_ctl (21) -> x86-64 epoll_ctl (233), converting epoll_event.
unsafe fn h_epoll_ctl(a: &[u64; 6]) -> isize {
    let ev = a[3] as *const EpollEventArm64;
    if ev.is_null() {
        return syscall4(233, a[0], a[1], a[2], 0);
    }
    let mut tmp = [0u8; size_of::<EpollEventX86>()];
    epoll_event_arm64_to_x86(ev, tmp.as_mut_ptr() as *mut EpollEventX86);
    syscall4(233, a[0], a[1], a[2], tmp.as_ptr() as u64)
}

unsafe fn epoll_pwait_common(x86_nr: u32, a: &[u64; 6]) -> isize {
    let events = a[1] as *mut u8;
    if events.is_null() {
        return syscall6(x86_nr, a);
    }
    let r = syscall6(x86_nr, a);
    if r > 0 {
        epoll_events_x86_inplace_expand(events, r as usize);
    }
    r
}

/// arm64 epoll_pwait (22) -> x86-64 epoll_pwait (281).
unsafe fn h_epoll_pwait(a: &[u64; 6]) -> isize {
    epoll_pwait_common(281, a)
}

/// arm64 epoll_pwait2 (441) -> x86-64 epoll_pwait2 (441).
unsafe fn h_epoll_pwait2(a: &[u64; 6]) -> isize {
    epoll_pwait_common(441, a)
}

/// arm64 mmap (222) -> x86-64 mmap (9), stripping PROT_BTI/PROT_MTE.
unsafe fn h_mmap(a: &[u64; 6]) -> isize {
    let prot = arm64_prot_to_x86(a[2] as u32) as u64;
    let flags = crate::flags::arm64_mmap_flags_to_x86(a[3] as u32) as u64;
    raw_syscall6(
        9,
        a[0] as usize,
        a[1] as usize,
        prot as usize,
        flags as usize,
        a[4] as usize,
        a[5] as usize,
    )
}

/// arm64 mprotect (226) -> x86-64 mprotect (10), stripping BTI/MTE bits.
unsafe fn h_mprotect(a: &[u64; 6]) -> isize {
    let prot = arm64_prot_to_x86(a[2] as u32) as u64;
    syscall3(10, a[0], a[1], prot)
}

/// arm64 pkey_mprotect (288) -> x86-64 pkey_mprotect (329).
unsafe fn h_pkey_mprotect(a: &[u64; 6]) -> isize {
    let prot = arm64_prot_to_x86(a[2] as u32) as u64;
    syscall4(329, a[0], a[1], prot, a[3])
}

/// arm64 prctl (167) -> x86-64 prctl (157). arm64-only options (SVE/SME/PAC/
/// MTE/TBI/FP-mode) return -EINVAL, matching an x86-64 kernel's response to an
/// unknown option.
unsafe fn h_prctl(a: &[u64; 6]) -> isize {
    if prctl_is_arm64_only(a[0] as i32) {
        return -(EINVAL as isize);
    }
    syscall6(157, a)
}

/// arm64 rt_sigaction (134) -> x86-64 rt_sigaction (13).
///
/// Kernel sigaction layouts match; SA_* flags go through the flag table. The
/// x86-64 kernel needs SA_RESTORER for a handler, so if the arm64 caller did
/// not set it we install our own tiny rt_sigreturn restorer and clear the
/// synthetic SA_RESTORER flag again when that old action is reported back.
unsafe fn h_rt_sigaction(a: &[u64; 6]) -> isize {
    let act_ptr = a[1] as *const SigactionArm64;
    let old_ptr = a[2] as *mut SigactionArm64;
    let mut new_x86 = SigactionX86::default();
    let mut old_x86 = SigactionX86::default();
    let new_ptr = if act_ptr.is_null() {
        0u64
    } else {
        sigaction_arm64_to_x86(act_ptr, &mut new_x86);
        if new_x86.sa_handler > 1 && (new_x86.sa_flags as u32 & SA_RESTORER) == 0 {
            new_x86.sa_flags |= SA_RESTORER as u64;
            new_x86.sa_restorer = host_restore_rt_addr();
        }
        &new_x86 as *const SigactionX86 as u64
    };
    let old_ptr_x86 = if old_ptr.is_null() {
        0u64
    } else {
        &mut old_x86 as *mut SigactionX86 as u64
    };
    let r = syscall4(13, a[0], new_ptr, old_ptr_x86, a[3]);
    if r == 0 && !old_ptr.is_null() {
        let mut arm_old = SigactionArm64::default();
        sigaction_x86_to_arm64(&old_x86, &mut arm_old);
        if (arm_old.sa_flags as u32 & SA_RESTORER) != 0
            && arm_old.sa_restorer == host_restore_rt_addr()
        {
            arm_old.sa_flags &= !(SA_RESTORER as u64);
            arm_old.sa_restorer = 0;
        }
        ptr::write_unaligned(old_ptr, arm_old);
    }
    r
}

#[inline(always)]
unsafe fn run_handler(h: Handler, a: &[u64; 6]) -> isize {
    match h {
        Handler::Fstat => h_fstat(a),
        Handler::Fstatat => h_fstatat(a),
        Handler::Openat => h_openat(a),
        Handler::Openat2 => h_openat2(a),
        Handler::Fcntl => h_fcntl(a),
        Handler::Pipe2 => h_pipe2(a),
        Handler::EpollCtl => h_epoll_ctl(a),
        Handler::EpollPwait => h_epoll_pwait(a),
        Handler::EpollPwait2 => h_epoll_pwait2(a),
        Handler::Mmap => h_mmap(a),
        Handler::Mprotect => h_mprotect(a),
        Handler::PkeyMprotect => h_pkey_mprotect(a),
        Handler::Prctl => h_prctl(a),
        Handler::RtSigaction => h_rt_sigaction(a),
    }
}

// ---------------------------------------------------------------------------
// public dispatch entry point
// ---------------------------------------------------------------------------

/// Perform the x86-64 equivalent of an arm64 syscall.
///
/// `nr` is the arm64 asm-generic syscall number, `args` are the six register
/// arguments (x0..x5). Pointers are host pointers (identity mapping: guest
/// virtual addresses == host virtual addresses).
///
/// Returns the raw Linux syscall result (non-negative on success, negative
/// `-errno` on failure), exactly as the kernel would return to arm64 code.
/// Unknown/unassigned arm64 syscalls return `-ENOSYS`.
#[inline]
pub fn translate_and_call(nr: u64, args: [u64; 6]) -> isize {
    match lookup(nr) {
        Action::Direct(x86_nr) => unsafe { syscall6(x86_nr, &args) },
        Action::Handler(h) => unsafe { run_handler(h, &args) },
        Action::Unassigned => -(ENOSYS as isize),
    }
}

/// Alias with a more explicit name for callers that also use the pure
/// translation API.
#[inline]
pub fn translate_and_call_raw(nr: u64, args: [u64; 6]) -> isize {
    translate_and_call(nr, args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errno::*;
    use crate::flags::*;
    use crate::signal::*;
    use crate::structs::*;

    // Minimal direct-libc and direct-x86-syscall declarations for comparison.
    extern "C" {
        fn __errno_location() -> *mut i32;
        fn open(path: *const i8, flags: i32, ...) -> i32;
        fn close(fd: i32) -> i32;
        fn read(fd: i32, buf: *mut core::ffi::c_void, count: usize) -> isize;
        fn write(fd: i32, buf: *const core::ffi::c_void, count: usize) -> isize;
        fn pipe2(fds: *mut i32, flags: i32) -> i32;
        fn fstat(fd: i32, st: *mut StatX86) -> i32;
        fn clock_gettime(clk: i32, ts: *mut Timespec) -> i32;
        fn epoll_create1(flags: i32) -> i32;
        fn epoll_ctl(epfd: i32, op: i32, fd: i32, ev: *mut EpollEventX86) -> i32;
        fn epoll_wait(epfd: i32, ev: *mut EpollEventX86, max: i32, timeout: i32) -> i32;
        fn sigaction(sig: i32, act: *const GlibcSigaction, old: *mut GlibcSigaction) -> i32;
        fn raise(sig: i32) -> i32;
        fn ioctl(fd: i32, req: u64, ...) -> i32;
        fn socketpair(domain: i32, ty: i32, proto: i32, sv: *mut i32) -> i32;
        fn getrlimit(resource: i32, rlim: *mut Rlimit) -> i32;
        fn syscall(num: i64, ...) -> i64;
    }

    // glibc x86-64 struct sigaction: handler, 128-byte sigset, int flags, restorer
    #[repr(C)]
    struct GlibcSigaction {
        handler: u64,
        mask: [u64; 16],
        flags: i32,
        _pad: i32,
        restorer: u64,
    }
    impl Default for GlibcSigaction {
        fn default() -> Self {
            Self {
                handler: 0,
                mask: [0; 16],
                flags: 0,
                _pad: 0,
                restorer: 0,
            }
        }
    }

    fn tmp_path(tag: &str) -> String {
        let mut p = std::env::temp_dir();
        let pid = std::process::id();
        p.push(format!("tachyon-sys-test-{}-{}-{}", pid, tag, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos()));
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn unknown_syscall_is_enosys() {
        assert_eq!(translate_and_call(9999, [0; 6]), -(ENOSYS as isize));
        // 473..=999 out of range
        assert_eq!(translate_and_call(473, [0; 6]), -(ENOSYS as isize));
        // 244 (arch_specific_syscall) is unassigned on arm64
        assert_eq!(translate_and_call(244, [0; 6]), -(ENOSYS as isize));
    }

    #[test]
    fn real_getpid_and_ids() {
        let arm64_getpid = translate_and_call(172, [0; 6]);
        let x86_getpid = unsafe { raw_syscall6(39, 0, 0, 0, 0, 0, 0) };
        assert_eq!(arm64_getpid, x86_getpid);
        assert!(arm64_getpid > 0);
        assert_eq!(translate_and_call(178, [0; 6]), unsafe {
            raw_syscall6(186, 0, 0, 0, 0, 0, 0)
        }); // gettid 178 -> 186
        assert_eq!(translate_and_call(174, [0; 6]), unsafe {
            raw_syscall6(102, 0, 0, 0, 0, 0, 0)
        }); // getuid 174 -> 102
    }

    #[test]
    fn getrlimit_compare_libc() {
        let mut arm = Rlimit::default();
        let r = translate_and_call(163, [RLIMIT_NOFILE as u64, &mut arm as *mut _ as u64, 0, 0, 0, 0]);
        assert_eq!(r, 0);
        let mut libc = Rlimit::default();
        let lr = unsafe { getrlimit(RLIMIT_NOFILE, &mut libc) };
        assert_eq!(lr, 0);
        assert_eq!(arm, libc);
        assert!(arm.rlim_cur > 0);
    }

    #[test]
    fn uname_sysinfo_and_times() {
        let mut u = Utsname::default();
        let r = translate_and_call(160, [&mut u as *mut _ as u64, 0, 0, 0, 0, 0]); // uname
        assert_eq!(r, 0);
        assert!(u.release.iter().any(|&b| b != 0));
        assert!(u.machine.iter().any(|&b| b != 0));

        let mut si = Sysinfo::default();
        let r = translate_and_call(179, [&mut si as *mut _ as u64, 0, 0, 0, 0, 0]); // sysinfo
        assert_eq!(r, 0);
        assert!(si.totalram > 0);
        assert!(si.mem_unit > 0);
    }

    #[test]
    fn open_write_read_fstat_compare_libc() {
        let path = tmp_path("file");
        let cpath = std::ffi::CString::new(path.clone()).unwrap();
        let flags = O_CREAT | O_RDWR | O_TRUNC;
        let fd = translate_and_call(
            56, // openat
            [(-100i64) as u64, cpath.as_ptr() as u64, flags as u64, 0o600, 0, 0],
        ) as i32;
        assert!(fd >= 0, "openat failed: {}", fd);

        let msg = b"hello tachyon syscall layer";
        let n = translate_and_call(
            64, // write
            [fd as u64, msg.as_ptr() as u64, msg.len() as u64, 0, 0, 0],
        );
        assert_eq!(n as usize, msg.len());

        // compare with libc read via pread? use direct read after lseek
        let mut buf = [0u8; 64];
        let n = translate_and_call(
            62, // lseek(fd,0,SEEK_SET)
            [fd as u64, 0, 0, 0, 0, 0],
        );
        assert_eq!(n, 0);
        let n = translate_and_call(
            63, // read
            [fd as u64, buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0, 0],
        );
        assert_eq!(n as usize, msg.len());
        assert_eq!(&buf[..msg.len()], msg);

        // fstat through dispatcher vs direct libc fstat
        let mut arm_st = StatArm64::default();
        let r = translate_and_call(
            80, // fstat
            [fd as u64, &mut arm_st as *mut _ as u64, 0, 0, 0, 0],
        );
        assert_eq!(r, 0);
        let mut libc_st = [0u8; size_of::<StatX86>()];
        let lr = unsafe { fstat(fd, libc_st.as_mut_ptr() as *mut StatX86) };
        assert_eq!(lr, 0);
        let libc_st = unsafe { ptr::read_unaligned(libc_st.as_ptr() as *const StatX86) };
        assert_eq!(arm_st.st_size, libc_st.st_size);
        assert_eq!(arm_st.st_ino, libc_st.st_ino);
        assert_eq!(arm_st.st_mode, libc_st.st_mode);
        assert_eq!(arm_st.st_nlink as u64, libc_st.st_nlink);
        assert_eq!(arm_st.st_uid, libc_st.st_uid);
        assert_eq!(arm_st.st_gid, libc_st.st_gid);
        assert_eq!(arm_st.st_atime, libc_st.st_atime as i64);
        assert_eq!(arm_st.st_mtime_nsec, libc_st.st_mtime_nsec);
        assert_eq!(arm_st.st_blksize, libc_st.st_blksize as i32);
        assert_eq!(arm_st.st_blocks, libc_st.st_blocks);
        assert_eq!(arm_st.st_size as usize, msg.len());

        // newfstatat (79) on the same path, AT_EMPTY_PATH with empty string via fd
        let empty = std::ffi::CString::new("").unwrap();
        let mut arm_st2 = StatArm64::default();
        let r = translate_and_call(
            79,
            [
                fd as u64,
                empty.as_ptr() as u64,
                &mut arm_st2 as *mut _ as u64,
                AT_EMPTY_PATH as u64,
                0,
                0,
            ],
        );
        assert_eq!(r, 0);
        assert_eq!(arm_st2.st_ino, arm_st.st_ino);
        assert_eq!(arm_st2.st_size, arm_st.st_size);

        // newfstatat with path
        let mut arm_st3 = StatArm64::default();
        let r = translate_and_call(
            79,
            [
                AT_FDCWD as i64 as u64,
                cpath.as_ptr() as u64,
                &mut arm_st3 as *mut _ as u64,
                0,
                0,
                0,
            ],
        );
        assert_eq!(r, 0);
        assert_eq!(arm_st3.st_ino, arm_st.st_ino);

        // compare with libc open/read/write path too
        let fd2 = unsafe { open(cpath.as_ptr(), 0) };
        assert!(fd2 >= 0);
        let mut libc_buf = [0u8; 64];
        let got = unsafe { read(fd2, libc_buf.as_mut_ptr() as *mut core::ffi::c_void, libc_buf.len()) };
        assert_eq!(got as usize, msg.len());
        assert_eq!(&libc_buf[..msg.len()], msg);
        unsafe { close(fd2) };

        assert_eq!(translate_and_call(57, [fd as u64, 0, 0, 0, 0, 0]), 0); // close
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn openat_flag_translation_directory_nofollow_direct() {
        // arm64 O_DIRECTORY (0x4000) must become x86 O_DIRECTORY (0x10000).
        let root = b"/\0";
        let fd = translate_and_call(
            56,
            [
                AT_FDCWD as i64 as u64,
                root.as_ptr() as u64,
                (O_RDONLY | ARM64_O_DIRECTORY | O_CLOEXEC) as u64,
                0,
                0,
                0,
            ],
        );
        assert!(fd >= 0, "openat / O_DIRECTORY failed: {}", fd);
        assert_eq!(translate_and_call(57, [fd as u64, 0, 0, 0, 0, 0]), 0);

        // A regular file with arm64 O_DIRECTORY must fail ENOTDIR; if flags
        // were not translated x86 would see O_DIRECT instead.
        let path = tmp_path("dirflag");
        let cpath = std::ffi::CString::new(path.clone()).unwrap();
        let fd = translate_and_call(
            56,
            [
                AT_FDCWD as i64 as u64,
                cpath.as_ptr() as u64,
                (O_CREAT | O_RDWR | O_TRUNC) as u64,
                0o600,
                0,
                0,
            ],
        ) as i32;
        assert!(fd >= 0);
        let r = translate_and_call(
            56,
            [
                AT_FDCWD as i64 as u64,
                cpath.as_ptr() as u64,
                (O_RDONLY | ARM64_O_DIRECTORY) as u64,
                0,
                0,
                0,
            ],
        );
        assert_eq!(errno_of(r), ENOTDIR);
        assert_eq!(translate_and_call(57, [fd as u64, 0, 0, 0, 0, 0]), 0);

        // arm64 O_NOFOLLOW (0x8000) on a symlink must give ELOOP.
        let link = tmp_path("linkflag");
        let clink = std::ffi::CString::new(link.clone()).unwrap();
        std::os::unix::fs::symlink(&path, &link).unwrap();
        let r = translate_and_call(
            56,
            [
                AT_FDCWD as i64 as u64,
                clink.as_ptr() as u64,
                (O_RDONLY | ARM64_O_NOFOLLOW) as u64,
                0,
                0,
                0,
            ],
        );
        assert_eq!(errno_of(r), ELOOP, "O_NOFOLLOW not translated (got {})", r);

        // O_DIRECT (arm64 0x10000 -> x86 0x4000): opening a directory with
        // O_RDONLY|O_DIRECT on Linux usually succeeds or fails with EINVAL,
        // but must not be interpreted as x86 O_DIRECTORY. Use a regular file
        // and accept success or EINVAL, not ENOTDIR.
        let r_direct = translate_and_call(
            56,
            [
                AT_FDCWD as i64 as u64,
                cpath.as_ptr() as u64,
                (O_RDONLY | ARM64_O_DIRECT) as u64,
                0,
                0,
                0,
            ],
        );
        if r_direct >= 0 {
            assert_eq!(translate_and_call(57, [r_direct as u64, 0, 0, 0, 0, 0]), 0);
        } else {
            let e = errno_of(r_direct);
            assert!(e == EINVAL || e == EOPNOTSUPP, "unexpected errno {}", e);
        }

        let _ = std::fs::remove_file(&link);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn fcntl_getfl_setfl_translation() {
        let path = tmp_path("fcntl");
        let cpath = std::ffi::CString::new(path.clone()).unwrap();
        let fd = translate_and_call(
            56,
            [AT_FDCWD as i64 as u64, cpath.as_ptr() as u64, (O_CREAT | O_RDWR | O_TRUNC) as u64, 0o600, 0, 0],
        ) as i32;
        assert!(fd >= 0);

        // F_GETFL: x86 kernel reports O_LARGEFILE (0x8000); guest must see arm64 0x20000.
        let fl = translate_and_call(25, [fd as u64, F_GETFL as u64, 0, 0, 0, 0]) as u32;
        assert_eq!(fl & ARM64_O_LARGEFILE, ARM64_O_LARGEFILE);
        assert_eq!(fl & ARM64_O_LARGEFILE, 0x20000);

        // F_SETFL with arm64 O_NONBLOCK (same position) and back
        let r = translate_and_call(
            25,
            [fd as u64, F_SETFL as u64, (O_NONBLOCK | ARM64_O_DIRECT) as u64, 0, 0, 0],
        );
        // O_DIRECT on tmpfs may be accepted silently; if rejected, at least
        // check O_NONBLOCK works alone.
        if r != 0 {
            let r2 = translate_and_call(25, [fd as u64, F_SETFL as u64, O_NONBLOCK as u64, 0, 0, 0]);
            assert_eq!(r2, 0);
        }
        let fl = translate_and_call(25, [fd as u64, F_GETFL as u64, 0, 0, 0, 0]) as u32;
        assert_eq!(fl & O_NONBLOCK, O_NONBLOCK);
        assert_eq!(fl & ARM64_O_LARGEFILE, ARM64_O_LARGEFILE);

        assert_eq!(translate_and_call(57, [fd as u64, 0, 0, 0, 0, 0]), 0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mmap_prot_strip_and_rw() {
        let len = 4096u64;
        let addr = translate_and_call(
            222, // mmap(addr,len,prot,flags,fd,offset)
            [
                0,
                len,
                (PROT_READ | PROT_WRITE | ARM64_PROT_BTI | ARM64_PROT_MTE) as u64,
                (MAP_PRIVATE | MAP_ANONYMOUS) as u64,
                (-1i64) as u64,
                0,
            ],
        );
        assert!(addr > 0, "mmap failed: {}", addr);
        unsafe {
            let p = addr as *mut u8;
            for i in 0..4096usize {
                *p.add(i) = (i & 0xff) as u8;
            }
            for i in 0..4096usize {
                assert_eq!(*p.add(i), (i & 0xff) as u8);
            }
        }
        // mprotect through dispatcher (strip arm64-only bits)
        let r = translate_and_call(
            226,
            [addr as u64, len, (PROT_READ | ARM64_PROT_MTE) as u64, 0, 0, 0],
        );
        assert_eq!(r, 0);
        let r = translate_and_call(
            226,
            [addr as u64, len, (PROT_READ | PROT_WRITE) as u64, 0, 0, 0],
        );
        assert_eq!(r, 0);
        let r = translate_and_call(215, [addr as u64, len, 0, 0, 0, 0]); // munmap 215 -> 11
        assert_eq!(r, 0);

        // invalid munmap length gives EINVAL
        let r = translate_and_call(215, [0, 0, 0, 0, 0, 0]);
        assert_eq!(errno_of(r), EINVAL);
    }

    #[test]
    fn clock_gettime_compare_libc() {
        let mut arm_ts = Timespec::default();
        let r = translate_and_call(
            113, // clock_gettime(CLOCK_MONOTONIC=1)
            [1, &mut arm_ts as *mut _ as u64, 0, 0, 0, 0],
        );
        assert_eq!(r, 0);
        let mut libc_ts = Timespec::default();
        let lr = unsafe { clock_gettime(1, &mut libc_ts) };
        assert_eq!(lr, 0);
        assert!(arm_ts.tv_sec > 0);
        assert!(arm_ts.tv_nsec >= 0 && arm_ts.tv_nsec < 1_000_000_000);
        let diff = (arm_ts.tv_sec - libc_ts.tv_sec).abs();
        assert!(diff <= 2, "clock_gettime diverged by {} s", diff);
        // compare clock_getres too
        let mut res = Timespec::default();
        let r = translate_and_call(114, [1, &mut res as *mut _ as u64, 0, 0, 0, 0]);
        assert_eq!(r, 0);
        assert!(res.tv_sec == 0 && res.tv_nsec > 0);
    }

    #[test]
    fn pipe2_and_io() {
        let mut fds = [0i32; 2];
        let r = translate_and_call(
            59,
            [
                fds.as_mut_ptr() as u64,
                (O_CLOEXEC | O_NONBLOCK) as u64,
                0,
                0,
                0,
                0,
            ],
        );
        assert_eq!(r, 0);
        let (rfd, wfd) = (fds[0], fds[1]);
        assert!(rfd >= 0 && wfd >= 0);
        // O_NONBLOCK set -> read empty gives EAGAIN
        let mut b = [0u8; 16];
        let rr = translate_and_call(63, [rfd as u64, b.as_mut_ptr() as u64, 16, 0, 0, 0]);
        assert_eq!(errno_of(rr), EAGAIN);
        // write/read
        let msg = b"pipe-data";
        let w = translate_and_call(64, [wfd as u64, msg.as_ptr() as u64, msg.len() as u64, 0, 0, 0]);
        assert_eq!(w as usize, msg.len());
        let rd = translate_and_call(63, [rfd as u64, b.as_mut_ptr() as u64, 16, 0, 0, 0]);
        assert_eq!(rd as usize, msg.len());
        assert_eq!(&b[..msg.len()], msg);

        // Compare with direct libc pipe2 (blocking pipe)
        let mut lfds = [0i32; 2];
        let lr = unsafe { pipe2(lfds.as_mut_ptr(), 0) };
        assert_eq!(lr, 0);
        let lw = unsafe { write(lfds[1], b"x".as_ptr() as *const core::ffi::c_void, 1) };
        assert_eq!(lw, 1);
        let mut c = [0u8; 1];
        let lrd = unsafe { read(lfds[0], c.as_mut_ptr() as *mut core::ffi::c_void, 1) };
        assert_eq!(lrd, 1);
        assert_eq!(c[0], b'x');
        unsafe { close(lfds[0]); close(lfds[1]); }

        // arm64 O_DIRECT in pipe2 must be accepted (0x10000 -> x86 0x4000)
        let mut dfds = [0i32; 2];
        let r = translate_and_call(
            59,
            [dfds.as_mut_ptr() as u64, (O_CLOEXEC | ARM64_O_DIRECT) as u64, 0, 0, 0, 0],
        );
        assert_eq!(r, 0, "pipe2 O_DIRECT translation failed: {}", r);
        assert_eq!(translate_and_call(57, [dfds[0] as u64, 0, 0, 0, 0, 0]), 0);
        assert_eq!(translate_and_call(57, [dfds[1] as u64, 0, 0, 0, 0, 0]), 0);

        assert_eq!(translate_and_call(57, [rfd as u64, 0, 0, 0, 0, 0]), 0);
        assert_eq!(translate_and_call(57, [wfd as u64, 0, 0, 0, 0, 0]), 0);
    }

    #[test]
    fn epoll_event_translation_and_wait() {
        let ep = translate_and_call(20, [O_CLOEXEC as u64, 0, 0, 0, 0, 0]) as i32; // epoll_create1 -> 291
        assert!(ep >= 0, "epoll_create1 failed {}", ep);
        let mut p = [0i32; 2];
        assert_eq!(
            translate_and_call(59, [p.as_mut_ptr() as u64, O_NONBLOCK as u64, 0, 0, 0, 0]),
            0
        );
        let (rfd, wfd) = (p[0], p[1]);
        let mut ev = EpollEventArm64 {
            events: EPOLLIN as u32,
            _pad: 0,
            data: 0x1122_3344_5566_7788,
        };
        let r = translate_and_call(
            21, // epoll_ctl
            [ep as u64, EPOLL_CTL_ADD as u64, rfd as u64, &mut ev as *mut _ as u64, 0, 0],
        );
        assert_eq!(r, 0, "epoll_ctl failed {}", r);
        // make readable
        let w = translate_and_call(64, [wfd as u64, b"z".as_ptr() as u64, 1, 0, 0, 0]);
        assert_eq!(w, 1);
        let mut out = [EpollEventArm64::default(); 4];
        let n = translate_and_call(
            22, // epoll_pwait (no mask)
            [ep as u64, out.as_mut_ptr() as u64, 4, 1000, 0, 0],
        );
        assert_eq!(n, 1, "epoll_pwait returned {}", n);
        assert_eq!(out[0].data, 0x1122_3344_5566_7788);
        assert!(out[0].events & EPOLLIN != 0);
        assert_eq!(out[0]._pad, 0);

        // Compare with direct libc epoll_ctl/epoll_wait using packed events.
        let ep2 = unsafe { epoll_create1(O_CLOEXEC as i32) };
        assert!(ep2 >= 0);
        let xev = EpollEventX86 {
            events: EPOLLIN as u32,
            data: 0xaabb_ccdd_eeff_0011,
        };
        let lr = unsafe { epoll_ctl(ep2, EPOLL_CTL_ADD as i32, rfd, &xev as *const _ as *mut _) };
        // fd already registered in ep2? no, separate epoll instance, so ADD works
        assert_eq!(lr, 0);
        let mut xout = [EpollEventX86::default(); 4];
        let ln = unsafe { epoll_wait(ep2, xout.as_mut_ptr(), 4, 1000) };
        assert_eq!(ln, 1);
        let d0 = xout[0].data;
        let e0 = xout[0].events;
        assert_eq!(d0, 0xaabb_ccdd_eeff_0011);
        assert!(e0 & EPOLLIN != 0);

        // epoll_pwait2 with timeout pointer
        let ts = Timespec { tv_sec: 1, tv_nsec: 0 };
        let mut out2 = [EpollEventArm64::default(); 2];
        let n = translate_and_call(
            441,
            [
                ep as u64,
                out2.as_mut_ptr() as u64,
                2,
                &ts as *const _ as u64,
                0,
                0,
            ],
        );
        assert_eq!(n, 1);
        assert_eq!(out2[0].data, 0x1122_3344_5566_7788);

        unsafe { close(ep2) };
        assert_eq!(translate_and_call(57, [ep as u64, 0, 0, 0, 0, 0]), 0);
        assert_eq!(translate_and_call(57, [rfd as u64, 0, 0, 0, 0, 0]), 0);
        assert_eq!(translate_and_call(57, [wfd as u64, 0, 0, 0, 0, 0]), 0);
    }

    static SIG_FLAG: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

    extern "C" fn test_sig_handler(sig: i32) {
        SIG_FLAG.store(sig as usize, core::sync::atomic::Ordering::SeqCst);
    }

    #[test]
    fn rt_sigaction_install_raise_and_query() {
        use core::sync::atomic::Ordering;
        SIG_FLAG.store(0, Ordering::SeqCst);
        let mut act = SigactionArm64::default();
        act.sa_handler = test_sig_handler as *const () as usize as u64;
        act.sa_flags = 0; // arm64 Bionic-style: no SA_RESTORER
        act.sa_mask = 0;
        act.sa_restorer = 0;
        let mut old = SigactionArm64::default();
        let r = translate_and_call(
            134, // rt_sigaction
            [
                SIGUSR1 as u64,
                &mut act as *mut _ as u64,
                &mut old as *mut _ as u64,
                8, // sizeof(kernel sigset_t)
                0,
                0,
            ],
        );
        assert_eq!(r, 0, "rt_sigaction install failed: {}", r);

        // Query with direct libc sigaction (glibc) to compare.
        let mut g = GlibcSigaction::default();
        let lr = unsafe { sigaction(SIGUSR1, core::ptr::null(), &mut g) };
        assert_eq!(lr, 0);
        assert_eq!(g.handler, test_sig_handler as *const () as usize as u64);

        // Install via translated syscall, then raise: handler must run and
        // return cleanly through the injected x86 restorer.
        let rr = unsafe { raise(SIGUSR1) };
        assert_eq!(rr, 0);
        assert_eq!(SIG_FLAG.load(Ordering::SeqCst), SIGUSR1 as usize);

        // Restore previous action through translated syscall.
        let mut cur = SigactionArm64::default();
        let r = translate_and_call(
            134,
            [
                SIGUSR1 as u64,
                0,
                &mut cur as *mut _ as u64,
                8,
                0,
                0,
            ],
        );
        assert_eq!(r, 0);
        assert_eq!(cur.sa_handler, test_sig_handler as *const () as usize as u64);
        let r = translate_and_call(
            134,
            [SIGUSR1 as u64, &old as *const _ as u64, 0, 8, 0, 0],
        );
        assert_eq!(r, 0);
    }

    #[test]
    fn futex_wait_wake_and_eagain() {
        use core::sync::atomic::{AtomicU32, Ordering};
        static WORD: AtomicU32 = AtomicU32::new(0);
        WORD.store(0, Ordering::SeqCst);

        // FUTEX_WAIT_PRIVATE with wrong expected value -> EAGAIN
        let r = translate_and_call(
            98,
            [
                &WORD as *const _ as u64,
                (FUTEX_WAIT_PRIVATE) as u64,
                12345,
                0,
                0,
                0,
            ],
        );
        assert_eq!(errno_of(r), EAGAIN);

        // FUTEX_WAKE when nobody waits -> 0
        let r = translate_and_call(
            98,
            [
                &WORD as *const _ as u64,
                FUTEX_WAKE_PRIVATE as u64,
                1,
                0,
                0,
                0,
            ],
        );
        assert_eq!(r, 0);

        // wait in a thread, wake from this thread
        WORD.store(0, Ordering::SeqCst);
        let addr = &WORD as *const _ as u64;
        let h = std::thread::spawn(move || {
            translate_and_call(
                98,
                [addr, FUTEX_WAIT_PRIVATE as u64, 0, 0, 0, 0],
            )
        });
        // give the waiter time to enter the futex wait
        for _ in 0..1000 {
            std::thread::yield_now();
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        WORD.store(1, Ordering::SeqCst);
        let r = translate_and_call(
            98,
            [addr, FUTEX_WAKE_PRIVATE as u64, 1, 0, 0, 0],
        );
        assert_eq!(r, 1);
        let wr = h.join().unwrap();
        assert_eq!(wr, 0);

        // compare with direct libc syscall() futex
        WORD.store(0, Ordering::SeqCst);
        let lr = unsafe {
            syscall(
                202,
                addr as i64,
                FUTEX_WAIT_PRIVATE as i64,
                12345i64,
                0i64,
                0i64,
                0i64,
            )
        };
        assert_eq!(lr, -1);
        assert_eq!(unsafe { *__errno_location() }, EAGAIN);

        // FUTEX_WAIT with timeout (relative timespec) must return ETIMEDOUT
        let ts = Timespec {
            tv_sec: 0,
            tv_nsec: 5_000_000,
        };
        let r = translate_and_call(
            98,
            [
                addr,
                FUTEX_WAIT_PRIVATE as u64,
                0,
                &ts as *const _ as u64,
                0,
                0,
            ],
        );
        assert_eq!(errno_of(r), ETIMEDOUT);
    }

    #[test]
    fn statx_syscall_matches_libc_stat() {
        let path = tmp_path("statx");
        let cpath = std::ffi::CString::new(path.clone()).unwrap();
        let fd = translate_and_call(
            56,
            [AT_FDCWD as i64 as u64, cpath.as_ptr() as u64, (O_CREAT | O_RDWR | O_TRUNC) as u64, 0o640, 0, 0],
        ) as i32;
        assert!(fd >= 0);
        assert_eq!(translate_and_call(64, [fd as u64, b"abc".as_ptr() as u64, 3, 0, 0, 0]), 3);
        let mut sx = Statx::default();
        let r = translate_and_call(
            291, // statx
            [
                AT_FDCWD as i64 as u64,
                cpath.as_ptr() as u64,
                0, // flags
                (STATX_BASIC_STATS | STATX_BTIME | STATX_MNT_ID) as u64,
                &mut sx as *mut _ as u64,
                0,
            ],
        );
        assert_eq!(r, 0, "statx failed: {}", r);
        assert_eq!(sx.stx_size, 3);
        assert_eq!(sx.stx_mode & 0o170000, 0o100000); // regular file
        assert_eq!(sx.stx_uid, unsafe { raw_syscall6(102, 0, 0, 0, 0, 0, 0) as u32 }); // getuid
        assert_eq!(translate_and_call(57, [fd as u64, 0, 0, 0, 0, 0]), 0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn prctl_name_roundtrip() {
        // PR_SET_NAME / PR_GET_NAME through the dispatcher
        let name = b"tachyon-test\0";
        let r = translate_and_call(167, [PR_SET_NAME as u64, name.as_ptr() as u64, 0, 0, 0, 0]);
        assert_eq!(r, 0);
        let mut buf = [0u8; 16];
        let r = translate_and_call(167, [PR_GET_NAME as u64, buf.as_mut_ptr() as u64, 0, 0, 0, 0]);
        assert_eq!(r, 0);
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        assert_eq!(&buf[..end], b"tachyon-test");

        // arm64-only prctl gets -EINVAL
        let r = translate_and_call(
            167,
            [PR_SET_TAGGED_ADDR_CTRL as u64, 1, 0, 0, 0, 0],
        );
        assert_eq!(errno_of(r), EINVAL);
    }
    #[test]
    fn openat2_translates_open_how_flags() {
        let path = tmp_path("openat2");
        let cpath = std::ffi::CString::new(path.clone()).unwrap();
        // Create regular file via openat
        let fd = translate_and_call(
            56,
            [AT_FDCWD as i64 as u64, cpath.as_ptr() as u64, (O_CREAT | O_RDWR | O_TRUNC) as u64, 0o600, 0, 0],
        ) as i32;
        assert!(fd >= 0);
        assert_eq!(translate_and_call(57, [fd as u64, 0, 0, 0, 0, 0]), 0);

        // arm64 O_DIRECTORY in open_how.flags must become x86 O_DIRECTORY
        let how = OpenHow {
            flags: (O_RDONLY | ARM64_O_DIRECTORY) as u64,
            mode: 0,
            resolve: 0,
        };
        let r = translate_and_call(
            437,
            [
                AT_FDCWD as i64 as u64,
                cpath.as_ptr() as u64,
                &how as *const _ as u64,
                size_of::<OpenHow>() as u64,
                0,
                0,
            ],
        );
        assert_eq!(errno_of(r), ENOTDIR, "openat2 flags not translated: {}", r);

        // normal open via openat2 with O_CLOEXEC
        let how = OpenHow {
            flags: (O_RDONLY | O_CLOEXEC) as u64,
            mode: 0,
            resolve: 0,
        };
        let fd = translate_and_call(
            437,
            [
                AT_FDCWD as i64 as u64,
                cpath.as_ptr() as u64,
                &how as *const _ as u64,
                size_of::<OpenHow>() as u64,
                0,
                0,
            ],
        );
        assert!(fd >= 0, "openat2 failed: {}", fd);
        assert_eq!(translate_and_call(57, [fd as u64, 0, 0, 0, 0, 0]), 0);

        // symlink with arm64 O_NOFOLLOW through openat2 -> ELOOP
        let link = tmp_path("openat2link");
        let clink = std::ffi::CString::new(link.clone()).unwrap();
        std::os::unix::fs::symlink(&path, &link).unwrap();
        let how = OpenHow {
            flags: (O_RDONLY | ARM64_O_NOFOLLOW) as u64,
            mode: 0,
            resolve: 0,
        };
        let r = translate_and_call(
            437,
            [
                AT_FDCWD as i64 as u64,
                clink.as_ptr() as u64,
                &how as *const _ as u64,
                size_of::<OpenHow>() as u64,
                0,
                0,
            ],
        );
        assert_eq!(errno_of(r), ELOOP);
        let _ = std::fs::remove_file(&link);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ioctl_fionread_matches_libc() {
        let mut fds = [0i32; 2];
        assert_eq!(
            translate_and_call(59, [fds.as_mut_ptr() as u64, O_NONBLOCK as u64, 0, 0, 0, 0]),
            0
        );
        let msg = b"12345";
        assert_eq!(
            translate_and_call(64, [fds[1] as u64, msg.as_ptr() as u64, msg.len() as u64, 0, 0, 0]),
            5
        );
        let mut n = 0i32;
        let r = translate_and_call(
            29, // ioctl 29 -> 16
            [fds[0] as u64, FIONREAD as u64, &mut n as *mut _ as u64, 0, 0, 0],
        );
        assert_eq!(r, 0);
        assert_eq!(n, 5);
        let mut n2 = -1i32;
        let lr = unsafe { ioctl(fds[0], FIONREAD as u64, &mut n2 as *mut i32) };
        assert_eq!(lr, 0);
        assert_eq!(n2, 5);
        assert_eq!(translate_and_call(57, [fds[0] as u64, 0, 0, 0, 0, 0]), 0);
        assert_eq!(translate_and_call(57, [fds[1] as u64, 0, 0, 0, 0, 0]), 0);
    }

    #[test]
    fn getdents64_lists_directory() {
        let dir = tmp_path("dents");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(format!("{}/alpha", dir), b"a").unwrap();
        std::fs::write(format!("{}/beta", dir), b"bb").unwrap();
        let cdir = std::ffi::CString::new(dir.clone()).unwrap();
        let dfd = translate_and_call(
            56,
            [
                AT_FDCWD as i64 as u64,
                cdir.as_ptr() as u64,
                (O_RDONLY | ARM64_O_DIRECTORY | O_CLOEXEC) as u64,
                0,
                0,
                0,
            ],
        ) as i32;
        assert!(dfd >= 0, "open dir failed: {}", dfd);
        let mut buf = vec![0u8; 4096];
        let mut names = Vec::new();
        loop {
            let n = translate_and_call(
                61, // getdents64 -> 217
                [dfd as u64, buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0, 0],
            );
            if n == 0 {
                break;
            }
            assert!(n > 0, "getdents64 failed {}", n);
            let mut off = 0usize;
            while let Some(e) = unsafe { dirent64_next(buf.as_ptr(), n as usize, &mut off) } {
                let b = unsafe { core::slice::from_raw_parts(e.name_ptr as *const u8, e.name_len) };
                names.push(String::from_utf8_lossy(b).into_owned());
            }
        }
        assert!(names.iter().any(|n| n == "alpha"), "names: {:?}", names);
        assert!(names.iter().any(|n| n == "beta"), "names: {:?}", names);
        assert_eq!(translate_and_call(57, [dfd as u64, 0, 0, 0, 0, 0]), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn socketpair_sendmsg_recvmsg_msghdr() {
        let mut sv = [0i32; 2];
        let r = translate_and_call(
            199, // socketpair(AF_UNIX=1, SOCK_STREAM=1, 0, sv)
            [1, 1, 0, sv.as_mut_ptr() as u64, 0, 0],
        );
        assert_eq!(r, 0, "socketpair failed: {}", r);
        let msg = b"msghdr payload";
        let mut iov_tx = Iovec {
            iov_base: msg.as_ptr() as u64,
            iov_len: msg.len() as u64,
        };
        let mut mh_tx = Msghdr {
            msg_name: 0,
            msg_namelen: 0,
            msg_iov: &mut iov_tx as *mut _ as u64,
            msg_iovlen: 1,
            msg_control: 0,
            msg_controllen: 0,
            msg_flags: 0,
        };
        let w = translate_and_call(
            211, // sendmsg -> 46
            [sv[0] as u64, &mut mh_tx as *mut _ as u64, 0, 0, 0, 0],
        );
        assert_eq!(w as usize, msg.len());

        let mut rx = [0u8; 64];
        let mut iov_rx = Iovec {
            iov_base: rx.as_mut_ptr() as u64,
            iov_len: rx.len() as u64,
        };
        let mut mh_rx = Msghdr {
            msg_name: 0,
            msg_namelen: 0,
            msg_iov: &mut iov_rx as *mut _ as u64,
            msg_iovlen: 1,
            msg_control: 0,
            msg_controllen: 0,
            msg_flags: 0,
        };
        let got = translate_and_call(
            212, // recvmsg -> 47
            [sv[1] as u64, &mut mh_rx as *mut _ as u64, 0, 0, 0, 0],
        );
        assert_eq!(got as usize, msg.len());
        assert_eq!(&rx[..msg.len()], msg);

        // pure converter copies the same layout through a temp
        let mut copy = Msghdr::default();
        unsafe { msghdr_x86_to_arm64(&mh_rx, &mut copy) };
        assert_eq!(copy.msg_iovlen, 1);
        assert_eq!(copy.msg_flags, mh_rx.msg_flags);

        // compare with direct libc socketpair
        let mut lsv = [0i32; 2];
        assert_eq!(unsafe { socketpair(1, 1, 0, lsv.as_mut_ptr()) }, 0);
        unsafe { close(lsv[0]); close(lsv[1]); }
        assert_eq!(translate_and_call(57, [sv[0] as u64, 0, 0, 0, 0, 0]), 0);
        assert_eq!(translate_and_call(57, [sv[1] as u64, 0, 0, 0, 0, 0]), 0);
    }

    #[test]
    fn flock_syscall_works() {
        let path = tmp_path("flock");
        let cpath = std::ffi::CString::new(path.clone()).unwrap();
        let fd = translate_and_call(
            56,
            [AT_FDCWD as i64 as u64, cpath.as_ptr() as u64, (O_CREAT | O_RDWR) as u64, 0o600, 0, 0],
        ) as i32;
        assert!(fd >= 0);
        let r = translate_and_call(32, [fd as u64, (LOCK_EX | LOCK_NB) as u64, 0, 0, 0, 0]);
        assert_eq!(r, 0);
        let r = translate_and_call(32, [fd as u64, LOCK_UN as u64, 0, 0, 0, 0]);
        assert_eq!(r, 0);
        let fl = Flock {
            l_type: F_WRLCK,
            l_whence: 0,
            l_start: 0,
            l_len: 0,
            l_pid: 0,
        };
        let mut fl2 = Flock::default();
        unsafe { flock_arm64_to_x86(&fl, &mut fl2) };
        assert_eq!(fl, fl2);
        assert_eq!(translate_and_call(57, [fd as u64, 0, 0, 0, 0, 0]), 0);
        let _ = std::fs::remove_file(&path);
    }

}
