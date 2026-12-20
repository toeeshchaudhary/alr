//! Flag, constant and small encoding tables for the arm64 -> x86-64 syscall ABI.
//!
//! Most syscall-facing constants are shared by the Linux asm-generic headers,
//! but open(2) flags, mmap protection bits, signal/sigaction bit values and a
//! few ARM-only prctl/pkey options need explicit handling. All translation
//! functions here are pure and `const` where possible, so they fold away on
//! hot paths.

// ---------------------------------------------------------------------------
// open(2) / fcntl(2) flags
// ---------------------------------------------------------------------------

// Common flags (same numeric value on arm64 and x86-64).
pub const O_ACCMODE: u32 = 0o3;
pub const O_RDONLY: u32 = 0o0;
pub const O_WRONLY: u32 = 0o1;
pub const O_RDWR: u32 = 0o2;
pub const O_CREAT: u32 = 0o100;
pub const O_EXCL: u32 = 0o200;
pub const O_NOCTTY: u32 = 0o400;
pub const O_TRUNC: u32 = 0o1000;
pub const O_APPEND: u32 = 0o2000;
pub const O_NONBLOCK: u32 = 0o4000;
pub const O_NDELAY: u32 = O_NONBLOCK;
pub const O_DSYNC: u32 = 0o10000;
pub const FASYNC: u32 = 0o20000;
pub const O_NOATIME: u32 = 0o1000000;
pub const O_CLOEXEC: u32 = 0o2000000;
pub const O_SYNC: u32 = 0o4010000;
pub const O_PATH: u32 = 0o10000000;
pub const O_EMPTYPATH: u32 = 1 << 26;

// The four flags whose bit positions differ between arm64 (asm/arm64/fcntl.h)
// and x86-64 (asm-generic/fcntl.h):
//
//   flag         arm64 bit   x86-64 bit
//   O_DIRECTORY     14 (0x4000)   16 (0x10000)
//   O_NOFOLLOW      15 (0x8000)   17 (0x20000)
//   O_DIRECT        16 (0x10000)  14 (0x4000)
//   O_LARGEFILE     17 (0x20000)  15 (0x8000)
pub const ARM64_O_DIRECTORY: u32 = 0x4000;
pub const ARM64_O_NOFOLLOW: u32 = 0x8000;
pub const ARM64_O_DIRECT: u32 = 0x10000;
pub const ARM64_O_LARGEFILE: u32 = 0x20000;

pub const X86_O_DIRECT: u32 = 0x4000;
pub const X86_O_LARGEFILE: u32 = 0x8000;
pub const X86_O_DIRECTORY: u32 = 0x10000;
pub const X86_O_NOFOLLOW: u32 = 0x20000;

// O_TMPFILE is __O_TMPFILE (1 << 22) | O_DIRECTORY, so it inherits the
// different O_DIRECTORY position.
pub const ARM64_O_TMPFILE: u32 = (1 << 22) | ARM64_O_DIRECTORY; // 0x0040_4000
pub const X86_O_TMPFILE: u32 = (1 << 22) | X86_O_DIRECTORY; // 0x0041_0000

/// Translate arm64 open/openat/fcntl/openat2 flags to x86-64 flags.
/// All bits other than the four permuted bits (14..=17) are identical.
#[inline]
pub const fn arm64_open_flags_to_x86(flags: u32) -> u32 {
    let mut out = flags & !0x0003_c000;
    if flags & ARM64_O_DIRECTORY != 0 {
        out |= X86_O_DIRECTORY;
    }
    if flags & ARM64_O_NOFOLLOW != 0 {
        out |= X86_O_NOFOLLOW;
    }
    if flags & ARM64_O_DIRECT != 0 {
        out |= X86_O_DIRECT;
    }
    if flags & ARM64_O_LARGEFILE != 0 {
        out |= X86_O_LARGEFILE;
    }
    out
}

/// Translate x86-64 open flags (e.g. returned by F_GETFL) to arm64 flags.
#[inline]
pub const fn x86_open_flags_to_arm64(flags: u32) -> u32 {
    let mut out = flags & !0x0003_c000;
    if flags & X86_O_DIRECTORY != 0 {
        out |= ARM64_O_DIRECTORY;
    }
    if flags & X86_O_NOFOLLOW != 0 {
        out |= ARM64_O_NOFOLLOW;
    }
    if flags & X86_O_DIRECT != 0 {
        out |= ARM64_O_DIRECT;
    }
    if flags & X86_O_LARGEFILE != 0 {
        out |= ARM64_O_LARGEFILE;
    }
    out
}

#[derive(Clone, Copy, Debug)]
pub struct FlagPair {
    pub name: &'static str,
    pub arm64: u32,
    pub x86: u32,
}

/// Documentation / test table of open flags and their per-architecture values.
pub const OPEN_FLAG_TABLE: &[FlagPair] = &[
    FlagPair { name: "O_RDONLY", arm64: O_RDONLY, x86: O_RDONLY },
    FlagPair { name: "O_WRONLY", arm64: O_WRONLY, x86: O_WRONLY },
    FlagPair { name: "O_RDWR", arm64: O_RDWR, x86: O_RDWR },
    FlagPair { name: "O_CREAT", arm64: O_CREAT, x86: O_CREAT },
    FlagPair { name: "O_EXCL", arm64: O_EXCL, x86: O_EXCL },
    FlagPair { name: "O_NOCTTY", arm64: O_NOCTTY, x86: O_NOCTTY },
    FlagPair { name: "O_TRUNC", arm64: O_TRUNC, x86: O_TRUNC },
    FlagPair { name: "O_APPEND", arm64: O_APPEND, x86: O_APPEND },
    FlagPair { name: "O_NONBLOCK", arm64: O_NONBLOCK, x86: O_NONBLOCK },
    FlagPair { name: "O_DSYNC", arm64: O_DSYNC, x86: O_DSYNC },
    FlagPair { name: "FASYNC", arm64: FASYNC, x86: FASYNC },
    FlagPair { name: "O_DIRECT", arm64: ARM64_O_DIRECT, x86: X86_O_DIRECT },
    FlagPair { name: "O_LARGEFILE", arm64: ARM64_O_LARGEFILE, x86: X86_O_LARGEFILE },
    FlagPair { name: "O_DIRECTORY", arm64: ARM64_O_DIRECTORY, x86: X86_O_DIRECTORY },
    FlagPair { name: "O_NOFOLLOW", arm64: ARM64_O_NOFOLLOW, x86: X86_O_NOFOLLOW },
    FlagPair { name: "O_NOATIME", arm64: O_NOATIME, x86: O_NOATIME },
    FlagPair { name: "O_CLOEXEC", arm64: O_CLOEXEC, x86: O_CLOEXEC },
    FlagPair { name: "O_SYNC", arm64: O_SYNC, x86: O_SYNC },
    FlagPair { name: "O_PATH", arm64: O_PATH, x86: O_PATH },
    FlagPair { name: "__O_TMPFILE", arm64: 1 << 22, x86: 1 << 22 },
    FlagPair { name: "O_TMPFILE", arm64: ARM64_O_TMPFILE, x86: X86_O_TMPFILE },
    FlagPair { name: "O_EMPTYPATH", arm64: O_EMPTYPATH, x86: O_EMPTYPATH },
];

// fcntl commands: identical numbers on both ABIs.
pub const F_DUPFD: i32 = 0;
pub const F_GETFD: i32 = 1;
pub const F_SETFD: i32 = 2;
pub const F_GETFL: i32 = 3;
pub const F_SETFL: i32 = 4;
pub const F_GETLK: i32 = 5;
pub const F_SETLK: i32 = 6;
pub const F_SETLKW: i32 = 7;
pub const F_SETOWN: i32 = 8;
pub const F_GETOWN: i32 = 9;
pub const F_SETSIG: i32 = 10;
pub const F_GETSIG: i32 = 11;
pub const F_SETOWN_EX: i32 = 15;
pub const F_GETOWN_EX: i32 = 16;
pub const F_GETOWNER_UIDS: i32 = 17;
pub const F_OFD_GETLK: i32 = 36;
pub const F_OFD_SETLK: i32 = 37;
pub const F_OFD_SETLKW: i32 = 38;
pub const F_DUPFD_CLOEXEC: i32 = 1030;
pub const F_SETPIPE_SZ: i32 = 1031;
pub const F_GETPIPE_SZ: i32 = 1032;
pub const F_ADD_SEALS: i32 = 1033;
pub const F_GET_SEALS: i32 = 1034;
pub const F_GET_RW_HINT: i32 = 1035;
pub const F_SET_RW_HINT: i32 = 1036;
pub const F_GET_FILE_RW_HINT: i32 = 1037;
pub const F_SET_FILE_RW_HINT: i32 = 1038;

pub const FD_CLOEXEC: i32 = 1;
pub const F_RDLCK: i16 = 0;
pub const F_WRLCK: i16 = 1;
pub const F_UNLCK: i16 = 2;

pub const LOCK_SH: i32 = 1;
pub const LOCK_EX: i32 = 2;
pub const LOCK_NB: i32 = 4;
pub const LOCK_UN: i32 = 8;

// AT_* flags for *at() syscalls. Same values on both ABIs.
pub const AT_FDCWD: i32 = -100;
pub const AT_SYMLINK_NOFOLLOW: i32 = 0x100;
pub const AT_EACCESS: i32 = 0x200;
pub const AT_REMOVEDIR: i32 = 0x200;
pub const AT_SYMLINK_FOLLOW: i32 = 0x400;
pub const AT_NO_AUTOMOUNT: i32 = 0x800;
pub const AT_EMPTY_PATH: i32 = 0x1000;
pub const AT_RECURSIVE: i32 = 0x8000;
pub const AT_STATX_SYNC_TYPE: i32 = 0x6000;
pub const AT_STATX_SYNC_AS_STAT: i32 = 0x0000;
pub const AT_STATX_FORCE_SYNC: i32 = 0x2000;
pub const AT_STATX_DONT_SYNC: i32 = 0x4000;

// ---------------------------------------------------------------------------
// mmap / mprotect / madvise
// ---------------------------------------------------------------------------

pub const PROT_NONE: u32 = 0x0;
pub const PROT_READ: u32 = 0x1;
pub const PROT_WRITE: u32 = 0x2;
pub const PROT_EXEC: u32 = 0x4;
pub const PROT_SEM: u32 = 0x8;
/// arm64-only protection bits (BTI guard / MTE tags).
pub const ARM64_PROT_BTI: u32 = 0x10;
pub const ARM64_PROT_MTE: u32 = 0x20;
pub const PROT_GROWSDOWN: u32 = 0x0100_0000;
pub const PROT_GROWSUP: u32 = 0x0200_0000;

pub const MAP_SHARED: u32 = 0x01;
pub const MAP_PRIVATE: u32 = 0x02;
pub const MAP_SHARED_VALIDATE: u32 = 0x03;
pub const MAP_TYPE: u32 = 0x0f;
pub const MAP_FIXED: u32 = 0x10;
pub const MAP_ANONYMOUS: u32 = 0x20;
pub const MAP_ANON: u32 = MAP_ANONYMOUS;
pub const MAP_GROWSDOWN: u32 = 0x0100;
pub const MAP_DENYWRITE: u32 = 0x0800;
pub const MAP_EXECUTABLE: u32 = 0x1000;
pub const MAP_LOCKED: u32 = 0x2000;
pub const MAP_NORESERVE: u32 = 0x4000;
pub const MAP_POPULATE: u32 = 0x8000;
pub const MAP_NONBLOCK: u32 = 0x1_0000;
pub const MAP_STACK: u32 = 0x2_0000;
pub const MAP_HUGETLB: u32 = 0x4_0000;
pub const MAP_SYNC: u32 = 0x8_0000;
pub const MAP_FIXED_NOREPLACE: u32 = 0x10_0000;
pub const MAP_UNINITIALIZED: u32 = 0x400_0000;
pub const MAP_HUGE_SHIFT: u32 = 26;
/// x86-64-only flags; arm64 never defines them.
pub const X86_MAP_32BIT: u32 = 0x40;
pub const X86_MAP_ABOVE4G: u32 = 0x80;

/// Strip arm64-only protection bits (PROT_BTI / PROT_MTE) before the x86 call.
/// x86-64 PROT_READ/WRITE/EXEC/SEM/GROWSDOWN/GROWSUP share arm64 values.
#[inline]
pub const fn arm64_prot_to_x86(prot: u32) -> u32 {
    prot & !(ARM64_PROT_BTI | ARM64_PROT_MTE)
}

#[inline]
pub const fn x86_prot_to_arm64(prot: u32) -> u32 {
    prot
}

/// The common MAP_* bits are identical on arm64 and x86-64. x86-only MAP_32BIT
/// and MAP_ABOVE4G are never set by arm64 userspace; leave them untouched.
#[inline]
pub const fn arm64_mmap_flags_to_x86(flags: u32) -> u32 {
    flags
}

#[inline]
pub const fn x86_mmap_flags_to_arm64(flags: u32) -> u32 {
    flags
}

pub const MREMAP_MAYMOVE: u32 = 1;
pub const MREMAP_FIXED: u32 = 2;
pub const MREMAP_DONTUNMAP: u32 = 4;

pub const MCL_CURRENT: u32 = 1;
pub const MCL_FUTURE: u32 = 2;
pub const MCL_ONFAULT: u32 = 4;

pub const MADV_NORMAL: u32 = 0;
pub const MADV_RANDOM: u32 = 1;
pub const MADV_SEQUENTIAL: u32 = 2;
pub const MADV_WILLNEED: u32 = 3;
pub const MADV_DONTNEED: u32 = 4;
pub const MADV_FREE: u32 = 8;
pub const MADV_REMOVE: u32 = 9;
pub const MADV_DONTFORK: u32 = 10;
pub const MADV_DOFORK: u32 = 11;
pub const MADV_MERGEABLE: u32 = 12;
pub const MADV_UNMERGEABLE: u32 = 13;
pub const MADV_HUGEPAGE: u32 = 14;
pub const MADV_NOHUGEPAGE: u32 = 15;
pub const MADV_DONTDUMP: u32 = 16;
pub const MADV_DODUMP: u32 = 17;
pub const MADV_WIPEONFORK: u32 = 18;
pub const MADV_KEEPONFORK: u32 = 19;
pub const MADV_COLD: u32 = 20;
pub const MADV_PAGEOUT: u32 = 21;
pub const MADV_COLLAPSE: u32 = 25;

// Memory protection keys: arm64 has READ/EXECUTE disable bits that x86 lacks.
pub const PKEY_DISABLE_ACCESS: u32 = 0x1;
pub const PKEY_DISABLE_WRITE: u32 = 0x2;
pub const ARM64_PKEY_DISABLE_EXECUTE: u32 = 0x4;
pub const ARM64_PKEY_DISABLE_READ: u32 = 0x8;

/// x86-64 only understands access/write-disable bits.
#[inline]
pub const fn arm64_pkey_access_to_x86(access: u32) -> u32 {
    access & (PKEY_DISABLE_ACCESS | PKEY_DISABLE_WRITE)
}

// ---------------------------------------------------------------------------
// signals / sigaction
// ---------------------------------------------------------------------------

pub const SIGHUP: i32 = 1;
pub const SIGINT: i32 = 2;
pub const SIGQUIT: i32 = 3;
pub const SIGILL: i32 = 4;
pub const SIGTRAP: i32 = 5;
pub const SIGABRT: i32 = 6;
pub const SIGBUS: i32 = 7;
pub const SIGFPE: i32 = 8;
pub const SIGKILL: i32 = 9;
pub const SIGUSR1: i32 = 10;
pub const SIGSEGV: i32 = 11;
pub const SIGUSR2: i32 = 12;
pub const SIGPIPE: i32 = 13;
pub const SIGALRM: i32 = 14;
pub const SIGTERM: i32 = 15;
pub const SIGSTKFLT: i32 = 16;
pub const SIGCHLD: i32 = 17;
pub const SIGCONT: i32 = 18;
pub const SIGSTOP: i32 = 19;
pub const SIGTSTP: i32 = 20;
pub const SIGTTIN: i32 = 21;
pub const SIGTTOU: i32 = 22;
pub const SIGURG: i32 = 23;
pub const SIGXCPU: i32 = 24;
pub const SIGXFSZ: i32 = 25;
pub const SIGVTALRM: i32 = 26;
pub const SIGPROF: i32 = 27;
pub const SIGWINCH: i32 = 28;
pub const SIGIO: i32 = 29;
pub const SIGPOLL: i32 = 29;
pub const SIGPWR: i32 = 30;
pub const SIGSYS: i32 = 31;
pub const SIGRTMIN: i32 = 32;
pub const SIGRTMAX: i32 = 64;

pub const SIGNAL_TABLE: &[(i32, &str)] = &[
    (SIGHUP, "SIGHUP"),
    (SIGINT, "SIGINT"),
    (SIGQUIT, "SIGQUIT"),
    (SIGILL, "SIGILL"),
    (SIGTRAP, "SIGTRAP"),
    (SIGABRT, "SIGABRT"),
    (SIGBUS, "SIGBUS"),
    (SIGFPE, "SIGFPE"),
    (SIGKILL, "SIGKILL"),
    (SIGUSR1, "SIGUSR1"),
    (SIGSEGV, "SIGSEGV"),
    (SIGUSR2, "SIGUSR2"),
    (SIGPIPE, "SIGPIPE"),
    (SIGALRM, "SIGALRM"),
    (SIGTERM, "SIGTERM"),
    (SIGSTKFLT, "SIGSTKFLT"),
    (SIGCHLD, "SIGCHLD"),
    (SIGCONT, "SIGCONT"),
    (SIGSTOP, "SIGSTOP"),
    (SIGTSTP, "SIGTSTP"),
    (SIGTTIN, "SIGTTIN"),
    (SIGTTOU, "SIGTTOU"),
    (SIGURG, "SIGURG"),
    (SIGXCPU, "SIGXCPU"),
    (SIGXFSZ, "SIGXFSZ"),
    (SIGVTALRM, "SIGVTALRM"),
    (SIGPROF, "SIGPROF"),
    (SIGWINCH, "SIGWINCH"),
    (SIGIO, "SIGIO"),
    (SIGPWR, "SIGPWR"),
    (SIGSYS, "SIGSYS"),
];

/// Signal numbers are identical on arm64 (asm-generic) and x86-64 (1..64),
/// including SIGSTKFLT=16 and the real-time range 32..64.
#[inline]
pub const fn arm64_signal_to_x86(sig: i32) -> i32 {
    sig
}

#[inline]
pub const fn x86_signal_to_arm64(sig: i32) -> i32 {
    sig
}

// SA_* flags. Both architectures define SA_RESTORER as 0x04000000, and all
// other generic bits match.
pub const SA_NOCLDSTOP: u32 = 0x0000_0001;
pub const SA_NOCLDWAIT: u32 = 0x0000_0002;
pub const SA_SIGINFO: u32 = 0x0000_0004;
pub const SA_UNSUPPORTED: u32 = 0x0000_0400;
pub const SA_EXPOSE_TAGBITS: u32 = 0x0000_0800;
pub const SA_RESTORER: u32 = 0x0400_0000;
pub const SA_ONSTACK: u32 = 0x0800_0000;
pub const SA_RESTART: u32 = 0x1000_0000;
pub const SA_NODEFER: u32 = 0x4000_0000;
pub const SA_RESETHAND: u32 = 0x8000_0000;
pub const SA_NOMASK: u32 = SA_NODEFER;
pub const SA_ONESHOT: u32 = SA_RESETHAND;

#[derive(Clone, Copy, Debug)]
pub struct SaFlagEntry {
    pub name: &'static str,
    pub arm64: u32,
    pub x86: u32,
}

pub const SA_FLAG_TABLE: &[SaFlagEntry] = &[
    SaFlagEntry { name: "SA_NOCLDSTOP", arm64: SA_NOCLDSTOP, x86: SA_NOCLDSTOP },
    SaFlagEntry { name: "SA_NOCLDWAIT", arm64: SA_NOCLDWAIT, x86: SA_NOCLDWAIT },
    SaFlagEntry { name: "SA_SIGINFO", arm64: SA_SIGINFO, x86: SA_SIGINFO },
    SaFlagEntry { name: "SA_UNSUPPORTED", arm64: SA_UNSUPPORTED, x86: SA_UNSUPPORTED },
    SaFlagEntry { name: "SA_EXPOSE_TAGBITS", arm64: SA_EXPOSE_TAGBITS, x86: SA_EXPOSE_TAGBITS },
    SaFlagEntry { name: "SA_RESTORER", arm64: SA_RESTORER, x86: SA_RESTORER },
    SaFlagEntry { name: "SA_ONSTACK", arm64: SA_ONSTACK, x86: SA_ONSTACK },
    SaFlagEntry { name: "SA_RESTART", arm64: SA_RESTART, x86: SA_RESTART },
    SaFlagEntry { name: "SA_NODEFER", arm64: SA_NODEFER, x86: SA_NODEFER },
    SaFlagEntry { name: "SA_RESETHAND", arm64: SA_RESETHAND, x86: SA_RESETHAND },
];

#[inline]
pub const fn arm64_sa_flags_to_x86(flags: u32) -> u32 {
    flags
}

#[inline]
pub const fn x86_sa_flags_to_arm64(flags: u32) -> u32 {
    flags
}

pub const SIG_BLOCK: i32 = 0;
pub const SIG_UNBLOCK: i32 = 1;
pub const SIG_SETMASK: i32 = 2;

pub const SS_ONSTACK: i32 = 1;
pub const SS_DISABLE: i32 = 2;
pub const SS_AUTODISARM: i32 = 1 << 31;

// AUDIT_ARCH values used in siginfo si_arch for SIGSYS/seccomp.
pub const AUDIT_ARCH_AARCH64: u32 = 0xC000_00B7;
pub const AUDIT_ARCH_X86_64: u32 = 0xC000_003E;

// ---------------------------------------------------------------------------
// clone / clone3
// ---------------------------------------------------------------------------

pub const CLONE_VM: u64 = 0x0000_0100;
pub const CLONE_FS: u64 = 0x0000_0200;
pub const CLONE_FILES: u64 = 0x0000_0400;
pub const CLONE_SIGHAND: u64 = 0x0000_0800;
pub const CLONE_PIDFD: u64 = 0x0000_1000;
pub const CLONE_PTRACE: u64 = 0x0000_2000;
pub const CLONE_VFORK: u64 = 0x0000_4000;
pub const CLONE_PARENT: u64 = 0x0000_8000;
pub const CLONE_THREAD: u64 = 0x0001_0000;
pub const CLONE_NEWNS: u64 = 0x0002_0000;
pub const CLONE_SYSVSEM: u64 = 0x0004_0000;
pub const CLONE_SETTLS: u64 = 0x0008_0000;
pub const CLONE_PARENT_SETTID: u64 = 0x0010_0000;
pub const CLONE_CHILD_CLEARTID: u64 = 0x0020_0000;
pub const CLONE_DETACHED: u64 = 0x0040_0000;
pub const CLONE_UNTRACED: u64 = 0x0080_0000;
pub const CLONE_CHILD_SETTID: u64 = 0x0100_0000;
pub const CLONE_NEWCGROUP: u64 = 0x0200_0000;
pub const CLONE_NEWUTS: u64 = 0x0400_0000;
pub const CLONE_NEWIPC: u64 = 0x0800_0000;
pub const CLONE_NEWUSER: u64 = 0x1000_0000;
pub const CLONE_NEWPID: u64 = 0x2000_0000;
pub const CLONE_NEWNET: u64 = 0x4000_0000;
pub const CLONE_IO: u64 = 0x8000_0000;
pub const CLONE_CLEAR_SIGHAND: u64 = 1 << 32;
pub const CLONE_INTO_CGROUP: u64 = 1 << 33;

pub const CLONE_ARGS_SIZE_VER0: usize = 64;
pub const CLONE_ARGS_SIZE_VER1: usize = 80;
pub const CLONE_ARGS_SIZE_VER2: usize = 88;

/// CLONE_* flag values are architecture-independent.
#[inline]
pub const fn arm64_clone_flags_to_x86(flags: u64) -> u64 {
    flags
}

// ---------------------------------------------------------------------------
// futex
// ---------------------------------------------------------------------------

pub const FUTEX_WAIT: u32 = 0;
pub const FUTEX_WAKE: u32 = 1;
pub const FUTEX_FD: u32 = 2;
pub const FUTEX_REQUEUE: u32 = 3;
pub const FUTEX_CMP_REQUEUE: u32 = 4;
pub const FUTEX_WAKE_OP: u32 = 5;
pub const FUTEX_LOCK_PI: u32 = 6;
pub const FUTEX_UNLOCK_PI: u32 = 7;
pub const FUTEX_TRYLOCK_PI: u32 = 8;
pub const FUTEX_WAIT_BITSET: u32 = 9;
pub const FUTEX_WAKE_BITSET: u32 = 10;
pub const FUTEX_WAIT_REQUEUE_PI: u32 = 11;
pub const FUTEX_CMP_REQUEUE_PI: u32 = 12;
pub const FUTEX_LOCK_PI2: u32 = 13;
pub const FUTEX_PRIVATE_FLAG: u32 = 128;
pub const FUTEX_CLOCK_REALTIME: u32 = 256;
pub const FUTEX_CMD_MASK: u32 = !(FUTEX_PRIVATE_FLAG | FUTEX_CLOCK_REALTIME);

pub const FUTEX_WAIT_PRIVATE: u32 = FUTEX_WAIT | FUTEX_PRIVATE_FLAG;
pub const FUTEX_WAKE_PRIVATE: u32 = FUTEX_WAKE | FUTEX_PRIVATE_FLAG;
pub const FUTEX_REQUEUE_PRIVATE: u32 = FUTEX_REQUEUE | FUTEX_PRIVATE_FLAG;
pub const FUTEX_CMP_REQUEUE_PRIVATE: u32 = FUTEX_CMP_REQUEUE | FUTEX_PRIVATE_FLAG;
pub const FUTEX_WAKE_OP_PRIVATE: u32 = FUTEX_WAKE_OP | FUTEX_PRIVATE_FLAG;
pub const FUTEX_LOCK_PI_PRIVATE: u32 = FUTEX_LOCK_PI | FUTEX_PRIVATE_FLAG;
pub const FUTEX_LOCK_PI2_PRIVATE: u32 = FUTEX_LOCK_PI2 | FUTEX_PRIVATE_FLAG;
pub const FUTEX_UNLOCK_PI_PRIVATE: u32 = FUTEX_UNLOCK_PI | FUTEX_PRIVATE_FLAG;
pub const FUTEX_TRYLOCK_PI_PRIVATE: u32 = FUTEX_TRYLOCK_PI | FUTEX_PRIVATE_FLAG;
pub const FUTEX_WAIT_BITSET_PRIVATE: u32 = FUTEX_WAIT_BITSET | FUTEX_PRIVATE_FLAG;
pub const FUTEX_WAKE_BITSET_PRIVATE: u32 = FUTEX_WAKE_BITSET | FUTEX_PRIVATE_FLAG;
pub const FUTEX_WAIT_REQUEUE_PI_PRIVATE: u32 = FUTEX_WAIT_REQUEUE_PI | FUTEX_PRIVATE_FLAG;
pub const FUTEX_CMP_REQUEUE_PI_PRIVATE: u32 = FUTEX_CMP_REQUEUE_PI | FUTEX_PRIVATE_FLAG;

pub const FUTEX_OP_SET: u32 = 0;
pub const FUTEX_OP_ADD: u32 = 1;
pub const FUTEX_OP_OR: u32 = 2;
pub const FUTEX_OP_ANDN: u32 = 3;
pub const FUTEX_OP_XOR: u32 = 4;
pub const FUTEX_OP_OPARG_SHIFT: u32 = 8;
pub const FUTEX_OP_CMP_EQ: u32 = 0;
pub const FUTEX_OP_CMP_NE: u32 = 1;
pub const FUTEX_OP_CMP_LT: u32 = 2;
pub const FUTEX_OP_CMP_LE: u32 = 3;
pub const FUTEX_OP_CMP_GT: u32 = 4;
pub const FUTEX_OP_CMP_GE: u32 = 5;

pub const FUTEX2_SIZE_U8: u32 = 0x00;
pub const FUTEX2_SIZE_U16: u32 = 0x01;
pub const FUTEX2_SIZE_U32: u32 = 0x02;
pub const FUTEX2_SIZE_U64: u32 = 0x03;
pub const FUTEX2_NUMA: u32 = 0x04;
pub const FUTEX2_SIZE_MASK: u32 = 0x03;
pub const FUTEX_WAITV_MAX: usize = 128;

#[inline]
pub const fn arm64_futex_op_to_x86(op: u32) -> u32 {
    op
}

/// Decode the packed `val3` argument of FUTEX_WAKE_OP into
/// (op, oparg, cmp, cmparg), matching futex(2).
#[inline]
pub const fn futex_wake_op_decode(val3: u32) -> (u8, i32, u8, i32) {
    let op = ((val3 >> 28) & 0xf) as u8;
    let cmp = ((val3 >> 24) & 0xf) as u8;
    let oparg = (val3 & 0xfff) as i32;
    let cmparg = ((val3 >> 12) & 0xfff) as i32;
    (op, oparg, cmp, cmparg)
}

// ---------------------------------------------------------------------------
// prctl
// ---------------------------------------------------------------------------

pub const PR_SET_PDEATHSIG: i32 = 1;
pub const PR_GET_PDEATHSIG: i32 = 2;
pub const PR_GET_DUMPABLE: i32 = 3;
pub const PR_SET_DUMPABLE: i32 = 4;
pub const PR_GET_KEEPCAPS: i32 = 7;
pub const PR_SET_KEEPCAPS: i32 = 8;
pub const PR_SET_NAME: i32 = 15;
pub const PR_GET_NAME: i32 = 16;
pub const PR_GET_SECCOMP: i32 = 21;
pub const PR_SET_SECCOMP: i32 = 22;
pub const PR_CAPBSET_READ: i32 = 23;
pub const PR_CAPBSET_DROP: i32 = 24;
pub const PR_GET_SECUREBITS: i32 = 27;
pub const PR_SET_SECUREBITS: i32 = 28;
pub const PR_SET_TIMERSLACK: i32 = 29;
pub const PR_GET_TIMERSLACK: i32 = 30;
pub const PR_SET_MM: i32 = 35;
pub const PR_SET_CHILD_SUBREAPER: i32 = 36;
pub const PR_GET_CHILD_SUBREAPER: i32 = 37;
pub const PR_SET_NO_NEW_PRIVS: i32 = 38;
pub const PR_GET_NO_NEW_PRIVS: i32 = 39;
pub const PR_GET_TID_ADDRESS: i32 = 40;
pub const PR_SET_THP_DISABLE: i32 = 41;
pub const PR_GET_THP_DISABLE: i32 = 42;
pub const PR_SET_FP_MODE: i32 = 45;
pub const PR_GET_FP_MODE: i32 = 46;
pub const PR_CAP_AMBIENT: i32 = 47;
pub const PR_SVE_SET_VL: i32 = 50;
pub const PR_SVE_GET_VL: i32 = 51;
pub const PR_GET_SPECULATION_CTRL: i32 = 52;
pub const PR_SET_SPECULATION_CTRL: i32 = 53;
pub const PR_PAC_RESET_KEYS: i32 = 54;
pub const PR_SET_TAGGED_ADDR_CTRL: i32 = 55;
pub const PR_GET_TAGGED_ADDR_CTRL: i32 = 56;
pub const PR_SET_IO_FLUSHER: i32 = 57;
pub const PR_GET_IO_FLUSHER: i32 = 58;
pub const PR_SET_SYSCALL_USER_DISPATCH: i32 = 59;
pub const PR_PAC_SET_ENABLED_KEYS: i32 = 60;
pub const PR_PAC_GET_ENABLED_KEYS: i32 = 61;
pub const PR_SCHED_CORE: i32 = 62;
pub const PR_SME_SET_VL: i32 = 63;
pub const PR_SME_GET_VL: i32 = 64;
pub const PR_SET_MDWE: i32 = 65;
pub const PR_GET_MDWE: i32 = 66;
pub const PR_SET_MEMORY_MERGE: i32 = 67;
pub const PR_GET_MEMORY_MERGE: i32 = 68;
pub const PR_SET_VMA: i32 = 0x5356_4d41;
pub const PR_GET_AUXV: i32 = 0x4155_5856;

// arm64-only prctl options with no x86-64 kernel implementation (or whose
// semantics depend on arm64 features: SVE/SME/PAC/MTE/TBI/FP modes).
pub const ARM64_ONLY_PRCTL: &[i32] = &[
    PR_SET_FP_MODE,
    PR_GET_FP_MODE,
    PR_SVE_SET_VL,
    PR_SVE_GET_VL,
    PR_PAC_RESET_KEYS,
    PR_SET_TAGGED_ADDR_CTRL,
    PR_GET_TAGGED_ADDR_CTRL,
    PR_PAC_SET_ENABLED_KEYS,
    PR_PAC_GET_ENABLED_KEYS,
    PR_SME_SET_VL,
    PR_SME_GET_VL,
];

/// True when the option exists only because of an arm64 architectural feature.
/// The dispatcher returns -EINVAL for these (what an x86-64 kernel returns for
/// an unknown prctl option).
#[inline]
pub const fn prctl_is_arm64_only(option: i32) -> bool {
    let mut i = 0;
    while i < ARM64_ONLY_PRCTL.len() {
        if ARM64_ONLY_PRCTL[i] == option {
            return true;
        }
        i += 1;
    }
    false
}

/// All other prctl option numbers are shared with x86-64.
#[inline]
pub const fn arm64_prctl_option_to_x86(option: i32) -> i32 {
    option
}

// ---------------------------------------------------------------------------
// ioctl
// ---------------------------------------------------------------------------

pub const fn ioc(dir: u32, ty: u32, nr: u32, size: u32) -> u32 {
    (dir << 30) | (ty << 8) | nr | (size << 16)
}
pub const IOC_NONE: u32 = 0;
pub const IOC_WRITE: u32 = 1;
pub const IOC_READ: u32 = 2;
pub const fn io(ty: u32, nr: u32) -> u32 {
    ioc(IOC_NONE, ty, nr, 0)
}
pub const fn ior(ty: u32, nr: u32, size: u32) -> u32 {
    ioc(IOC_READ, ty, nr, size)
}
pub const fn iow(ty: u32, nr: u32, size: u32) -> u32 {
    ioc(IOC_WRITE, ty, nr, size)
}
pub const fn iowr(ty: u32, nr: u32, size: u32) -> u32 {
    ioc(IOC_READ | IOC_WRITE, ty, nr, size)
}

// Common ioctl numbers. Both arm64 and x86-64 include asm-generic/ioctls.h,
// and every 64-bit struct embedded in an ioctl request has the same size on
// both ABIs, so the mapping is the identity. The table is kept so a mismatch
// can be added (and tested) in one place.
pub const TCGETS: u32 = 0x5401;
pub const TCSETS: u32 = 0x5402;
pub const TCSETSW: u32 = 0x5403;
pub const TCSETSF: u32 = 0x5404;
pub const TCSBRK: u32 = 0x5409;
pub const TCXONC: u32 = 0x540a;
pub const TCFLSH: u32 = 0x540b;
pub const TIOCEXCL: u32 = 0x540c;
pub const TIOCNXCL: u32 = 0x540d;
pub const TIOCSCTTY: u32 = 0x540e;
pub const TIOCGPGRP: u32 = 0x540f;
pub const TIOCSPGRP: u32 = 0x5410;
pub const TIOCOUTQ: u32 = 0x5411;
pub const TIOCSTI: u32 = 0x5412;
pub const TIOCGWINSZ: u32 = 0x5413;
pub const TIOCSWINSZ: u32 = 0x5414;
pub const TIOCMGET: u32 = 0x5415;
pub const TIOCMBIS: u32 = 0x5416;
pub const TIOCMBIC: u32 = 0x5417;
pub const TIOCMSET: u32 = 0x5418;
pub const FIONREAD: u32 = 0x541b;
pub const TIOCINQ: u32 = 0x541b;
pub const TIOCLINUX: u32 = 0x541c;
pub const TIOCCONS: u32 = 0x541d;
pub const TIOCGSERIAL: u32 = 0x541e;
pub const TIOCSSERIAL: u32 = 0x541f;
pub const TIOCPKT: u32 = 0x5420;
pub const FIONBIO: u32 = 0x5421;
pub const TIOCNOTTY: u32 = 0x5422;
pub const TIOCSETD: u32 = 0x5423;
pub const TIOCGETD: u32 = 0x5424;
pub const TIOCGSID: u32 = 0x5429;
pub const TIOCGPTN: u32 = 0x8004_5430;
pub const TIOCSPTLCK: u32 = 0x4004_5431;
pub const TIOCGDEV: u32 = 0x8004_5432;
pub const TIOCSIG: u32 = 0x4004_5436;
pub const TIOCGPTPEER: u32 = 0x5441;
pub const FIONCLEX: u32 = 0x5450;
pub const FIOCLEX: u32 = 0x5451;
pub const FIOASYNC: u32 = 0x5452;
pub const FIOQSIZE: u32 = 0x5460;
pub const SIOCGIFCONF: u32 = 0x8912;
pub const SIOCGIFFLAGS: u32 = 0x8913;
pub const SIOCSIFFLAGS: u32 = 0x8914;
pub const SIOCGIFADDR: u32 = 0x8915;
pub const SIOCSIFADDR: u32 = 0x8916;
pub const SIOCGIFNETMASK: u32 = 0x891b;
pub const SIOCGIFMTU: u32 = 0x8921;
pub const SIOCGSTAMP: u32 = 0x8008_8906;
pub const SIOCGSTAMPNS: u32 = 0x8010_8907;

// Common Android ioctls (64-bit binder/ashmem layouts are identical on
// arm64 and x86-64, so the request numbers match).
pub const BINDER_WRITE_READ: u32 = iowr(b'b' as u32, 1, 48);
pub const BINDER_SET_MAX_THREADS: u32 = iow(b'b' as u32, 5, 4);
pub const BINDER_SET_CONTEXT_MGR: u32 = iow(b'b' as u32, 7, 4);
pub const BINDER_THREAD_EXIT: u32 = iow(b'b' as u32, 8, 4);
pub const BINDER_VERSION: u32 = iowr(b'b' as u32, 9, 4);
pub const ASHMEM_SET_NAME: u32 = iow(b'a' as u32, 1, 256);
pub const ASHMEM_SET_SIZE: u32 = iow(b'a' as u32, 3, 8);
pub const ASHMEM_GET_SIZE: u32 = io(b'a' as u32, 4);
pub const ASHMEM_SET_PROT_MASK: u32 = iow(b'a' as u32, 5, 8);
pub const ASHMEM_GET_PROT_MASK: u32 = io(b'a' as u32, 6);
pub const ASHMEM_PIN: u32 = iow(b'a' as u32, 7, 8);
pub const ASHMEM_UNPIN: u32 = iow(b'a' as u32, 8, 8);
pub const ASHMEM_GET_PIN_STATUS: u32 = io(b'a' as u32, 9);
pub const ASHMEM_PURGE_ALL_CACHES: u32 = io(b'a' as u32, 10);

#[derive(Clone, Copy, Debug)]
pub struct IoctlEntry {
    pub name: &'static str,
    pub nr: u32,
}

pub const IOCTL_TABLE: &[IoctlEntry] = &[
    IoctlEntry { name: "TCGETS", nr: TCGETS },
    IoctlEntry { name: "TCSETS", nr: TCSETS },
    IoctlEntry { name: "TCSETSW", nr: TCSETSW },
    IoctlEntry { name: "TCSETSF", nr: TCSETSF },
    IoctlEntry { name: "TCSBRK", nr: TCSBRK },
    IoctlEntry { name: "TCXONC", nr: TCXONC },
    IoctlEntry { name: "TCFLSH", nr: TCFLSH },
    IoctlEntry { name: "TIOCSCTTY", nr: TIOCSCTTY },
    IoctlEntry { name: "TIOCGPGRP", nr: TIOCGPGRP },
    IoctlEntry { name: "TIOCSPGRP", nr: TIOCSPGRP },
    IoctlEntry { name: "TIOCOUTQ", nr: TIOCOUTQ },
    IoctlEntry { name: "TIOCGWINSZ", nr: TIOCGWINSZ },
    IoctlEntry { name: "TIOCSWINSZ", nr: TIOCSWINSZ },
    IoctlEntry { name: "TIOCMGET", nr: TIOCMGET },
    IoctlEntry { name: "FIONREAD", nr: FIONREAD },
    IoctlEntry { name: "FIONBIO", nr: FIONBIO },
    IoctlEntry { name: "TIOCGPTN", nr: TIOCGPTN },
    IoctlEntry { name: "TIOCSPTLCK", nr: TIOCSPTLCK },
    IoctlEntry { name: "TIOCGDEV", nr: TIOCGDEV },
    IoctlEntry { name: "TIOCGPTPEER", nr: TIOCGPTPEER },
    IoctlEntry { name: "FIOQSIZE", nr: FIOQSIZE },
    IoctlEntry { name: "SIOCGIFCONF", nr: SIOCGIFCONF },
    IoctlEntry { name: "SIOCGIFADDR", nr: SIOCGIFADDR },
    IoctlEntry { name: "SIOCGIFMTU", nr: SIOCGIFMTU },
    IoctlEntry { name: "SIOCGSTAMP", nr: SIOCGSTAMP },
    IoctlEntry { name: "SIOCGSTAMPNS", nr: SIOCGSTAMPNS },
    IoctlEntry { name: "BINDER_WRITE_READ", nr: BINDER_WRITE_READ },
    IoctlEntry { name: "BINDER_SET_MAX_THREADS", nr: BINDER_SET_MAX_THREADS },
    IoctlEntry { name: "BINDER_VERSION", nr: BINDER_VERSION },
    IoctlEntry { name: "ASHMEM_SET_NAME", nr: ASHMEM_SET_NAME },
    IoctlEntry { name: "ASHMEM_SET_SIZE", nr: ASHMEM_SET_SIZE },
    IoctlEntry { name: "ASHMEM_GET_SIZE", nr: ASHMEM_GET_SIZE },
    IoctlEntry { name: "ASHMEM_PIN", nr: ASHMEM_PIN },
    IoctlEntry { name: "ASHMEM_UNPIN", nr: ASHMEM_UNPIN },
];

/// Translate an ioctl request number from arm64 to x86-64. Both ABIs use the
/// same asm-generic ioctl encoding (14-bit size field, 8-bit type/nr).
#[inline]
pub const fn arm64_ioctl_to_x86(cmd: u32) -> u32 {
    cmd
}

#[inline]
pub const fn x86_ioctl_to_arm64(cmd: u32) -> u32 {
    cmd
}

// ---------------------------------------------------------------------------
// epoll / eventfd / timerfd / signalfd / inotify / memfd
// ---------------------------------------------------------------------------

pub const EPOLL_CTL_ADD: i32 = 1;
pub const EPOLL_CTL_DEL: i32 = 2;
pub const EPOLL_CTL_MOD: i32 = 3;

pub const EPOLLIN: u32 = 0x0000_0001;
pub const EPOLLPRI: u32 = 0x0000_0002;
pub const EPOLLOUT: u32 = 0x0000_0004;
pub const EPOLLERR: u32 = 0x0000_0008;
pub const EPOLLHUP: u32 = 0x0000_0010;
pub const EPOLLNVAL: u32 = 0x0000_0020;
pub const EPOLLRDNORM: u32 = 0x0000_0040;
pub const EPOLLRDBAND: u32 = 0x0000_0080;
pub const EPOLLWRNORM: u32 = 0x0000_0100;
pub const EPOLLWRBAND: u32 = 0x0000_0200;
pub const EPOLLMSG: u32 = 0x0000_0400;
pub const EPOLLRDHUP: u32 = 0x0000_2000;
pub const EPOLLEXCLUSIVE: u32 = 1 << 28;
pub const EPOLLWAKEUP: u32 = 1 << 29;
pub const EPOLLONESHOT: u32 = 1 << 30;
pub const EPOLLET: u32 = 1 << 31;
pub const EPOLL_CLOEXEC: u32 = O_CLOEXEC;

pub const EFD_SEMAPHORE: u32 = 1;
pub const EFD_CLOEXEC: u32 = O_CLOEXEC;
pub const EFD_NONBLOCK: u32 = O_NONBLOCK;

pub const TFD_CLOEXEC: u32 = O_CLOEXEC;
pub const TFD_NONBLOCK: u32 = O_NONBLOCK;

pub const SFD_CLOEXEC: u32 = O_CLOEXEC;
pub const SFD_NONBLOCK: u32 = O_NONBLOCK;

pub const IN_CLOEXEC: u32 = O_CLOEXEC;
pub const IN_NONBLOCK: u32 = O_NONBLOCK;
pub const IN_ACCESS: u32 = 0x0000_0001;
pub const IN_MODIFY: u32 = 0x0000_0002;
pub const IN_ATTRIB: u32 = 0x0000_0004;
pub const IN_CLOSE_WRITE: u32 = 0x0000_0008;
pub const IN_CLOSE_NOWRITE: u32 = 0x0000_0010;
pub const IN_OPEN: u32 = 0x0000_0020;
pub const IN_MOVED_FROM: u32 = 0x0000_0040;
pub const IN_MOVED_TO: u32 = 0x0000_0080;
pub const IN_CREATE: u32 = 0x0000_0100;
pub const IN_DELETE: u32 = 0x0000_0200;
pub const IN_DELETE_SELF: u32 = 0x0000_0400;
pub const IN_MOVE_SELF: u32 = 0x0000_0800;
pub const IN_UNMOUNT: u32 = 0x0000_2000;
pub const IN_Q_OVERFLOW: u32 = 0x0000_4000;
pub const IN_IGNORED: u32 = 0x0000_8000;
pub const IN_ONLYDIR: u32 = 0x0100_0000;
pub const IN_DONT_FOLLOW: u32 = 0x0200_0000;
pub const IN_EXCL_UNLINK: u32 = 0x0400_0000;
pub const IN_MASK_CREATE: u32 = 0x1000_0000;
pub const IN_MASK_ADD: u32 = 0x2000_0000;
pub const IN_ISDIR: u32 = 0x4000_0000;
pub const IN_ONESHOT: u32 = 0x8000_0000;

pub const MFD_CLOEXEC: u32 = 0x0001;
pub const MFD_ALLOW_SEALING: u32 = 0x0002;
pub const MFD_HUGETLB: u32 = 0x0004;
pub const MFD_HUGE_SHIFT: u32 = 26;
pub const MFD_HUGE_MASK: u32 = 0x3f;

pub const EPOLL_EVENT_ARM64_SIZE: usize = 16;
pub const EPOLL_EVENT_X86_SIZE: usize = 12;

// ---------------------------------------------------------------------------
// rseq / openat2 / statx
// ---------------------------------------------------------------------------

pub const RSEQ_FLAG_UNREGISTER: u32 = 1;
pub const RSEQ_CS_FLAG_NO_RESTART_ON_PREEMPT: u32 = 1;
pub const RSEQ_CS_FLAG_NO_RESTART_ON_SIGNAL: u32 = 2;
pub const RSEQ_CS_FLAG_NO_RESTART_ON_MIGRATE: u32 = 4;

pub const RESOLVE_NO_XDEV: u64 = 0x01;
pub const RESOLVE_NO_MAGICLINKS: u64 = 0x02;
pub const RESOLVE_NO_SYMLINKS: u64 = 0x04;
pub const RESOLVE_BENEATH: u64 = 0x08;
pub const RESOLVE_IN_ROOT: u64 = 0x10;
pub const RESOLVE_CACHED: u64 = 0x20;

pub const STATX_TYPE: u32 = 0x0000_0001;
pub const STATX_MODE: u32 = 0x0000_0002;
pub const STATX_NLINK: u32 = 0x0000_0004;
pub const STATX_UID: u32 = 0x0000_0008;
pub const STATX_GID: u32 = 0x0000_0010;
pub const STATX_ATIME: u32 = 0x0000_0020;
pub const STATX_MTIME: u32 = 0x0000_0040;
pub const STATX_CTIME: u32 = 0x0000_0080;
pub const STATX_INO: u32 = 0x0000_0100;
pub const STATX_SIZE: u32 = 0x0000_0200;
pub const STATX_BLOCKS: u32 = 0x0000_0400;
pub const STATX_BASIC_STATS: u32 = 0x0000_07ff;
pub const STATX_BTIME: u32 = 0x0000_0800;
pub const STATX_MNT_ID: u32 = 0x0000_1000;
pub const STATX_DIOALIGN: u32 = 0x0000_2000;

// ---------------------------------------------------------------------------
// resource limits
// ---------------------------------------------------------------------------

pub const RLIMIT_CPU: i32 = 0;
pub const RLIMIT_FSIZE: i32 = 1;
pub const RLIMIT_DATA: i32 = 2;
pub const RLIMIT_STACK: i32 = 3;
pub const RLIMIT_CORE: i32 = 4;
pub const RLIMIT_RSS: i32 = 5;
pub const RLIMIT_NPROC: i32 = 6;
pub const RLIMIT_NOFILE: i32 = 7;
pub const RLIMIT_MEMLOCK: i32 = 8;
pub const RLIMIT_AS: i32 = 9;
pub const RLIMIT_LOCKS: i32 = 10;
pub const RLIMIT_SIGPENDING: i32 = 11;
pub const RLIMIT_MSGQUEUE: i32 = 12;
pub const RLIMIT_NICE: i32 = 13;
pub const RLIMIT_RTPRIO: i32 = 14;
pub const RLIMIT_RTTIME: i32 = 15;
pub const RLIM_NLIMITS: i32 = 16;
pub const RLIM_INFINITY: u64 = u64::MAX;

pub const RUSAGE_SELF: i32 = 0;
pub const RUSAGE_CHILDREN: i32 = -1;
pub const RUSAGE_THREAD: i32 = 1;

// ---------------------------------------------------------------------------
// misc constants that are part of the syscall ABI
// ---------------------------------------------------------------------------

pub const WNOHANG: i32 = 0x0000_0001;
pub const WUNTRACED: i32 = 0x0000_0002;
pub const WSTOPPED: i32 = WUNTRACED;
pub const WEXITED: i32 = 0x0000_0004;
pub const WCONTINUED: i32 = 0x0000_0008;
pub const WNOWAIT: i32 = 0x0100_0000;

pub const P_PID: i32 = 1;
pub const P_PPID: i32 = 2;
pub const P_PGID: i32 = 3;
pub const P_SID: i32 = 4;
pub const P_CID: i32 = 5;
pub const P_UID: i32 = 6;
pub const P_GID: i32 = 7;
pub const P_ALL: i32 = 0;
