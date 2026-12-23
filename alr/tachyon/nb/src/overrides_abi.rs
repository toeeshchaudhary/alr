//! Bionic arm64 ABI replacements for guest libc imports.
//!
//! `lookup(name)` returns the address of an `extern "C"` SysV function that
//! implements the arm64/Bionic ABI semantics of `name` on top of the host
//! x86-64 kernel (through `tachyon_sys::translate_and_call`) or a host libc
//! function resolved with `dlsym`.
//!
//! Most wrappers convert the raw kernel result (`-errno` in `[-4095, -1]`) to
//! the libc convention (`-1` with `errno` set). Guest access to `errno`
//! resolves `__errno` / `__errno_location` to the host libc errno location.

#![allow(clippy::missing_safety_doc)]

use std::ffi::{c_char, c_int, c_void};
use std::ptr;

use tachyon_sys::errno::*;
use tachyon_sys::flags::*;
use tachyon_sys::signal::*;
use tachyon_sys::structs::*;

// ---------------------------------------------------------------------------
// arm64 syscall numbers used below (asm-generic table, see tachyon-sys)
// ---------------------------------------------------------------------------

const NR_MMAP: u64 = 222;
const NR_MPROTECT: u64 = 226;
const NR_PKEY_MPROTECT: u64 = 288;
const NR_MUNMAP: u64 = 215;
const NR_OPENAT: u64 = 56;
const NR_FSTAT: u64 = 80;
const NR_NEWFSTATAT: u64 = 79;
const NR_STATX: u64 = 291;
const NR_STATFS: u64 = 43;
const NR_FSTATFS: u64 = 44;
const NR_FCNTL: u64 = 25;
const NR_IOCTL: u64 = 29;
const NR_GETDENTS64: u64 = 61;
const NR_EPOLL_CREATE1: u64 = 20;
const NR_EPOLL_CTL: u64 = 21;
const NR_EPOLL_PWAIT: u64 = 22;
const NR_EPOLL_PWAIT2: u64 = 441;
const NR_PIPE2: u64 = 59;
const NR_EVENTFD2: u64 = 19;
const NR_TIMERFD_CREATE: u64 = 85;
const NR_TIMERFD_SETTIME: u64 = 86;
const NR_TIMERFD_GETTIME: u64 = 87;
const NR_INOTIFY_INIT1: u64 = 26;
const NR_INOTIFY_ADD_WATCH: u64 = 27;
const NR_INOTIFY_RM_WATCH: u64 = 28;
const NR_PPOLL: u64 = 73;
const NR_PSELECT6: u64 = 72;
const NR_RT_SIGACTION: u64 = 134;
const NR_SIGALTSTACK: u64 = 132;
const NR_UNAME: u64 = 160;
const NR_SYSINFO: u64 = 179;
const NR_GETRLIMIT: u64 = 163;
const NR_SETRLIMIT: u64 = 164;
const NR_PRLIMIT64: u64 = 261;
const NR_PRCTL: u64 = 167;
const NR_SOCKET: u64 = 198;
const NR_SOCKETPAIR: u64 = 199;
const NR_SETSOCKOPT: u64 = 208;
const NR_GETSOCKOPT: u64 = 209;
const NR_SENDMSG: u64 = 211;
const NR_RECVMSG: u64 = 212;
const NR_READ: u64 = 63;
const NR_WRITE: u64 = 64;
const NR_OPENAT2: u64 = 437;

// x86-64 syscall numbers used directly where arm64 has no equivalent syscall.
const X86_NR_POLL: usize = 7;

// ---------------------------------------------------------------------------
// host errno and dynamic symbol access
// ---------------------------------------------------------------------------

extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

type ErrnoFn = unsafe extern "C" fn() -> *mut i32;

fn host_errno_fn() -> Option<ErrnoFn> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CACHE: AtomicUsize = AtomicUsize::new(usize::MAX);
    let v = CACHE.load(Ordering::Relaxed);
    if v != usize::MAX {
        if v == 0 {
            return None;
        }
        return Some(unsafe { std::mem::transmute::<usize, ErrnoFn>(v) });
    }
    let mut p = unsafe {
        dlsym(
            ptr::null_mut(),
            b"__errno_location\0".as_ptr() as *const c_char,
        )
    };
    if p.is_null() {
        p = unsafe { dlsym(ptr::null_mut(), b"__errno\0".as_ptr() as *const c_char) };
    }
    let val = p as usize;
    CACHE.store(val, Ordering::Relaxed);
    if val == 0 {
        None
    } else {
        Some(unsafe { std::mem::transmute::<usize, ErrnoFn>(val) })
    }
}

pub(crate) fn prepare_thread() {
    FALLBACK_ERRNO.with(|_| ());
}

thread_local! {
    static FALLBACK_ERRNO: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

/// Pointer to the errno cell the guest sees. This is the host libc errno when
/// available (glibc `__errno_location`, Bionic `__errno`), else a thread-local
/// fallback.
fn errno_ptr() -> *mut i32 {
    if let Some(f) = host_errno_fn() {
        unsafe { f() }
    } else {
        FALLBACK_ERRNO.with(|c| c.as_ptr())
    }
}

#[inline]
unsafe fn set_errno(e: i32) {
    if let Some(f) = host_errno_fn() {
        *f() = e;
    } else {
        FALLBACK_ERRNO.with(|c| c.set(e));
    }
}

#[inline]
fn raw_is_error(r: isize) -> bool {
    r < 0 && r >= -4095
}

#[inline]
unsafe fn finish_i64(r: isize) -> i64 {
    if raw_is_error(r) {
        set_errno((-r) as i32);
        -1
    } else {
        r as i64
    }
}

#[inline]
unsafe fn finish_isize(r: isize) -> isize {
    finish_i64(r) as isize
}

#[inline]
unsafe fn finish_int(r: isize) -> i32 {
    finish_i64(r) as i32
}

// ---------------------------------------------------------------------------
// libc errno access
// ---------------------------------------------------------------------------

/// fork, and vfork too: the child of a real vfork runs on its parent's memory, the translator's own stack
/// included. POSIX lets vfork be fork.
pub unsafe extern "C" fn abi_fork() -> i32 {
    let pid = tachyon_core::jit::fork();
    if pid < 0 {
        set_errno(EAGAIN);
    }
    pid
}

/// libc `syscall(number, ...)` called with an ARM64 syscall number: translate it to the host
/// kernel's (futex, clone, openat, ... all differ between arm64 and x86-64) and run it.
pub unsafe extern "C" fn abi_syscall(nr: i64, a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64) -> i64 {
    // a5 arrives as the first SysV stack word (guest x6).
    // mmap, mprotect, munmap, mremap over translated code.
    if matches!(nr, 215 | 216 | 222 | 226 | 288) {
        tachyon_core::jit::invalidate_code_range(a0, a1);
    }
    if nr == 135 {
        return finish_i64(tachyon_core::syscalls::sigprocmask([a0, a1, a2, a3, a4, a5]) as _);
    }
    let r = tachyon_core::guestmem::syscall(nr as u64, [a0, a1, a2, a3, a4, a5]) as _;
    finish_i64(r)
}

use tachyon_sys::AARCH64_HWCAP as TACHYON_AARCH64_HWCAP;

/// `getauxval`: the host's AT_HWCAP/AT_HWCAP2/AT_PLATFORM describe an x86-64 CPU, and ARM64 libraries
/// (libyuv, BoringSSL, zstd, ffmpeg, Rust's std_detect, ...) would read those bits as ARM features and
/// pick code Tachyon does not run. Report the ARM64 view; everything else (page size, random, ...) is
/// the host's.
pub unsafe extern "C" fn abi_getauxval(kind: u64) -> u64 {
    const AT_PLATFORM: u64 = 15;
    const AT_HWCAP: u64 = 16;
    const AT_HWCAP2: u64 = 26;
    extern "C" {
        fn getauxval(kind: u64) -> u64;
    }
    match kind {
        AT_HWCAP => TACHYON_AARCH64_HWCAP,
        AT_HWCAP2 => 0,
        AT_PLATFORM => b"aarch64\0".as_ptr() as u64,
        _ => getauxval(kind),
    }
}

pub unsafe extern "C" fn abi_errno() -> *mut i32 {
    errno_ptr()
}

pub unsafe extern "C" fn abi_errno_location() -> *mut i32 {
    errno_ptr()
}

// ---------------------------------------------------------------------------
// stat / lstat / fstat / fstatat / statx
// ---------------------------------------------------------------------------

const AT_FDCWD_U64: u64 = -100i64 as u64;

pub unsafe extern "C" fn abi_stat(path: *const c_char, buf: *mut c_void) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_NEWFSTATAT,
        [AT_FDCWD_U64, path as u64, buf as u64, 0, 0, 0],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_lstat(path: *const c_char, buf: *mut c_void) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_NEWFSTATAT,
        [
            AT_FDCWD_U64,
            path as u64,
            buf as u64,
            AT_SYMLINK_NOFOLLOW as u64,
            0,
            0,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_fstat(fd: c_int, buf: *mut c_void) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_FSTAT,
        [fd as i64 as u64, buf as u64, 0, 0, 0, 0],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_fstatat(
    dirfd: c_int,
    path: *const c_char,
    buf: *mut c_void,
    flags: c_int,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_NEWFSTATAT,
        [
            dirfd as i64 as u64,
            path as u64,
            buf as u64,
            flags as u32 as u64,
            0,
            0,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_statx(
    dirfd: c_int,
    path: *const c_char,
    flags: c_int,
    mask: u32,
    buf: *mut c_void,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_STATX,
        [
            dirfd as i64 as u64,
            path as u64,
            flags as u32 as u64,
            mask as u64,
            buf as u64,
            0,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_statfs(path: *const c_char, buf: *mut c_void) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_STATFS,
        [path as u64, buf as u64, 0, 0, 0, 0],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_fstatfs(fd: c_int, buf: *mut c_void) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_FSTATFS,
        [fd as i64 as u64, buf as u64, 0, 0, 0, 0],
    );
    finish_int(r)
}

// ---------------------------------------------------------------------------
// open / openat / openat2 / creat / fcntl
// ---------------------------------------------------------------------------

pub unsafe extern "C" fn abi_open(
    path: *const c_char,
    flags: c_int,
    mode: u32,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_OPENAT,
        [
            AT_FDCWD_U64,
            path as u64,
            flags as u32 as u64,
            mode as u32 as u64,
            0,
            0,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_open_2(path: *const c_char, flags: c_int) -> c_int {
    abi_open(path, flags, 0)
}

pub unsafe extern "C" fn abi_openat(
    dirfd: c_int,
    path: *const c_char,
    flags: c_int,
    mode: u32,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_OPENAT,
        [
            dirfd as i64 as u64,
            path as u64,
            flags as u32 as u64,
            mode as u32 as u64,
            0,
            0,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_openat_2(
    dirfd: c_int,
    path: *const c_char,
    flags: c_int,
) -> c_int {
    abi_openat(dirfd, path, flags, 0)
}

pub unsafe extern "C" fn abi_openat2(
    dirfd: c_int,
    path: *const c_char,
    how: *const OpenHow,
    size: usize,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_OPENAT2,
        [
            dirfd as i64 as u64,
            path as u64,
            how as u64,
            size as u64,
            0,
            0,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_creat(path: *const c_char, mode: u32) -> c_int {
    let flags = (O_CREAT | O_WRONLY | O_TRUNC) as c_int;
    abi_open(path, flags, mode)
}

pub unsafe extern "C" fn abi_fcntl(fd: c_int, cmd: c_int, arg: u64) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_FCNTL,
        [
            fd as i64 as u64,
            cmd as u32 as u64,
            arg,
            0,
            0,
            0,
        ],
    );
    finish_int(r)
}

// ---------------------------------------------------------------------------
// mmap / mprotect / munmap / pkey_mprotect
// ---------------------------------------------------------------------------

pub unsafe extern "C" fn abi_mmap(
    addr: *mut c_void,
    len: usize,
    prot: c_int,
    flags: c_int,
    fd: c_int,
    offset: i64,
) -> *mut c_void {
    if flags & 0x10 != 0 && !addr.is_null() {
        // MAP_FIXED over possibly translated guest code.
        tachyon_core::jit::invalidate_code_range(addr as u64, len as u64);
    }
    if len >= 1 << 30 {
        crate::trace(&format!("[mmap] {len:#x} bytes prot {prot:#x} flags {flags:#x} from {}", crate::diag::guest_backtrace()));
    }
    let r = tachyon_core::guestmem::syscall(
        NR_MMAP as u64,
        [
            addr as u64,
            len as u64,
            prot as u32 as u64,
            flags as u32 as u64,
            fd as i64 as u64,
            offset as u64,
        ],
    );
    if raw_is_error(r) {
        set_errno((-r) as i32);
        usize::MAX as *mut c_void
    } else {
        r as usize as *mut c_void
    }
}

pub unsafe extern "C" fn abi_mprotect(
    addr: *mut c_void,
    len: usize,
    prot: c_int,
) -> c_int {
    tachyon_core::jit::invalidate_code_range(addr as u64, len as u64);
    let r = tachyon_core::guestmem::syscall(
        NR_MPROTECT as u64,
        [addr as u64, len as u64, prot as u32 as u64, 0, 0, 0],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_pkey_mprotect(
    addr: *mut c_void,
    len: usize,
    prot: c_int,
    pkey: c_int,
) -> c_int {
    tachyon_core::jit::invalidate_code_range(addr as u64, len as u64);
    let r = tachyon_core::guestmem::syscall(
        NR_PKEY_MPROTECT as u64,
        [
            addr as u64,
            len as u64,
            prot as u32 as u64,
            pkey as u32 as u64,
            0,
            0,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_munmap(addr: *mut c_void, len: usize) -> c_int {
    tachyon_core::jit::invalidate_code_range(addr as u64, len as u64);
    let r = tachyon_core::guestmem::syscall(
        NR_MUNMAP as u64,
        [addr as u64, len as u64, 0, 0, 0, 0],
    );
    finish_int(r)
}

// ---------------------------------------------------------------------------
// epoll
// ---------------------------------------------------------------------------

pub unsafe extern "C" fn abi_epoll_create1(flags: c_int) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_EPOLL_CREATE1,
        [flags as u32 as u64, 0, 0, 0, 0, 0],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_epoll_create(size: c_int) -> c_int {
    if size <= 0 {
        set_errno(EINVAL);
        return -1;
    }
    abi_epoll_create1(0)
}

pub unsafe extern "C" fn abi_epoll_ctl(
    epfd: c_int,
    op: c_int,
    fd: c_int,
    event: *const EpollEventArm64,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_EPOLL_CTL,
        [
            epfd as i64 as u64,
            op as u32 as u64,
            fd as i64 as u64,
            event as u64,
            0,
            0,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_epoll_wait(
    epfd: c_int,
    events: *mut EpollEventArm64,
    maxevents: c_int,
    timeout: c_int,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_EPOLL_PWAIT,
        [
            epfd as i64 as u64,
            events as u64,
            maxevents as u32 as u64,
            timeout as i64 as u64,
            0,
            8,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_epoll_pwait(
    epfd: c_int,
    events: *mut EpollEventArm64,
    maxevents: c_int,
    timeout: c_int,
    sigmask: *const u64,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_EPOLL_PWAIT,
        [
            epfd as i64 as u64,
            events as u64,
            maxevents as u32 as u64,
            timeout as i64 as u64,
            sigmask as u64,
            8,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_epoll_pwait2(
    epfd: c_int,
    events: *mut EpollEventArm64,
    maxevents: c_int,
    timeout: *const Timespec,
    sigmask: *const u64,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_EPOLL_PWAIT2,
        [
            epfd as i64 as u64,
            events as u64,
            maxevents as u32 as u64,
            timeout as u64,
            sigmask as u64,
            8,
        ],
    );
    finish_int(r)
}

// ---------------------------------------------------------------------------
// getdents64 / readdir
// ---------------------------------------------------------------------------

pub unsafe extern "C" fn abi_getdents64(
    fd: c_int,
    dirp: *mut c_void,
    count: usize,
) -> isize {
    let r = tachyon_sys::translate_and_call(
        NR_GETDENTS64,
        [
            fd as i64 as u64,
            dirp as u64,
            count as u64,
            0,
            0,
            0,
        ],
    );
    finish_isize(r)
}

/// `struct dirent` on arm64 Bionic is byte-identical to glibc x86-64's
/// (d_ino: u64, d_off: i64, d_reclen: u16, d_type: u8, d_name[256]).
/// Delegate readdir/readdir64 to the host libc so DIR* state stays consistent
/// with the host opendir/closedir.
unsafe fn host_readdir(dir: *mut c_void, sym: &'static [u8]) -> *mut c_void {
    let p = dlsym(ptr::null_mut(), sym.as_ptr() as *const c_char);
    if p.is_null() {
        set_errno(ENOSYS);
        return ptr::null_mut();
    }
    type F = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
    let f: F = std::mem::transmute(p);
    f(dir)
}

pub unsafe extern "C" fn abi_readdir(dir: *mut c_void) -> *mut c_void {
    host_readdir(dir, b"readdir\0")
}

pub unsafe extern "C" fn abi_readdir64(dir: *mut c_void) -> *mut c_void {
    host_readdir(dir, b"readdir64\0")
}

pub unsafe extern "C" fn abi_readdir_r(
    dir: *mut c_void,
    entry: *mut c_void,
    result: *mut *mut c_void,
) -> c_int {
    let p = dlsym(ptr::null_mut(), b"readdir_r\0".as_ptr() as *const c_char);
    if p.is_null() {
        return ENOSYS;
    }
    type F = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> c_int;
    let f: F = std::mem::transmute(p);
    f(dir, entry, result)
}

// ---------------------------------------------------------------------------
// ioctl / termios
// ---------------------------------------------------------------------------

pub unsafe extern "C" fn abi_ioctl(fd: c_int, request: u64, arg: u64) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_IOCTL,
        [fd as i64 as u64, request, arg, 0, 0, 0],
    );
    finish_int(r)
}

/// Bionic's `struct termios` on LP64 uses the kernel layout (NCCS=19), while
/// glibc's userspace `struct termios` on x86-64 has NCCS=32 plus speed fields.
/// Using the ioctl syscalls directly keeps the guest's 36-byte buffer intact.
pub unsafe extern "C" fn abi_tcgetattr(fd: c_int, termios_p: *mut c_void) -> c_int {
    abi_ioctl(fd, TCGETS as u64, termios_p as u64)
}

pub unsafe extern "C" fn abi_tcsetattr(
    fd: c_int,
    optional_actions: c_int,
    termios_p: *const c_void,
) -> c_int {
    let req = match optional_actions {
        0 => TCSETS,   // TCSANOW
        1 => TCSETSW,  // TCSADRAIN
        2 => TCSETSF,  // TCSAFLUSH
        _ => {
            set_errno(EINVAL);
            return -1;
        }
    };
    abi_ioctl(fd, req as u64, termios_p as u64)
}

// ---------------------------------------------------------------------------
// uname / sysinfo / rlimit
// ---------------------------------------------------------------------------

pub unsafe extern "C" fn abi_uname(buf: *mut c_void) -> c_int {
    let r = tachyon_sys::translate_and_call(NR_UNAME, [buf as u64, 0, 0, 0, 0, 0]);
    if r == 0 && !buf.is_null() {
        // struct utsname: 6 fields of 65 bytes; machine is field 4.
        let m = (buf as *mut u8).add(4 * 65);
        ptr::write_bytes(m, 0, 65);
        ptr::copy_nonoverlapping(b"aarch64".as_ptr(), m, 7);
    }
    finish_int(r)
}

pub unsafe extern "C" fn abi_sysinfo(info: *mut c_void) -> c_int {
    let r = tachyon_sys::translate_and_call(NR_SYSINFO, [info as u64, 0, 0, 0, 0, 0]);
    finish_int(r)
}

pub unsafe extern "C" fn abi_getrlimit(resource: c_int, rlim: *mut c_void) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_GETRLIMIT,
        [resource as u32 as u64, rlim as u64, 0, 0, 0, 0],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_setrlimit(resource: c_int, rlim: *const c_void) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_SETRLIMIT,
        [resource as u32 as u64, rlim as u64, 0, 0, 0, 0],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_prlimit64(
    pid: c_int,
    resource: c_int,
    new_limit: *const c_void,
    old_limit: *mut c_void,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_PRLIMIT64,
        [
            pid as i64 as u64,
            resource as u32 as u64,
            new_limit as u64,
            old_limit as u64,
            0,
            0,
        ],
    );
    finish_int(r)
}

// ---------------------------------------------------------------------------
// signals: Bionic sigset_t is u64; Bionic `struct sigaction` is
// { int sa_flags; pad; handler; sigset_t sa_mask; restorer; }
// ---------------------------------------------------------------------------

pub unsafe extern "C" fn abi_sigaction(
    sig: c_int,
    act: *const BionicSigaction,
    old: *mut BionicSigaction,
) -> c_int {
    let mut kact = SigactionArm64::default();
    let mut kold = SigactionArm64::default();
    let act_p = if act.is_null() {
        0u64
    } else {
        bionic_sigaction_to_kernel(act, &mut kact);
        &kact as *const SigactionArm64 as u64
    };
    let old_p = if old.is_null() {
        0u64
    } else {
        &mut kold as *mut SigactionArm64 as u64
    };
    let r = tachyon_sys::translate_and_call(
        NR_RT_SIGACTION,
        [sig as i64 as u64, act_p, old_p, 8, 0, 0],
    );
    if r == 0 && !old.is_null() {
        kernel_sigaction_to_bionic(&kold, old);
    }
    finish_int(r)
}

pub unsafe extern "C" fn abi_sigprocmask(
    how: c_int,
    set: *const u64,
    oldset: *mut u64,
) -> c_int {
    let r = tachyon_core::syscalls::sigprocmask([how as u32 as u64, set as u64, oldset as u64, 8, 0, 0]);
    finish_int(r)
}

pub unsafe extern "C" fn abi_pthread_sigmask(
    how: c_int,
    set: *const u64,
    oldset: *mut u64,
) -> c_int {
    let r = tachyon_core::syscalls::sigprocmask([how as u32 as u64, set as u64, oldset as u64, 8, 0, 0]);
    if raw_is_error(r) {
        (-r) as c_int
    } else {
        0
    }
}

pub unsafe extern "C" fn abi_sigaltstack(
    ss: *const StackT,
    old: *mut StackT,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_SIGALTSTACK,
        [ss as u64, old as u64, 0, 0, 0, 0],
    );
    finish_int(r)
}

unsafe fn sigset_valid(sig: c_int) -> bool {
    sig >= 1 && sig <= 64
}

pub unsafe extern "C" fn abi_sigemptyset(set: *mut u64) -> c_int {
    if set.is_null() {
        set_errno(EFAULT);
        return -1;
    }
    ptr::write_unaligned(set, 0);
    0
}

pub unsafe extern "C" fn abi_sigfillset(set: *mut u64) -> c_int {
    if set.is_null() {
        set_errno(EFAULT);
        return -1;
    }
    ptr::write_unaligned(set, u64::MAX);
    0
}

pub unsafe extern "C" fn abi_sigaddset(set: *mut u64, sig: c_int) -> c_int {
    if set.is_null() || !sigset_valid(sig) {
        set_errno(if set.is_null() { EFAULT } else { EINVAL });
        return -1;
    }
    let v = ptr::read_unaligned(set);
    ptr::write_unaligned(set, v | (1u64 << (sig - 1)));
    0
}

pub unsafe extern "C" fn abi_sigdelset(set: *mut u64, sig: c_int) -> c_int {
    if set.is_null() || !sigset_valid(sig) {
        set_errno(if set.is_null() { EFAULT } else { EINVAL });
        return -1;
    }
    let v = ptr::read_unaligned(set);
    ptr::write_unaligned(set, v & !(1u64 << (sig - 1)));
    0
}

pub unsafe extern "C" fn abi_sigismember(set: *const u64, sig: c_int) -> c_int {
    if set.is_null() || !sigset_valid(sig) {
        set_errno(if set.is_null() { EFAULT } else { EINVAL });
        return -1;
    }
    let v = ptr::read_unaligned(set);
    if v & (1u64 << (sig - 1)) != 0 { 1 } else { 0 }
}

pub unsafe extern "C" fn abi_sigisemptyset(set: *const u64) -> c_int {
    if set.is_null() {
        set_errno(EFAULT);
        return -1;
    }
    if ptr::read_unaligned(set) == 0 { 1 } else { 0 }
}

pub unsafe extern "C" fn abi_signal(sig: c_int, handler: u64) -> u64 {
    let act = BionicSigaction {
        sa_flags: SA_RESTART as i32,
        _pad: 0,
        sa_handler: handler,
        sa_mask: 0,
        sa_restorer: 0,
    };
    let mut old = BionicSigaction::default();
    if abi_sigaction(sig, &act, &mut old) != 0 {
        u64::MAX // SIG_ERR
    } else {
        old.sa_handler
    }
}

// ---------------------------------------------------------------------------
// socket options / sendmsg / recvmsg
// ---------------------------------------------------------------------------

/// arm64 and x86-64 Linux both use asm-generic SOL_SOCKET/SO_* values. The
/// table is kept explicit so a future divergence can be patched here and is
/// checked against the host kernel by the tests (setsockopt/getsockopt).
#[derive(Clone, Copy)]
struct SockOptPair {
    level: i32,
    arm64: i32,
    x86: i32,
}

const SOCK_OPT_TABLE: &[SockOptPair] = &[
    SockOptPair { level: 1, arm64: 1, x86: 1 },   // SO_DEBUG
    SockOptPair { level: 1, arm64: 2, x86: 2 },   // SO_REUSEADDR
    SockOptPair { level: 1, arm64: 3, x86: 3 },   // SO_TYPE
    SockOptPair { level: 1, arm64: 4, x86: 4 },   // SO_ERROR
    SockOptPair { level: 1, arm64: 5, x86: 5 },   // SO_DONTROUTE
    SockOptPair { level: 1, arm64: 6, x86: 6 },   // SO_BROADCAST
    SockOptPair { level: 1, arm64: 7, x86: 7 },   // SO_SNDBUF
    SockOptPair { level: 1, arm64: 8, x86: 8 },   // SO_RCVBUF
    SockOptPair { level: 1, arm64: 9, x86: 9 },   // SO_KEEPALIVE
    SockOptPair { level: 1, arm64: 10, x86: 10 }, // SO_OOBINLINE
    SockOptPair { level: 1, arm64: 13, x86: 13 }, // SO_LINGER
    SockOptPair { level: 1, arm64: 15, x86: 15 }, // SO_REUSEPORT
    SockOptPair { level: 1, arm64: 16, x86: 16 }, // SO_PASSCRED
    SockOptPair { level: 1, arm64: 17, x86: 17 }, // SO_PEERCRED
    SockOptPair { level: 1, arm64: 18, x86: 18 }, // SO_RCVLOWAT
    SockOptPair { level: 1, arm64: 19, x86: 19 }, // SO_SNDLOWAT
    SockOptPair { level: 1, arm64: 20, x86: 20 }, // SO_RCVTIMEO
    SockOptPair { level: 1, arm64: 21, x86: 21 }, // SO_SNDTIMEO
    SockOptPair { level: 1, arm64: 25, x86: 25 }, // SO_BINDTODEVICE
    SockOptPair { level: 1, arm64: 29, x86: 29 }, // SO_TIMESTAMP
    SockOptPair { level: 1, arm64: 30, x86: 30 }, // SO_ACCEPTCONN
    SockOptPair { level: 1, arm64: 31, x86: 31 }, // SO_PEERSEC
    SockOptPair { level: 1, arm64: 35, x86: 35 }, // SO_TIMESTAMPNS
    SockOptPair { level: 1, arm64: 37, x86: 37 }, // SO_TIMESTAMPING
    SockOptPair { level: 1, arm64: 38, x86: 38 }, // SO_PROTOCOL
    SockOptPair { level: 1, arm64: 39, x86: 39 }, // SO_DOMAIN
    SockOptPair { level: 1, arm64: 40, x86: 40 }, // SO_RXQ_OVFL
    SockOptPair { level: 1, arm64: 42, x86: 42 }, // SO_PEEK_OFF
];

fn sock_level_to_x86(level: i32) -> i32 {
    match level {
        0 => 0,   // IPPROTO_IP
        1 => 1,   // SOL_SOCKET
        6 => 6,   // IPPROTO_TCP
        17 => 17, // IPPROTO_UDP
        41 => 41, // IPPROTO_IPV6
        58 => 58, // IPPROTO_ICMPV6
        other => other,
    }
}

fn sock_opt_to_x86(level: i32, opt: i32) -> i32 {
    for e in SOCK_OPT_TABLE {
        if e.level == level && e.arm64 == opt {
            return e.x86;
        }
    }
    opt
}

fn sock_type_to_x86(ty: i32) -> i32 {
    // SOCK_STREAM..SOCK_PACKET and SOCK_NONBLOCK(0x800)/SOCK_CLOEXEC(0x80000)
    // are identical on arm64 and x86-64.
    ty
}

pub unsafe extern "C" fn abi_socket(domain: c_int, ty: c_int, protocol: c_int) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_SOCKET,
        [
            domain as u32 as u64,
            sock_type_to_x86(ty) as u32 as u64,
            protocol as u32 as u64,
            0,
            0,
            0,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_socketpair(
    domain: c_int,
    ty: c_int,
    protocol: c_int,
    sv: *mut c_int,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_SOCKETPAIR,
        [
            domain as u32 as u64,
            sock_type_to_x86(ty) as u32 as u64,
            protocol as u32 as u64,
            sv as u64,
            0,
            0,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_setsockopt(
    fd: c_int,
    level: c_int,
    optname: c_int,
    optval: *const c_void,
    optlen: c_int,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_SETSOCKOPT,
        [
            fd as i64 as u64,
            sock_level_to_x86(level) as u32 as u64,
            sock_opt_to_x86(level, optname) as u32 as u64,
            optval as u64,
            optlen as u32 as u64,
            0,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_getsockopt(
    fd: c_int,
    level: c_int,
    optname: c_int,
    optval: *mut c_void,
    optlen: *mut c_int,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_GETSOCKOPT,
        [
            fd as i64 as u64,
            sock_level_to_x86(level) as u32 as u64,
            sock_opt_to_x86(level, optname) as u32 as u64,
            optval as u64,
            optlen as u64,
            0,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_sendmsg(
    fd: c_int,
    msg: *mut Msghdr,
    flags: c_int,
) -> isize {
    let r = tachyon_sys::translate_and_call(
        NR_SENDMSG,
        [
            fd as i64 as u64,
            msg as u64,
            flags as u32 as u64,
            0,
            0,
            0,
        ],
    );
    finish_isize(r)
}

pub unsafe extern "C" fn abi_recvmsg(
    fd: c_int,
    msg: *mut Msghdr,
    flags: c_int,
) -> isize {
    let r = tachyon_sys::translate_and_call(
        NR_RECVMSG,
        [
            fd as i64 as u64,
            msg as u64,
            flags as u32 as u64,
            0,
            0,
            0,
        ],
    );
    finish_isize(r)
}

// ---------------------------------------------------------------------------
// poll / ppoll / pselect / pipe2
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PollFd {
    pub fd: c_int,
    pub events: i16,
    pub revents: i16,
}

pub unsafe extern "C" fn abi_poll(
    fds: *mut PollFd,
    nfds: u64,
    timeout: c_int,
) -> c_int {
    // arm64 has no poll syscall; call the host x86-64 poll(2) directly.
    let r = tachyon_sys::raw_syscall6(
        X86_NR_POLL,
        fds as usize,
        nfds as usize,
        timeout as i64 as usize,
        0,
        0,
        0,
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_ppoll(
    fds: *mut PollFd,
    nfds: u64,
    tmo_p: *const Timespec,
    sigmask: *const u64,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_PPOLL,
        [
            fds as u64,
            nfds,
            tmo_p as u64,
            sigmask as u64,
            8,
            0,
        ],
    );
    finish_int(r)
}

#[repr(C)]
struct PselectSigmask {
    ss: *const u64,
    ss_len: usize,
}

pub unsafe extern "C" fn abi_pselect(
    nfds: c_int,
    readfds: *mut c_void,
    writefds: *mut c_void,
    exceptfds: *mut c_void,
    timeout: *const Timespec,
    sigmask: *const u64,
) -> c_int {
    let ps = PselectSigmask {
        ss: sigmask,
        ss_len: 8,
    };
    let arg6 = if sigmask.is_null() {
        0u64
    } else {
        &ps as *const PselectSigmask as u64
    };
    let r = tachyon_sys::translate_and_call(
        NR_PSELECT6,
        [
            nfds as i64 as u64,
            readfds as u64,
            writefds as u64,
            exceptfds as u64,
            timeout as u64,
            arg6,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_pipe2(fds: *mut c_int, flags: c_int) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_PIPE2,
        [fds as u64, flags as u32 as u64, 0, 0, 0, 0],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_pipe(fds: *mut c_int) -> c_int {
    abi_pipe2(fds, 0)
}

// ---------------------------------------------------------------------------
// eventfd / timerfd / inotify
// ---------------------------------------------------------------------------

pub unsafe extern "C" fn abi_eventfd(initval: u32, flags: c_int) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_EVENTFD2,
        [
            initval as u64,
            flags as u32 as u64,
            0,
            0,
            0,
            0,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_eventfd_read(fd: c_int, value: *mut u64) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_READ,
        [fd as i64 as u64, value as u64, 8, 0, 0, 0],
    );
    if raw_is_error(r) {
        return finish_int(r);
    }
    if r != 8 {
        set_errno(EIO);
        return -1;
    }
    0
}

pub unsafe extern "C" fn abi_eventfd_write(fd: c_int, value: u64) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_WRITE,
        [
            fd as i64 as u64,
            &value as *const u64 as u64,
            8,
            0,
            0,
            0,
        ],
    );
    if raw_is_error(r) {
        return finish_int(r);
    }
    if r != 8 {
        set_errno(EIO);
        return -1;
    }
    0
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Itimerspec {
    pub it_interval: Timespec,
    pub it_value: Timespec,
}

pub unsafe extern "C" fn abi_timerfd_create(clockid: c_int, flags: c_int) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_TIMERFD_CREATE,
        [
            clockid as i64 as u64,
            flags as u32 as u64,
            0,
            0,
            0,
            0,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_timerfd_settime(
    fd: c_int,
    flags: c_int,
    new_value: *const Itimerspec,
    old_value: *mut Itimerspec,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_TIMERFD_SETTIME,
        [
            fd as i64 as u64,
            flags as u32 as u64,
            new_value as u64,
            old_value as u64,
            0,
            0,
        ],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_timerfd_gettime(
    fd: c_int,
    curr_value: *mut Itimerspec,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_TIMERFD_GETTIME,
        [fd as i64 as u64, curr_value as u64, 0, 0, 0, 0],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_inotify_init1(flags: c_int) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_INOTIFY_INIT1,
        [flags as u32 as u64, 0, 0, 0, 0, 0],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_inotify_init() -> c_int {
    abi_inotify_init1(0)
}

pub unsafe extern "C" fn abi_inotify_add_watch(
    fd: c_int,
    path: *const c_char,
    mask: u32,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_INOTIFY_ADD_WATCH,
        [fd as i64 as u64, path as u64, mask as u64, 0, 0, 0],
    );
    finish_int(r)
}

pub unsafe extern "C" fn abi_inotify_rm_watch(fd: c_int, wd: c_int) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_INOTIFY_RM_WATCH,
        [fd as i64 as u64, wd as i64 as u64, 0, 0, 0, 0],
    );
    finish_int(r)
}

// ---------------------------------------------------------------------------
// prctl
// ---------------------------------------------------------------------------

pub unsafe extern "C" fn abi_prctl(
    option: c_int,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
) -> c_int {
    let r = tachyon_sys::translate_and_call(
        NR_PRCTL,
        [
            option as i64 as u64,
            a2,
            a3,
            a4,
            a5,
            0,
        ],
    );
    finish_int(r)
}

// ---------------------------------------------------------------------------
// symbol table
// ---------------------------------------------------------------------------

/// Bionic `pthread_attr_t` (same LP64 layout on arm64 and x86-64).
#[repr(C)]
pub struct PthreadAttr {
    flags: u32,
    stack_base: *mut c_void,
    stack_size: usize,
    guard_size: usize,
    sched_policy: i32,
    sched_priority: i32,
    reserved: [u8; 16],
}

extern "C" {
    fn pthread_getattr_np(t: usize, attr: *mut PthreadAttr) -> c_int;
    fn pthread_self() -> usize;
}

/// `pthread_getattr_np` for the calling thread reports the stack guest code runs on, not the
/// host thread's: garbage collectors (Boehm in il2cpp, ...) scan from sp up to this base.
pub unsafe extern "C" fn abi_pthread_getattr_np(t: usize, attr: *mut PthreadAttr) -> c_int {
    let r = pthread_getattr_np(t, attr);
    if r == 0 && !attr.is_null() && t == pthread_self() {
        if let Some((lo, hi)) = tachyon_core::machine::guest_stack_range() {
            (*attr).stack_base = lo as *mut c_void;
            (*attr).stack_size = (hi - lo) as usize;
            (*attr).guard_size = 0;
        }
    }
    r
}

macro_rules! sym {
    ($f:ident) => {
        $f as *const () as u64
    };
}

pub fn lookup(name: &str) -> Option<u64> {
    if let Some(p) = crate::va_format::lookup(name) {
        return Some(p);
    }
    let f: u64 = match name {
        "syscall" => sym!(abi_syscall),
        "getauxval" => sym!(abi_getauxval),
        "fork" | "vfork" => sym!(abi_fork),
        "__errno" => sym!(abi_errno),
        "__errno_location" => sym!(abi_errno_location),
        "stat" | "stat64" | "__stat" | "__stat64" => sym!(abi_stat),
        "lstat" | "lstat64" | "__lstat" | "__lstat64" => sym!(abi_lstat),
        "fstat" | "fstat64" | "__fstat" | "__fstat64" => sym!(abi_fstat),
        "fstatat" | "fstatat64" | "__fstatat" | "__fstatat64" => sym!(abi_fstatat),
        "statx" => sym!(abi_statx),
        "statfs" | "statfs64" | "__statfs" | "__statfs64" => sym!(abi_statfs),
        "fstatfs" | "fstatfs64" | "__fstatfs" | "__fstatfs64" => sym!(abi_fstatfs),
        "open" | "open64" | "__open" | "__open64" => sym!(abi_open),
        "__open_2" => sym!(abi_open_2),
        "openat" | "openat64" | "__openat" | "__openat64" => sym!(abi_openat),
        "__openat_2" => sym!(abi_openat_2),
        "openat2" => sym!(abi_openat2),
        "creat" | "creat64" => sym!(abi_creat),
        "fcntl" | "fcntl64" | "__fcntl" | "__fcntl64" => sym!(abi_fcntl),
        "mmap" | "mmap64" | "__mmap" | "__mmap64" => sym!(abi_mmap),
        "pthread_getattr_np" => sym!(abi_pthread_getattr_np),
        "mprotect" => sym!(abi_mprotect),
        "pkey_mprotect" => sym!(abi_pkey_mprotect),
        "munmap" => sym!(abi_munmap),
        "epoll_create1" | "__epoll_create1" => sym!(abi_epoll_create1),
        "epoll_create" => sym!(abi_epoll_create),
        "epoll_ctl" => sym!(abi_epoll_ctl),
        "epoll_wait" => sym!(abi_epoll_wait),
        "epoll_pwait" => sym!(abi_epoll_pwait),
        "epoll_pwait2" => sym!(abi_epoll_pwait2),
        "getdents64" => sym!(abi_getdents64),
        "readdir" => sym!(abi_readdir),
        "readdir64" => sym!(abi_readdir64),
        "readdir_r" | "readdir64_r" => sym!(abi_readdir_r),
        "ioctl" | "__ioctl" => sym!(abi_ioctl),
        "tcgetattr" => sym!(abi_tcgetattr),
        "tcsetattr" => sym!(abi_tcsetattr),
        "uname" | "__uname" => sym!(abi_uname),
        "sysinfo" | "__sysinfo" => sym!(abi_sysinfo),
        "getrlimit" | "getrlimit64" | "__getrlimit" | "__getrlimit64" => sym!(abi_getrlimit),
        "setrlimit" | "setrlimit64" | "__setrlimit" | "__setrlimit64" => sym!(abi_setrlimit),
        "prlimit" | "prlimit64" | "__prlimit" | "__prlimit64" => sym!(abi_prlimit64),
        "sigaction" | "__sigaction" => sym!(abi_sigaction),
        "signal" => sym!(abi_signal),
        "sigprocmask" | "__sigprocmask" | "sigprocmask64" => sym!(abi_sigprocmask),
        "pthread_sigmask" | "pthread_sigmask64" => sym!(abi_pthread_sigmask),
        "sigaltstack" => sym!(abi_sigaltstack),
        "sigemptyset" => sym!(abi_sigemptyset),
        "sigfillset" => sym!(abi_sigfillset),
        "sigaddset" => sym!(abi_sigaddset),
        "sigdelset" => sym!(abi_sigdelset),
        "sigismember" => sym!(abi_sigismember),
        "sigisemptyset" => sym!(abi_sigisemptyset),
        "socket" => sym!(abi_socket),
        "socketpair" => sym!(abi_socketpair),
        "setsockopt" => sym!(abi_setsockopt),
        "getsockopt" => sym!(abi_getsockopt),
        "sendmsg" => sym!(abi_sendmsg),
        "recvmsg" => sym!(abi_recvmsg),
        "poll" => sym!(abi_poll),
        "ppoll" => sym!(abi_ppoll),
        "pselect" => sym!(abi_pselect),
        "pipe" => sym!(abi_pipe),
        "pipe2" => sym!(abi_pipe2),
        "eventfd" => sym!(abi_eventfd),
        "eventfd_read" => sym!(abi_eventfd_read),
        "eventfd_write" => sym!(abi_eventfd_write),
        "timerfd_create" => sym!(abi_timerfd_create),
        "timerfd_settime" => sym!(abi_timerfd_settime),
        "timerfd_gettime" => sym!(abi_timerfd_gettime),
        "inotify_init" => sym!(abi_inotify_init),
        "inotify_init1" => sym!(abi_inotify_init1),
        "inotify_add_watch" => sym!(abi_inotify_add_watch),
        "inotify_rm_watch" => sym!(abi_inotify_rm_watch),
        "prctl" => sym!(abi_prctl),
        _ => return None,
    };
    Some(f)
}
// ---------------------------------------------------------------------------
// tests
// ---------------------------------------------------------------------------

#[cfg(test)]
#[allow(unused_unsafe)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicU64, Ordering};

    extern "C" {
        fn __errno_location() -> *mut i32;
    }

    static TMP: AtomicU64 = AtomicU64::new(0);

    fn tmp_path(tag: &str) -> String {
        let n = TMP.fetch_add(1, Ordering::Relaxed);
        let mut p = std::env::temp_dir();
        p.push(format!("tachyon-abi-{}-{}-{}", std::process::id(), tag, n));
        p.to_string_lossy().into_owned()
    }

    fn clear_errno() {
        unsafe { *__errno_location() = 0 };
    }

    fn get_errno() -> i32 {
        unsafe { *__errno_location() }
    }

    #[test]
    fn getauxval_reports_aarch64_features_and_forwards_the_rest() {
        unsafe {
            assert_eq!(abi_getauxval(16), TACHYON_AARCH64_HWCAP);
            assert_eq!(abi_getauxval(26), 0);
            // The same in the file, however it is opened.
            let mut fds = [abi_open(c"/proc/self/auxv".as_ptr(), 0, 0), 0];
            fds[1] = tachyon_sys::translate_and_call(56, [AT_FDCWD_U64, c"/proc/self/auxv".as_ptr() as u64, 0, 0, 0, 0]) as i32;
            for fd in fds {
                let mut file = std::fs::File::from(<std::os::fd::OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(fd));
                let mut bytes = Vec::new();
                std::io::Read::read_to_end(&mut file, &mut bytes).unwrap();
                let words: Vec<u64> = bytes.chunks_exact(8).map(|b| u64::from_ne_bytes(b.try_into().unwrap())).collect();
                let value = |kind| words.chunks_exact(2).find(|p| p[0] == kind).unwrap()[1];
                assert_eq!((value(16), value(6)), (TACHYON_AARCH64_HWCAP, 4096));
            }
            let platform = std::ffi::CStr::from_ptr(abi_getauxval(15) as *const std::ffi::c_char);
            assert_eq!(platform.to_str().unwrap(), "aarch64");
            assert_eq!(abi_getauxval(6), 4096); // AT_PAGESZ is the host's
        }
        // No SVE (bit 22), no SHA3/SHA512 (bits 17/21), no FPHP/ASIMDHP (9/10): never claim what is not run.
        for bit in [9u32, 10, 17, 21, 22, 23] {
            assert_eq!(TACHYON_AARCH64_HWCAP >> bit & 1, 0, "hwcap bit {bit}");
        }
    }

    #[test]
    fn errno_is_host_errno() {
        clear_errno();
        unsafe { *abi_errno() = 1234 };
        assert_eq!(get_errno(), 1234);
        clear_errno();
    }

    #[test]
    fn open_read_fstat_matches_bytes_and_arm64_layout() {
        let path = tmp_path("stat");
        let cpath = CString::new(path.clone()).unwrap();
        let fd = unsafe {
            abi_open(
                cpath.as_ptr(),
                (O_CREAT | O_RDWR | O_TRUNC) as c_int,
                0o600,
            )
        };
        assert!(fd >= 0, "open failed errno={}", get_errno());
        let msg = b"hello abi overrides";
        let n = unsafe { tachyon_sys::translate_and_call(NR_WRITE, [fd as u64, msg.as_ptr() as u64, msg.len() as u64, 0, 0, 0]) };
        assert_eq!(n as usize, msg.len());

        // fstat into arm64-layout StatArm64 (128 bytes)
        let mut st = [0u8; 128];
        let r = unsafe { abi_fstat(fd, st.as_mut_ptr() as *mut c_void) };
        assert_eq!(r, 0);
        let st = unsafe { ptr::read_unaligned(st.as_ptr() as *const StatArm64) };
        assert_eq!(st.st_size as usize, msg.len());
        assert_eq!(st.st_mode & 0o170000, 0o100000);

        // stat() and lstat() via path
        let mut st2 = [0u8; 128];
        assert_eq!(unsafe { abi_stat(cpath.as_ptr(), st2.as_mut_ptr() as *mut c_void) }, 0);
        let st2 = unsafe { ptr::read_unaligned(st2.as_ptr() as *const StatArm64) };
        assert_eq!(st2.st_ino, st.st_ino);
        assert_eq!(st2.st_size, st.st_size);

        let link = tmp_path("link");
        let clink = CString::new(link.clone()).unwrap();
        symlink(&path, &link).unwrap();
        let mut lst = [0u8; 128];
        assert_eq!(
            unsafe { abi_lstat(clink.as_ptr(), lst.as_mut_ptr() as *mut c_void) },
            0
        );
        let lst = unsafe { ptr::read_unaligned(lst.as_ptr() as *const StatArm64) };
        assert_eq!(lst.st_mode & 0o170000, 0o120000); // symlink

        // fstatat AT_SYMLINK_NOFOLLOW and AT_EMPTY_PATH
        let mut fst = [0u8; 128];
        assert_eq!(
            unsafe {
                abi_fstatat(
                    AT_FDCWD as c_int,
                    clink.as_ptr(),
                    fst.as_mut_ptr() as *mut c_void,
                    AT_SYMLINK_NOFOLLOW as c_int,
                )
            },
            0
        );
        let fst = unsafe { ptr::read_unaligned(fst.as_ptr() as *const StatArm64) };
        assert_eq!(fst.st_mode & 0o170000, 0o120000);

        let empty = CString::new("").unwrap();
        let mut est = [0u8; 128];
        assert_eq!(
            unsafe {
                abi_fstatat(
                    fd,
                    empty.as_ptr(),
                    est.as_mut_ptr() as *mut c_void,
                    AT_EMPTY_PATH as c_int,
                )
            },
            0
        );
        let est = unsafe { ptr::read_unaligned(est.as_ptr() as *const StatArm64) };
        assert_eq!(est.st_ino, st.st_ino);

        // statx
        let mut sx = [0u8; 256];
        let r = unsafe {
            abi_statx(
                AT_FDCWD as c_int,
                cpath.as_ptr(),
                0,
                (STATX_TYPE | STATX_SIZE | STATX_INO) as u32,
                sx.as_mut_ptr() as *mut c_void,
            )
        };
        assert_eq!(r, 0);
        let sx = unsafe { ptr::read_unaligned(sx.as_ptr() as *const Statx) };
        assert_eq!(sx.stx_size as usize, msg.len());

        unsafe { tachyon_sys::translate_and_call(57, [fd as u64, 0, 0, 0, 0, 0]) };
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&link);
    }

    #[test]
    fn open_flag_translation_directory_nofollow_and_fcntl() {
        // arm64 O_DIRECTORY must be translated; on regular file -> ENOTDIR.
        let path = tmp_path("flags");
        let cpath = CString::new(path.clone()).unwrap();
        let fd = unsafe { abi_open(cpath.as_ptr(), (O_CREAT | O_RDWR) as c_int, 0o600) };
        assert!(fd >= 0);
        clear_errno();
        let bad = unsafe { abi_open(cpath.as_ptr(), (O_RDONLY | ARM64_O_DIRECTORY) as c_int, 0) };
        assert_eq!(bad, -1);
        assert_eq!(get_errno(), ENOTDIR);
        unsafe { tachyon_sys::translate_and_call(57, [fd as u64, 0, 0, 0, 0, 0]) };

        // O_NOFOLLOW on a symlink -> ELOOP.
        let link = tmp_path("flagslink");
        let clink = CString::new(link.clone()).unwrap();
        symlink(&path, &link).unwrap();
        clear_errno();
        let bad = unsafe { abi_open(clink.as_ptr(), (O_RDONLY | ARM64_O_NOFOLLOW) as c_int, 0) };
        assert_eq!(bad, -1);
        assert_eq!(get_errno(), ELOOP);

        // fcntl F_GETFL reports arm64 flag positions; F_SETFL translates back.
        let fd = unsafe { abi_open(cpath.as_ptr(), O_RDWR as c_int, 0) };
        assert!(fd >= 0);
        let fl = unsafe { abi_fcntl(fd, F_GETFL, 0) };
        assert!(fl >= 0);
        assert_eq!((fl as u32) & ARM64_O_LARGEFILE, ARM64_O_LARGEFILE);
        assert_eq!(
            unsafe { abi_fcntl(fd, F_SETFL, (O_NONBLOCK | ARM64_O_DIRECT) as u64) },
            0,
            "errono={}",
            get_errno()
        );
        let fl2 = unsafe { abi_fcntl(fd, F_GETFL, 0) };
        assert_eq!((fl2 as u32) & O_NONBLOCK, O_NONBLOCK);
        // O_DIRECT may not be supported by tmpfs; if accepted it round-trips.
        if fl2 >= 0 && ((fl2 as u32) & ARM64_O_DIRECT) != 0 {
            assert_eq!((fl2 as u32) & ARM64_O_DIRECT, ARM64_O_DIRECT);
        }
        unsafe { tachyon_sys::translate_and_call(57, [fd as u64, 0, 0, 0, 0, 0]) };
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&link);
    }

    #[test]
    fn openat_and_creat_work() {
        let path = tmp_path("openat");
        let cpath = CString::new(path.clone()).unwrap();
        let fd = unsafe { abi_creat(cpath.as_ptr(), 0o640) };
        assert!(fd >= 0);
        unsafe { tachyon_sys::translate_and_call(57, [fd as u64, 0, 0, 0, 0, 0]) };
        let fd = unsafe {
            abi_openat(
                AT_FDCWD as c_int,
                cpath.as_ptr(),
                (O_RDWR | ARM64_O_DIRECTORY) as c_int,
                0,
            )
        };
        assert_eq!(fd, -1);
        assert_eq!(get_errno(), ENOTDIR);
        let fd = unsafe { abi_openat(AT_FDCWD as c_int, cpath.as_ptr(), O_RDONLY as c_int, 0) };
        assert!(fd >= 0);
        unsafe { tachyon_sys::translate_and_call(57, [fd as u64, 0, 0, 0, 0, 0]) };
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mmap_mprotect_translate_arm64_bits() {
        let p = unsafe {
            abi_mmap(
                ptr::null_mut(),
                4096,
                (PROT_READ | PROT_WRITE | ARM64_PROT_BTI | ARM64_PROT_MTE) as c_int,
                (MAP_PRIVATE | MAP_ANONYMOUS) as c_int,
                -1,
                0,
            )
        };
        assert_ne!(p, usize::MAX as *mut c_void, "errno={}", get_errno());
        unsafe {
            let b = p as *mut u8;
            *b = 0x5a;
            *b.add(4095) = 0xa5;
        }
        assert_eq!(
            unsafe { abi_mprotect(p, 4096, (PROT_READ | ARM64_PROT_MTE) as c_int) },
            0
        );
        assert_eq!(unsafe { abi_mprotect(p, 4096, PROT_READ as c_int) }, 0);
        assert_eq!(unsafe { abi_munmap(p, 4096) }, 0);

        clear_errno();
        let bad = unsafe { abi_munmap(ptr::null_mut(), 0) };
        assert_eq!(bad, -1);
        assert_eq!(get_errno(), EINVAL);
    }

    #[test]
    fn openat2_translates_arm64_flags() {
        let path = tmp_path("openat2");
        let cpath = CString::new(path.clone()).unwrap();
        let fd = unsafe { abi_creat(cpath.as_ptr(), 0o600) };
        assert!(fd >= 0);
        close_fd(fd);
        let how = OpenHow {
            flags: ARM64_O_DIRECTORY as u64,
            mode: 0,
            resolve: 0,
        };
        clear_errno();
        let r = unsafe {
            abi_openat2(
                AT_FDCWD as c_int,
                cpath.as_ptr(),
                &how,
                std::mem::size_of::<OpenHow>(),
            )
        };
        assert_eq!(r, -1);
        assert_eq!(get_errno(), ENOTDIR);

        let how_file = OpenHow {
            flags: O_RDONLY as u64,
            mode: 0,
            resolve: 0,
        };
        let fd = unsafe {
            abi_openat2(
                AT_FDCWD as c_int,
                cpath.as_ptr(),
                &how_file,
                std::mem::size_of::<OpenHow>(),
            )
        };
        assert!(fd >= 0, "errno={}", get_errno());
        close_fd(fd);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn missing_file_sets_errno_and_returns_minus_one() {
        let p = CString::new(tmp_path("does-not-exist")).unwrap();
        clear_errno();
        let r = unsafe { abi_stat(p.as_ptr(), [0u8; 128].as_mut_ptr() as *mut c_void) };
        assert_eq!(r, -1);
        assert_eq!(get_errno(), ENOENT);
        let mut st = [0u8; 128];
        clear_errno();
        let r = unsafe { abi_lstat(p.as_ptr(), st.as_mut_ptr() as *mut c_void) };
        assert_eq!(r, -1);
        assert_eq!(get_errno(), ENOENT);
    }

    #[test]
    fn lookup_returns_wrappers() {
        assert!(lookup("open").is_some());
        assert!(lookup("__errno").is_some());
        assert!(lookup("definitely_not_overridden_xyz").is_none());
    }

    // -----------------------------------------------------------------------
    // richer wrapper tests
    // -----------------------------------------------------------------------

    fn close_fd(fd: c_int) {
        let _ = unsafe { tachyon_sys::translate_and_call(57, [fd as u64, 0, 0, 0, 0, 0]) };
    }

    fn raw_read(fd: c_int, buf: &mut [u8]) -> isize {
        tachyon_sys::translate_and_call(
            NR_READ,
            [fd as u64, buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0, 0],
        )
    }

    fn raw_write(fd: c_int, buf: &[u8]) -> isize {
        tachyon_sys::translate_and_call(
            NR_WRITE,
            [fd as u64, buf.as_ptr() as u64, buf.len() as u64, 0, 0, 0],
        )
    }

    #[test]
    fn epoll_ctl_wait_pwait_translate_arm64_events() {
        let epfd = unsafe { abi_epoll_create1(EPOLL_CLOEXEC as c_int) };
        assert!(epfd >= 0, "errno={}", get_errno());
        let mut fds = [0i32; 2];
        assert_eq!(unsafe { abi_pipe2(fds.as_mut_ptr(), O_CLOEXEC as c_int) }, 0);

        let ev = EpollEventArm64 {
            events: EPOLLIN,
            _pad: 0xdead_beef,
            data: 0x1122_3344_5566_7788,
        };
        assert_eq!(
            unsafe { abi_epoll_ctl(epfd, EPOLL_CTL_ADD, fds[0], &ev) },
            0,
            "errno={}",
            get_errno()
        );
        assert_eq!(raw_write(fds[1], b"x"), 1);

        let mut out = [EpollEventArm64::default(); 4];
        let n = unsafe { abi_epoll_wait(epfd, out.as_mut_ptr(), 4, 1000) };
        assert_eq!(n, 1, "errno={}", get_errno());
        assert_eq!(out[0].events & EPOLLIN, EPOLLIN);
        assert_eq!(out[0].data, ev.data);
        assert_eq!(out[0]._pad, 0);

        // epoll_pwait with explicit empty sigmask
        let mask: u64 = 0;
        let n = unsafe { abi_epoll_pwait(epfd, out.as_mut_ptr(), 4, 1000, &mask) };
        assert_eq!(n, 1);

        // epoll_pwait2 with a timespec timeout
        let ts = Timespec { tv_sec: 1, tv_nsec: 0 };
        let n = unsafe { abi_epoll_pwait2(epfd, out.as_mut_ptr(), 4, &ts, &mask) };
        assert_eq!(n, 1);

        close_fd(fds[0]);
        close_fd(fds[1]);
        close_fd(epfd);
    }

    #[test]
    fn getdents64_and_readdir_list_directory() {
        let dir = tmp_path("dir");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(format!("{dir}/a.txt"), b"a").unwrap();
        std::fs::write(format!("{dir}/b.txt"), b"b").unwrap();
        let cdir = CString::new(dir.clone()).unwrap();

        let dfd = unsafe {
            abi_open(
                cdir.as_ptr(),
                (O_RDONLY | ARM64_O_DIRECTORY) as c_int,
                0,
            )
        };
        assert!(dfd >= 0, "errno={}", get_errno());
        let mut buf = [0u8; 4096];
        let mut names = Vec::new();
        loop {
            let n = unsafe { abi_getdents64(dfd, buf.as_mut_ptr() as *mut c_void, buf.len()) };
            assert!(n >= 0, "getdents64 errno={}", get_errno());
            if n == 0 {
                break;
            }
            let mut off = 0usize;
            while let Some(e) = unsafe {
                dirent64_next(buf.as_ptr(), n as usize, &mut off)
            } {
                let bytes = unsafe {
                    std::slice::from_raw_parts(e.name_ptr as *const u8, e.name_len)
                };
                names.push(String::from_utf8_lossy(bytes).into_owned());
            }
        }
        close_fd(dfd);
        assert!(names.iter().any(|n| n == "a.txt"), "names={names:?}");
        assert!(names.iter().any(|n| n == "b.txt"), "names={names:?}");

        // readdir/readdir64 delegate to host libc; struct dirent layout matches
        // Bionic arm64 (name at offset 19).
        extern "C" {
            fn opendir(name: *const c_char) -> *mut c_void;
            fn closedir(d: *mut c_void) -> c_int;
        }
        let d = unsafe { opendir(cdir.as_ptr()) };
        assert!(!d.is_null());
        let mut seen = Vec::new();
        loop {
            let ent = unsafe { abi_readdir(d) };
            if ent.is_null() {
                break;
            }
            let namep = unsafe { (ent as *const u8).add(19) };
            let name = unsafe { std::ffi::CStr::from_ptr(namep as *const c_char) };
            seen.push(name.to_string_lossy().into_owned());
        }
        unsafe { closedir(d) };
        assert!(seen.iter().any(|n| n == "a.txt"), "seen={seen:?}");

        let d = unsafe { opendir(cdir.as_ptr()) };
        assert!(!d.is_null());
        let mut seen64 = Vec::new();
        loop {
            let ent = unsafe { abi_readdir64(d) };
            if ent.is_null() {
                break;
            }
            let namep = unsafe { (ent as *const u8).add(19) };
            let name = unsafe { std::ffi::CStr::from_ptr(namep as *const c_char) };
            seen64.push(name.to_string_lossy().into_owned());
        }
        unsafe { closedir(d) };
        assert!(seen64.iter().any(|n| n == "b.txt"), "seen64={seen64:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ioctl_fionread_and_termios_request() {
        let mut fds = [0i32; 2];
        assert_eq!(unsafe { abi_pipe(fds.as_mut_ptr()) }, 0);
        assert_eq!(raw_write(fds[1], b"abcd"), 4);
        let mut avail: c_int = -1;
        let r = unsafe { abi_ioctl(fds[0], FIONREAD as u64, &mut avail as *mut c_int as u64) };
        assert_eq!(r, 0, "errno={}", get_errno());
        assert_eq!(avail, 4);

        // TCGETS on /dev/ptmx (Bionic's 36-byte kernel-layout termios).
        let ptmx = CString::new("/dev/ptmx").unwrap();
        let fd = unsafe { abi_open(ptmx.as_ptr(), (O_RDWR | O_NOCTTY) as c_int, 0) };
        if fd >= 0 {
            let mut tio = [0u8; 36];
            assert_eq!(unsafe { abi_tcgetattr(fd, tio.as_mut_ptr() as *mut c_void) }, 0);
            // read back through tcsetattr unchanged
            assert_eq!(
                unsafe {
                    abi_tcsetattr(fd, 0, tio.as_ptr() as *const c_void)
                },
                0,
                "errno={}",
                get_errno()
            );
            close_fd(fd);
        }
        close_fd(fds[0]);
        close_fd(fds[1]);
    }

    #[test]
    fn uname_machine_is_aarch64_sysinfo_and_rlimits() {
        let mut uts = [0u8; 390];
        assert_eq!(unsafe { abi_uname(uts.as_mut_ptr() as *mut c_void) }, 0);
        let sysname = unsafe { std::ffi::CStr::from_ptr(uts.as_ptr() as *const c_char) };
        assert_eq!(sysname.to_str().unwrap(), "Linux");
        let mach = unsafe { std::ffi::CStr::from_ptr(uts.as_ptr().add(4 * 65) as *const c_char) };
        assert_eq!(mach.to_str().unwrap(), "aarch64");

        let mut si = [0u8; 112];
        assert_eq!(unsafe { abi_sysinfo(si.as_mut_ptr() as *mut c_void) }, 0);
        let si = unsafe { ptr::read_unaligned(si.as_ptr() as *const Sysinfo) };
        assert!(si.totalram > 0);
        assert!(si.mem_unit > 0);

        let mut rl = [0u8; 16];
        assert_eq!(
            unsafe { abi_getrlimit(RLIMIT_NOFILE, rl.as_mut_ptr() as *mut c_void) },
            0
        );
        let rl0 = unsafe { ptr::read_unaligned(rl.as_ptr() as *const Rlimit) };
        assert!(rl0.rlim_cur > 0);
        let mut rl2 = [0u8; 16];
        assert_eq!(
            unsafe {
                abi_prlimit64(
                    0,
                    RLIMIT_NOFILE,
                    ptr::null(),
                    rl2.as_mut_ptr() as *mut c_void,
                )
            },
            0
        );
        let rl2 = unsafe { ptr::read_unaligned(rl2.as_ptr() as *const Rlimit) };
        assert_eq!(rl2, rl0);
        // setrlimit with the current values must succeed
        assert_eq!(
            unsafe { abi_setrlimit(RLIMIT_NOFILE, rl.as_ptr() as *const c_void) },
            0
        );
    }

    #[test]
    fn sigset_and_sigprocmask_and_pthread_sigmask() {
        let mut set = 0u64;
        unsafe { abi_sigemptyset(&mut set) };
        assert_eq!(set, 0);
        assert_eq!(unsafe { abi_sigaddset(&mut set, SIGUSR1) }, 0);
        assert_eq!(unsafe { abi_sigismember(&set, SIGUSR1) }, 1);
        assert_eq!(unsafe { abi_sigismember(&set, SIGUSR2) }, 0);
        assert_eq!(unsafe { abi_sigdelset(&mut set, SIGUSR1) }, 0);
        assert_eq!(unsafe { abi_sigismember(&set, SIGUSR1) }, 0);
        clear_errno();
        assert_eq!(unsafe { abi_sigaddset(&mut set, 0) }, -1);
        assert_eq!(get_errno(), EINVAL);
        clear_errno();
        assert_eq!(unsafe { abi_sigaddset(&mut set, 65) }, -1);
        assert_eq!(get_errno(), EINVAL);
        unsafe { abi_sigfillset(&mut set) };
        assert_eq!(unsafe { abi_sigismember(&set, 64) }, 1);
        assert_eq!(unsafe { abi_sigisemptyset(&set) }, 0);
    }

    #[test]
    fn signal_mask_block_unblock_and_restore() {
        let mut old = 0u64;
        assert_eq!(unsafe { abi_sigprocmask(SIG_BLOCK, ptr::null(), &mut old) }, 0);
        let mut one = 0u64;
        assert_eq!(unsafe { abi_sigaddset(&mut one, SIGUSR2) }, 0);
        assert_eq!(unsafe { abi_sigprocmask(SIG_BLOCK, &one, ptr::null_mut()) }, 0);
        let mut now = 0u64;
        assert_eq!(unsafe { abi_sigprocmask(SIG_BLOCK, ptr::null(), &mut now) }, 0);
        assert_eq!(unsafe { abi_sigismember(&now, SIGUSR2) }, 1);

        // pthread_sigmask returns the error number directly
        let mut old2 = 0u64;
        assert_eq!(unsafe { abi_pthread_sigmask(SIG_UNBLOCK, &one, &mut old2) }, 0);
        assert_eq!(unsafe { abi_sigismember(&old2, SIGUSR2) }, 1);
        let mut now2 = 0u64;
        assert_eq!(unsafe { abi_sigprocmask(SIG_BLOCK, ptr::null(), &mut now2) }, 0);
        assert_eq!(unsafe { abi_sigismember(&now2, SIGUSR2) }, 0);

        // everything, but not the signals a fault raises
        let mut all = !0u64;
        assert_eq!(unsafe { abi_pthread_sigmask(SIG_SETMASK, &all, ptr::null_mut()) }, 0);
        assert_eq!(unsafe { abi_sigprocmask(SIG_BLOCK, ptr::null(), &mut all) }, 0);
        assert_eq!([SIGUSR2, 4, 5, 7, 8, 11].map(|s| unsafe { abi_sigismember(&all, s) }), [1, 0, 0, 0, 0, 0]);

        // restore the original mask
        assert_eq!(unsafe { abi_sigprocmask(SIG_SETMASK, &old, ptr::null_mut()) }, 0);
    }

    #[test]
    fn sigaction_bionic_layout_roundtrip() {
        const NOOP_HANDLER: u64 = 0x1234_5678_9abc_def0;
        let act = BionicSigaction {
            sa_flags: (SA_RESTART | SA_SIGINFO) as i32,
            _pad: 0,
            sa_handler: NOOP_HANDLER,
            sa_mask: 1u64 << (SIGUSR2 - 1),
            sa_restorer: 0,
        };
        let mut old = BionicSigaction::default();
        assert_eq!(
            unsafe { abi_sigaction(SIGUSR1, &act, &mut old) },
            0,
            "errno={}",
            get_errno()
        );
        let mut got = BionicSigaction::default();
        assert_eq!(
            unsafe { abi_sigaction(SIGUSR1, ptr::null(), &mut got) },
            0
        );
        assert_eq!(got.sa_handler, NOOP_HANDLER);
        assert_eq!(got.sa_flags as u32, act.sa_flags as u32);
        assert_eq!(got.sa_mask, act.sa_mask);
        assert_eq!(got.sa_restorer, 0);
        // restore old disposition
        assert_eq!(
            unsafe { abi_sigaction(SIGUSR1, &old, ptr::null_mut()) },
            0
        );
    }

    #[test]
    fn sigaltstack_install_query_restore() {
        let mut old = StackT::default();
        assert_eq!(
            unsafe { abi_sigaltstack(ptr::null(), &mut old) },
            0,
            "errno={}",
            get_errno()
        );
        let mut stack = vec![0u64; 8192]; // 64 KiB
        let new = StackT {
            ss_sp: stack.as_mut_ptr() as u64,
            ss_flags: 0,
            _pad: 0,
            ss_size: (stack.len() * 8) as u64,
        };
        assert_eq!(
            unsafe { abi_sigaltstack(&new, ptr::null_mut()) },
            0,
            "errno={}",
            get_errno()
        );
        let mut got = StackT::default();
        assert_eq!(
            unsafe { abi_sigaltstack(ptr::null(), &mut got) },
            0
        );
        assert_eq!(got.ss_sp, new.ss_sp);
        assert_eq!(got.ss_size, new.ss_size);
        assert_eq!(got.ss_flags & SS_DISABLE, 0);
        // restore old
        assert_eq!(
            unsafe { abi_sigaltstack(&old, ptr::null_mut()) },
            0
        );
    }

    #[test]
    fn socket_options_and_sendmsg_recvmsg_with_scm_rights() {
        const AF_UNIX: c_int = 1;
        const SOCK_STREAM: c_int = 1;
        const SOL_SOCKET: c_int = 1;
        const SO_REUSEADDR: c_int = 2;
        const SO_TYPE: c_int = 3;
        const SO_RCVBUF: c_int = 8;
        const SCM_RIGHTS: c_int = 1;
        let mut sv = [0i32; 2];
        assert_eq!(
            unsafe { abi_socketpair(AF_UNIX, SOCK_STREAM, 0, sv.as_mut_ptr()) },
            0,
            "errno={}",
            get_errno()
        );
        let one: c_int = 1;
        assert_eq!(
            unsafe {
                abi_setsockopt(
                    sv[0],
                    SOL_SOCKET,
                    SO_REUSEADDR,
                    &one as *const c_int as *const c_void,
                    4,
                )
            },
            0,
            "errno={}",
            get_errno()
        );
        let mut ty: c_int = 0;
        let mut len: c_int = 4;
        assert_eq!(
            unsafe {
                abi_getsockopt(
                    sv[0],
                    SOL_SOCKET,
                    SO_TYPE,
                    &mut ty as *mut c_int as *mut c_void,
                    &mut len,
                )
            },
            0
        );
        assert_eq!(ty, SOCK_STREAM);
        let mut rcvbuf: c_int = 0;
        len = 4;
        assert_eq!(
            unsafe {
                abi_getsockopt(
                    sv[0],
                    SOL_SOCKET,
                    SO_RCVBUF,
                    &mut rcvbuf as *mut c_int as *mut c_void,
                    &mut len,
                )
            },
            0
        );
        assert!(rcvbuf > 0);

        // sendmsg with an SCM_RIGHTS fd
        let path = tmp_path("scm");
        let cpath = CString::new(path.clone()).unwrap();
        let file_fd = unsafe { abi_open(cpath.as_ptr(), (O_CREAT | O_RDWR) as c_int, 0o600) };
        assert!(file_fd >= 0);
        let data = b"hello";
        let iov = Iovec {
            iov_base: data.as_ptr() as u64,
            iov_len: data.len() as u64,
        };
        let mut ctrl = [0u8; 64];
        unsafe {
            ptr::write_unaligned(ctrl.as_mut_ptr() as *mut usize, 20);
            ptr::write_unaligned(ctrl.as_mut_ptr().add(8) as *mut i32, SOL_SOCKET);
            ptr::write_unaligned(ctrl.as_mut_ptr().add(12) as *mut i32, SCM_RIGHTS);
            ptr::write_unaligned(ctrl.as_mut_ptr().add(16) as *mut i32, file_fd);
        }
        let msg = Msghdr {
            msg_name: 0,
            msg_namelen: 0,
            msg_iov: &iov as *const Iovec as u64,
            msg_iovlen: 1,
            msg_control: ctrl.as_mut_ptr() as u64,
            msg_controllen: 24,
            msg_flags: 0,
        };
        let n = unsafe { abi_sendmsg(sv[0], &msg as *const Msghdr as *mut Msghdr, 0) };
        assert_eq!(n, 5, "sendmsg errno={}", get_errno());

        let mut rbuf = [0u8; 64];
        let riov = Iovec {
            iov_base: rbuf.as_mut_ptr() as u64,
            iov_len: rbuf.len() as u64,
        };
        let mut rctrl = [0u8; 64];
        let mut rmsg = Msghdr {
            msg_name: 0,
            msg_namelen: 0,
            msg_iov: &riov as *const Iovec as u64,
            msg_iovlen: 1,
            msg_control: rctrl.as_mut_ptr() as u64,
            msg_controllen: rctrl.len() as u64,
            msg_flags: 0,
        };
        let n = unsafe { abi_recvmsg(sv[1], &mut rmsg, 0) };
        assert_eq!(n, 5, "recvmsg errno={}", get_errno());
        assert_eq!(&rbuf[..5], b"hello");
        assert!(rmsg.msg_controllen >= 20);
        let cmsg_len = unsafe { ptr::read_unaligned(rctrl.as_ptr() as *const usize) };
        assert_eq!(cmsg_len, 20);
        let recv_level = unsafe { ptr::read_unaligned(rctrl.as_ptr().add(8) as *const i32) };
        let recv_type = unsafe { ptr::read_unaligned(rctrl.as_ptr().add(12) as *const i32) };
        let recv_fd = unsafe { ptr::read_unaligned(rctrl.as_ptr().add(16) as *const i32) };
        assert_eq!(recv_level, SOL_SOCKET);
        assert_eq!(recv_type, SCM_RIGHTS);
        assert!(recv_fd >= 0);

        // received fd must refer to the same file as file_fd
        let mut st1 = [0u8; 128];
        let mut st2 = [0u8; 128];
        assert_eq!(unsafe { abi_fstat(file_fd, st1.as_mut_ptr() as *mut c_void) }, 0);
        assert_eq!(unsafe { abi_fstat(recv_fd, st2.as_mut_ptr() as *mut c_void) }, 0);
        let st1 = unsafe { ptr::read_unaligned(st1.as_ptr() as *const StatArm64) };
        let st2 = unsafe { ptr::read_unaligned(st2.as_ptr() as *const StatArm64) };
        assert_eq!(st1.st_ino, st2.st_ino);

        close_fd(recv_fd);
        close_fd(file_fd);
        close_fd(sv[0]);
        close_fd(sv[1]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn poll_ppoll_pselect_and_pipe2_flags() {
        const POLLIN: i16 = 1;
        let mut fds = [0i32; 2];
        assert_eq!(
            unsafe { abi_pipe2(fds.as_mut_ptr(), (O_CLOEXEC | O_NONBLOCK) as c_int) },
            0
        );
        // fcntl sees translated flags (O_NONBLOCK / FD_CLOEXEC)
        let fl = unsafe { abi_fcntl(fds[0], F_GETFL, 0) };
        assert!(fl >= 0);
        assert_ne!((fl as u32) & O_NONBLOCK, 0);
        let fdfl = unsafe { abi_fcntl(fds[0], F_GETFD, 0) };
        assert_eq!(fdfl & FD_CLOEXEC, FD_CLOEXEC);

        let mut pfd = [PollFd { fd: fds[0], events: POLLIN, revents: 0 }];
        // nonblocking empty pipe -> poll timeout 0 returns 0
        assert_eq!(unsafe { abi_poll(pfd.as_mut_ptr(), 1, 0) }, 0);
        assert_eq!(raw_write(fds[1], b"z"), 1);
        let r = unsafe { abi_poll(pfd.as_mut_ptr(), 1, 1000) };
        assert_eq!(r, 1, "errno={}", get_errno());
        assert_eq!(pfd[0].revents & POLLIN, POLLIN);

        // ppoll with timeout
        let ts = Timespec { tv_sec: 0, tv_nsec: 200_000_000 };
        assert_eq!(
            unsafe { abi_ppoll(pfd.as_mut_ptr(), 1, &ts, ptr::null()) },
            1
        );

        // pselect on the same readable pipe, with a non-null empty sigmask
        let mut rfds = [0u64; 16];
        rfds[(fds[0] / 64) as usize] |= 1u64 << (fds[0] % 64);
        let zero = Timespec { tv_sec: 0, tv_nsec: 0 };
        let mask: u64 = 0;
        let n = unsafe {
            abi_pselect(
                fds[0] + 1,
                rfds.as_mut_ptr() as *mut c_void,
                ptr::null_mut(),
                ptr::null_mut(),
                &zero,
                &mask,
            )
        };
        assert_eq!(n, 1, "errno={}", get_errno());
        assert_ne!(rfds[(fds[0] / 64) as usize] & (1u64 << (fds[0] % 64)), 0);

        close_fd(fds[0]);
        close_fd(fds[1]);
    }

    #[test]
    fn eventfd_timerfd_and_inotify() {
        // eventfd write/read semantics
        let efd = unsafe { abi_eventfd(0, (EFD_CLOEXEC | EFD_NONBLOCK) as c_int) };
        assert!(efd >= 0, "errno={}", get_errno());
        clear_errno();
        let mut v = 0u64;
        assert_eq!(unsafe { abi_eventfd_read(efd, &mut v) }, -1);
        assert_eq!(get_errno(), EAGAIN);
        assert_eq!(unsafe { abi_eventfd_write(efd, 7) }, 0);
        assert_eq!(unsafe { abi_eventfd_read(efd, &mut v) }, 0);
        assert_eq!(v, 7);
        close_fd(efd);

        // timerfd create/settime/gettime
        let tfd = unsafe {
            abi_timerfd_create(1 /* CLOCK_MONOTONIC */, (TFD_CLOEXEC | TFD_NONBLOCK) as c_int)
        };
        assert!(tfd >= 0, "errno={}", get_errno());
        let new = Itimerspec {
            it_interval: Timespec { tv_sec: 0, tv_nsec: 0 },
            it_value: Timespec { tv_sec: 0, tv_nsec: 50_000_000 },
        };
        let mut old = Itimerspec::default();
        assert_eq!(unsafe { abi_timerfd_settime(tfd, 0, &new, &mut old) }, 0);
        let mut cur = Itimerspec::default();
        assert_eq!(unsafe { abi_timerfd_gettime(tfd, &mut cur) }, 0);
        assert!(cur.it_value.tv_sec >= 0 && cur.it_value.tv_nsec >= 0);
        close_fd(tfd);

        // inotify_init1 + add watch + event
        let dir = tmp_path("inotify");
        std::fs::create_dir(&dir).unwrap();
        let ifd = unsafe { abi_inotify_init1((IN_CLOEXEC | IN_NONBLOCK) as c_int) };
        assert!(ifd >= 0, "errno={}", get_errno());
        let cdir = CString::new(dir.clone()).unwrap();
        let wd = unsafe { abi_inotify_add_watch(ifd, cdir.as_ptr(), IN_CREATE) };
        assert!(wd >= 0, "errno={}", get_errno());
        let fpath = CString::new(format!("{dir}/new.txt")).unwrap();
        let nfd = unsafe { abi_open(fpath.as_ptr(), (O_CREAT | O_RDWR) as c_int, 0o600) };
        assert!(nfd >= 0);
        close_fd(nfd);
        let mut evbuf = [0u8; 4096];
        let n = raw_read(ifd, &mut evbuf);
        assert!(n >= 16, "inotify read n={n} errno={}", get_errno());
        let ev_wd = unsafe { ptr::read_unaligned(evbuf.as_ptr() as *const i32) };
        let ev_mask = unsafe { ptr::read_unaligned(evbuf.as_ptr().add(4) as *const u32) };
        assert_eq!(ev_wd, wd);
        assert_ne!(ev_mask & IN_CREATE, 0);
        assert_eq!(unsafe { abi_inotify_rm_watch(ifd, wd) }, 0);
        close_fd(ifd);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prctl_set_name_and_arm64_only_option() {
        let mut old = [0u8; 16];
        assert_eq!(
            unsafe { abi_prctl(PR_GET_NAME, old.as_mut_ptr() as u64, 0, 0, 0) },
            0
        );
        let name = b"tachyonabi";
        let mut nm = [0u8; 16];
        nm[..name.len()].copy_from_slice(name);
        assert_eq!(
            unsafe { abi_prctl(PR_SET_NAME, nm.as_ptr() as u64, 0, 0, 0) },
            0,
            "errno={}",
            get_errno()
        );
        let mut got = [0u8; 16];
        assert_eq!(
            unsafe { abi_prctl(PR_GET_NAME, got.as_mut_ptr() as u64, 0, 0, 0) },
            0
        );
        assert_eq!(&got[..name.len()], name);
        // restore old name
        assert_eq!(
            unsafe { abi_prctl(PR_SET_NAME, old.as_ptr() as u64, 0, 0, 0) },
            0
        );
        // arm64-only prctl rejected with EINVAL
        clear_errno();
        assert_eq!(
            unsafe { abi_prctl(PR_GET_TAGGED_ADDR_CTRL, 0, 0, 0, 0) },
            -1
        );
        assert_eq!(get_errno(), EINVAL);
    }

    fn load_addr_stub(addr: u64) -> Vec<u32> {
        let mut code = vec![0xD280_0000 | (((addr & 0xffff) as u32) << 5) | 9];
        for hw in 1..4u32 {
            let imm = ((addr >> (16 * hw)) & 0xffff) as u32;
            code.push(0xF280_0000 | (hw << 21) | (imm << 5) | 9);
        }
        // br x9
        code.push(0xD61F_0120);
        code
    }

    #[test]
    fn guest_machine_calls_abi_wrappers() {
        use tachyon_core::Machine;

        // __errno through the translated guest -> host call mechanism
        let addr = lookup("__errno").unwrap();
        let code = load_addr_stub(addr);
        let lo = code.as_ptr() as u64;
        let hi = lo + 4 * code.len() as u64;
        let mut m = Machine::new(move |a| a >= lo && a < hi);
        let r = m.call(lo, [0; 8], [0; 8], &[]).unwrap();
        assert_eq!(r.x0, errno_ptr() as u64);

        // uname: guest passes a buffer pointer in x0, wrapper rewrites machine
        let addr = lookup("uname").unwrap();
        let code = load_addr_stub(addr);
        let lo = code.as_ptr() as u64;
        let hi = lo + 4 * code.len() as u64;
        let mut m = Machine::new(move |a| a >= lo && a < hi);
        let mut uts = [0u8; 390];
        let mut x = [0u64; 8];
        x[0] = uts.as_mut_ptr() as u64;
        let r = m.call(lo, x, [0; 8], &[]).unwrap();
        assert_eq!(r.x0 as u32, 0);
        let mach = unsafe { std::ffi::CStr::from_ptr(uts.as_ptr().add(4 * 65) as *const c_char) };
        assert_eq!(mach.to_str().unwrap(), "aarch64");

        // open failure: guest sees -1 in w0 and host errno is set
        let addr = lookup("open").unwrap();
        let code = load_addr_stub(addr);
        let lo = code.as_ptr() as u64;
        let hi = lo + 4 * code.len() as u64;
        let mut m = Machine::new(move |a| a >= lo && a < hi);
        let p = CString::new(tmp_path("guest-missing")).unwrap();
        clear_errno();
        let mut x = [0u64; 8];
        x[0] = p.as_ptr() as u64;
        x[1] = O_RDONLY as u64;
        x[2] = 0;
        let r = m.call(lo, x, [0; 8], &[]).unwrap();
        assert_eq!(r.x0 as u32, 0xffff_ffff);
        assert_eq!(get_errno(), ENOENT);
    }

}
