//! # tachyon-sys
//!
//! arm64-Linux/Bionic -> x86-64 Linux syscall and ABI translation layer for
//! TACHYON (ALR's AArch64 binary translator).
//!
//! Two API layers:
//!
//! * **Pure translation:** dense arm64 syscall number table (`sysnr`), flag /
//!   constant tables (`flags`), errno tables (`errno`), and raw-pointer struct
//!   converters (`structs`, `signal`) for stat/statx, epoll_event, sigaction,
//!   sigset, siginfo, ucontext/sigcontext, fpsimd/FXSAVE, timespec, rlimit,
//!   sysinfo, utsname, msghdr/cmsghdr, flock, dirent64, clone_args, futex_waitv,
//!   open_how and rseq.
//! * **Dispatch:** [`translate_and_call`] takes an arm64 syscall number and
//!   six register arguments and executes the equivalent host x86-64 syscall via
//!   an inline `syscall` instruction, applying the required struct/flag fixups.
//!   The return value is the raw Linux kernel result (negative `-errno` on
//!   failure), not libc's `-1`/errno split.
//!
//! Everything is `std`-only and allocation-free on the hot syscall path (the
//! common case is one table load plus one `syscall`; rare huge openat2 sizes
//! use a small Vec fallback).
//!
//! ```ignore
//! use tachyon_sys::{translate_and_call, flags::O_RDONLY};
//! let fd = translate_and_call(56, [(-100i64) as u64, path_ptr, O_RDONLY as u64, 0, 0, 0]);
//! ```

#![cfg_attr(not(test), no_std)]
#![allow(clippy::missing_safety_doc)]

pub mod dispatch;
pub mod errno;
pub mod flags;
pub mod signal;
pub mod structs;
pub mod sysnr;

pub use dispatch::{AARCH64_HWCAP, host_restore_rt_addr, raw_syscall6, translate_and_call, translate_and_call_raw};
pub use sysnr::{
    arm64_nr_to_x86_exec, lookup, name_of, nr_by_name, x86_nr_to_arm64, Action, Handler,
    ARM64_SYSCALL_COUNT, ARM64_SYSCALL_MAX, SYSCALL_NAMES, SYSCALL_TABLE,
};

/// Stat/statx, epoll, time, rlimit, sysinfo, utsname, socket msghdr, flock,
/// dirent64, clone_args, futex_waitv, rseq and open_how converters.
pub use structs::*;

/// Signal ABI structs and converters.
pub use signal::*;

/// Convenience: true if a raw syscall return value is a negative errno.
pub use errno::is_error as syscall_is_error;

#[cfg(test)]
mod table_tests {
    use super::*;
    use crate::errno::*;
    use crate::flags::*;

    #[test]
    fn syscall_table_shape_and_consistency() {
        assert_eq!(SYSCALL_TABLE.len(), ARM64_SYSCALL_COUNT);
        assert_eq!(SYSCALL_NAMES.len(), ARM64_SYSCALL_COUNT);
        assert_eq!(ARM64_SYSCALL_MAX + 1, ARM64_SYSCALL_COUNT);
        assert_eq!(ARM64_SYSCALL_COUNT, 473);

        let mut direct = 0usize;
        let mut handlers = 0usize;
        let mut unassigned = 0usize;
        let mut seen_handlers = [false; 14];
        for (nr, action) in SYSCALL_TABLE.iter().enumerate() {
            match *action {
                Action::Direct(x86) => {
                    direct += 1;
                    assert!(x86 <= 472, "arm64 {} -> invalid x86 nr {}", nr, x86);
                    assert!(!SYSCALL_NAMES[nr].is_empty(), "direct without name at {}", nr);
                }
                Action::Handler(h) => {
                    handlers += 1;
                    assert!(!SYSCALL_NAMES[nr].is_empty());
                    let idx = h as usize;
                    assert!(!seen_handlers[idx], "duplicate handler {:?}", h);
                    seen_handlers[idx] = true;
                    assert!(h.x86_nr() <= 472);
                    // Handler arm64 number must actually be the one we think.
                    let n = SYSCALL_NAMES[nr];
                    match h {
                        Handler::Fstat => assert_eq!(n, "fstat"),
                        Handler::Fstatat => assert_eq!(n, "newfstatat"),
                        Handler::Openat => assert_eq!(n, "openat"),
                        Handler::Openat2 => assert_eq!(n, "openat2"),
                        Handler::Fcntl => assert_eq!(n, "fcntl"),
                        Handler::Pipe2 => assert_eq!(n, "pipe2"),
                        Handler::EpollCtl => assert_eq!(n, "epoll_ctl"),
                        Handler::EpollPwait => assert_eq!(n, "epoll_pwait"),
                        Handler::EpollPwait2 => assert_eq!(n, "epoll_pwait2"),
                        Handler::Mmap => assert_eq!(n, "mmap"),
                        Handler::Mprotect => assert_eq!(n, "mprotect"),
                        Handler::PkeyMprotect => assert_eq!(n, "pkey_mprotect"),
                        Handler::Prctl => assert_eq!(n, "prctl"),
                        Handler::RtSigaction => assert_eq!(n, "rt_sigaction"),
                    }
                }
                Action::Unassigned => {
                    unassigned += 1;
                    assert!(SYSCALL_NAMES[nr].is_empty(), "name on unassigned slot {}", nr);
                }
            }
        }
        assert_eq!(direct + handlers + unassigned, ARM64_SYSCALL_COUNT);
        assert!(seen_handlers.iter().all(|&b| b));
        assert_eq!(handlers, 14);
        // 328 assigned arm64 syscalls total (318 historic + 10 new 463..=472)
        assert_eq!(direct + handlers, 328);
        assert_eq!(unassigned, 473 - 328);
    }

    #[test]
    fn known_number_mappings() {
        let check = |name: &str, arm: u32, x86: u32| {
            assert_eq!(nr_by_name(name), Some(arm), "nr_by_name({})", name);
            assert_eq!(name_of(arm), Some(name), "name_of({})", arm);
            assert_eq!(lookup(arm as u64), Action::Direct(x86), "{} -> x86", name);
        };
        check("io_setup", 0, 206);
        check("getcwd", 17, 79);
        check("dup", 23, 32);
        check("dup3", 24, 292);
        check("read", 63, 0);
        check("write", 64, 1);
        check("lseek", 62, 8);
        check("close", 57, 3);
        check("futex", 98, 202);
        check("nanosleep", 101, 35);
        check("clock_gettime", 113, 228);
        check("clock_getres", 114, 229);
        check("clock_nanosleep", 115, 230);
        check("rt_sigprocmask", 135, 14);
        check("uname", 160, 63);
        check("getrlimit", 163, 97);
        check("setrlimit", 164, 160);
        check("getpid", 172, 39);
        check("gettid", 178, 186);
        check("sysinfo", 179, 99);
        check("socket", 198, 41);
        check("clone", 220, 56);
        check("execve", 221, 59);
        check("exit", 93, 60);
        check("exit_group", 94, 231);
        check("renameat", 38, 264);
        check("renameat2", 276, 316);
        check("statx", 291, 332);
        check("rseq", 293, 334);
        check("kexec_file_load", 294, 320);
        check("fchmodat2", 452, 452);
        check("mseal", 462, 462);
        check("setxattrat", 463, 463);
        check("fchroot", 472, 472);

        // handler mappings (underlying x86 syscall number)
        assert_eq!(lookup(21), Action::Handler(Handler::EpollCtl));
        assert_eq!(lookup(22), Action::Handler(Handler::EpollPwait));
        assert_eq!(lookup(25), Action::Handler(Handler::Fcntl));
        assert_eq!(lookup(59), Action::Handler(Handler::Pipe2));
        assert_eq!(lookup(79), Action::Handler(Handler::Fstatat));
        assert_eq!(lookup(80), Action::Handler(Handler::Fstat));
        assert_eq!(lookup(134), Action::Handler(Handler::RtSigaction));
        assert_eq!(lookup(167), Action::Handler(Handler::Prctl));
        assert_eq!(lookup(222), Action::Handler(Handler::Mmap));
        assert_eq!(lookup(226), Action::Handler(Handler::Mprotect));
        assert_eq!(lookup(288), Action::Handler(Handler::PkeyMprotect));
        assert_eq!(lookup(437), Action::Handler(Handler::Openat2));
        assert_eq!(lookup(441), Action::Handler(Handler::EpollPwait2));
    }

    #[test]
    fn all_known_arm64_names_present() {
        // Every arm64 syscall that exists on 64-bit arm64 must be named.
        let must_exist = [
            "io_setup", "setxattr", "getcwd", "eventfd2", "epoll_create1", "epoll_ctl",
            "epoll_pwait", "dup", "dup3", "fcntl", "ioctl", "flock", "mknodat", "mkdirat",
            "unlinkat", "symlinkat", "linkat", "renameat", "umount2", "mount", "statfs",
            "fstatfs", "truncate", "ftruncate", "fallocate", "faccessat", "chdir", "fchdir",
            "chroot", "fchmod", "fchmodat", "fchownat", "fchown", "openat", "close", "pipe2",
            "getdents64", "lseek", "read", "write", "readv", "writev", "pread64", "pwrite64",
            "sendfile", "pselect6", "ppoll", "signalfd4", "readlinkat", "newfstatat", "fstat",
            "utimensat", "exit", "exit_group", "waitid", "futex", "nanosleep", "clock_gettime",
            "ptrace", "kill", "sigaltstack", "rt_sigaction", "rt_sigprocmask", "rt_sigreturn",
            "uname", "getrlimit", "setrlimit", "getrusage", "prctl", "gettimeofday", "getpid",
            "gettid", "sysinfo", "socket", "socketpair", "bind", "listen", "accept", "connect",
            "sendto", "recvfrom", "sendmsg", "recvmsg", "brk", "munmap", "mremap", "clone",
            "execve", "mmap", "mprotect", "msync", "madvise", "wait4", "prlimit64", "setns",
            "sendmmsg", "renameat2", "seccomp", "getrandom", "memfd_create", "bpf", "execveat",
            "mlock2", "copy_file_range", "preadv2", "pwritev2", "statx", "rseq", "clone3",
            "close_range", "openat2", "faccessat2", "epoll_pwait2", "mseal", "fchroot",
        ];
        for name in must_exist {
            assert!(nr_by_name(name).is_some(), "missing arm64 syscall {}", name);
        }
        // Syscalls that do NOT exist on arm64 64-bit must not be in the table.
        for absent in ["open", "stat", "lstat", "poll", "dup2", "pipe", "fork", "vfork"] {
            assert_eq!(nr_by_name(absent), None, "{} should not exist on arm64", absent);
        }
    }

    #[test]
    fn reverse_lookup_roundtrip() {
        for (nr, action) in SYSCALL_TABLE.iter().enumerate() {
            let x86 = match *action {
                Action::Direct(n) => n,
                Action::Handler(h) => h.x86_nr(),
                Action::Unassigned => continue,
            };
            // reverse lookup should find an arm64 nr that executes as that x86 nr
            let arm = x86_nr_to_arm64(x86).expect("reverse lookup failed");
            assert_eq!(arm64_nr_to_x86_exec(arm), Some(x86));
            // our own entry must map to x86; multiple arm64 entries can share
            // the same x86 nr only if the table intentionally does that.
            let _ = nr;
        }
        assert_eq!(x86_nr_to_arm64(0), Some(63)); // read
        assert_eq!(x86_nr_to_arm64(1), Some(64)); // write
        assert_eq!(x86_nr_to_arm64(5), Some(80)); // fstat (via handler)
        assert_eq!(arm64_nr_to_x86_exec(21), Some(233));
    }

    #[test]
    fn errno_table_consistency() {
        let mut prev = 0;
        for e in ERRNO_TABLE {
            assert!(e.nr > prev, "errno table not ascending at {}", e.nr);
            assert!(e.nr > 0 && e.nr <= ERRNO_MAX);
            prev = e.nr;
            assert!(!e.name.is_empty());
            assert_eq!(arm64_to_x86(e.nr), e.nr);
            assert_eq!(x86_to_arm64(e.nr), e.nr);
            assert_eq!(errno_name(e.nr), Some(e.name));
        }
        assert_eq!(ERRNO_TABLE.last().unwrap().nr, ERRNO_MAX);
        assert_eq!(EPERM, 1);
        assert_eq!(ENOENT, 2);
        assert_eq!(EAGAIN, 11);
        assert_eq!(EWOULDBLOCK, EAGAIN);
        assert_eq!(ENOSYS, 38);
        assert_eq!(ETIMEDOUT, 110);
        assert_eq!(EDEADLOCK, EDEADLK);
        assert_eq!(ENOTSUP, EOPNOTSUPP);
        assert!(is_error(-1));
        assert!(is_error(-4095));
        assert!(!is_error(0));
        assert!(!is_error(10));
        assert!(!is_error(-4096));
        assert_eq!(errno_of(-2), 2);
        assert_eq!(errno_of(0), 0);
        assert_eq!(errno_of(1234), 0);
    }

    #[test]
    fn open_flag_translation_exhaustive() {
        // every documented flag pair must round-trip
        for e in OPEN_FLAG_TABLE {
            assert_eq!(arm64_open_flags_to_x86(e.arm64), e.x86, "{}", e.name);
            assert_eq!(x86_open_flags_to_arm64(e.x86), e.arm64, "{}", e.name);
        }
        // O_TMPFILE includes O_DIRECTORY and must map to x86 O_TMPFILE
        assert_eq!(ARM64_O_TMPFILE, 0x0040_4000);
        assert_eq!(X86_O_TMPFILE, 0x0041_0000);
        assert_eq!(arm64_open_flags_to_x86(ARM64_O_TMPFILE), X86_O_TMPFILE);
        assert_eq!(x86_open_flags_to_arm64(X86_O_TMPFILE), ARM64_O_TMPFILE);
        // random combinations
        for &a in &[0u32, O_RDONLY, O_WRONLY, O_RDWR, O_CREAT | O_EXCL, O_NONBLOCK | O_CLOEXEC] {
            for &b in &[
                ARM64_O_DIRECTORY,
                ARM64_O_NOFOLLOW,
                ARM64_O_DIRECT,
                ARM64_O_LARGEFILE,
                ARM64_O_DIRECTORY | ARM64_O_NOFOLLOW | ARM64_O_DIRECT | ARM64_O_LARGEFILE,
                ARM64_O_TMPFILE,
            ] {
                let f = a | b;
                assert_eq!(x86_open_flags_to_arm64(arm64_open_flags_to_x86(f)), f);
            }
        }
        // distinct bit positions actually move
        assert_eq!(arm64_open_flags_to_x86(ARM64_O_DIRECTORY), 0x10000);
        assert_eq!(arm64_open_flags_to_x86(ARM64_O_NOFOLLOW), 0x20000);
        assert_eq!(arm64_open_flags_to_x86(ARM64_O_DIRECT), 0x4000);
        assert_eq!(arm64_open_flags_to_x86(ARM64_O_LARGEFILE), 0x8000);
    }

    #[test]
    fn flag_tables_are_sane() {
        // PROT: BTI/MTE stripped, shared bits preserved
        assert_eq!(arm64_prot_to_x86(PROT_READ | PROT_WRITE | ARM64_PROT_BTI | ARM64_PROT_MTE), PROT_READ | PROT_WRITE);
        assert_eq!(arm64_prot_to_x86(PROT_EXEC | PROT_SEM | PROT_GROWSDOWN), PROT_EXEC | PROT_SEM | PROT_GROWSDOWN);
        assert_eq!(arm64_prot_to_x86(0xffff_ffff), 0xffff_ffcf);

        // MAP flags identity
        for f in [MAP_SHARED, MAP_PRIVATE, MAP_FIXED, MAP_ANONYMOUS, MAP_STACK, MAP_FIXED_NOREPLACE, MAP_HUGETLB] {
            assert_eq!(arm64_mmap_flags_to_x86(f), f);
        }

        // signals identity and table complete 1..31
        for (i, (nr, name)) in SIGNAL_TABLE.iter().enumerate() {
            assert_eq!(*nr, i as i32 + 1, "signal table gap");
            assert!(!name.is_empty());
            assert_eq!(arm64_signal_to_x86(*nr), *nr);
            assert_eq!(x86_signal_to_arm64(*nr), *nr);
        }
        for e in SA_FLAG_TABLE {
            assert_eq!(arm64_sa_flags_to_x86(e.arm64), e.x86);
            assert_eq!(x86_sa_flags_to_arm64(e.x86), e.arm64);
        }
        assert_eq!(SA_RESTORER, 0x0400_0000);
        assert_eq!(SA_SIGINFO, 4);

        // futex wake-op decode
        let val3 = (FUTEX_OP_ADD << 28) | (FUTEX_OP_CMP_EQ << 24) | (0xabc << 12) | 0x123;
        let (op, oparg, cmp, cmparg) = futex_wake_op_decode(val3);
        assert_eq!(op, FUTEX_OP_ADD as u8);
        assert_eq!(cmp, FUTEX_OP_CMP_EQ as u8);
        assert_eq!(oparg, 0x123);
        assert_eq!(cmparg, 0xabc);

        // ioctl encode/decode matches table entries
        assert_eq!(io(b'T' as u32, 0x01), 0x5401);
        assert_eq!(ior(b'T' as u32, 0x30, 4), TIOCGPTN);
        assert_eq!(iow(b'T' as u32, 0x31, 4), TIOCSPTLCK);
        assert_eq!(TCGETS, ioc(0, b'T' as u32, 0x01, 0));
        for e in IOCTL_TABLE {
            assert_eq!(arm64_ioctl_to_x86(e.nr), e.nr);
            assert_eq!(x86_ioctl_to_arm64(e.nr), e.nr);
        }
        assert_eq!(arm64_ioctl_to_x86(TIOCGWINSZ), 0x5413);
        // arm64-only pkey bits filtered
        assert_eq!(arm64_pkey_access_to_x86(ARM64_PKEY_DISABLE_READ | ARM64_PKEY_DISABLE_EXECUTE | PKEY_DISABLE_WRITE), PKEY_DISABLE_WRITE);
    }
}
