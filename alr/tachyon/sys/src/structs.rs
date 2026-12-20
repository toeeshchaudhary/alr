//! Kernel-ABI structure layouts and converters for arm64 <-> x86-64.
//!
//! All converters operate on raw pointers with `read_unaligned`/`write_unaligned`
//! so they do not require the guest pointer to be naturally aligned (the arm64
//! kernel uses copy_{to,from}_user and accepts unaligned userspace buffers).
//!
//! Layouts were checked against the Android/Linux uapi headers (arm64 and
//! x86-64) and are asserted in the unit tests below.

use core::mem::size_of;
use core::ptr;

use crate::flags::{
    arm64_open_flags_to_x86, arm64_prot_to_x86, x86_open_flags_to_arm64,
};

#[inline(always)]
unsafe fn copy_bytes(src: *const u8, dst: *mut u8, len: usize) {
    ptr::copy(src, dst, len)
}

// ---------------------------------------------------------------------------
// stat / statx
// ---------------------------------------------------------------------------

/// arm64 `struct stat` (asm-generic/stat.h, 128 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatArm64 {
    pub st_dev: u64,
    pub st_ino: u64,
    pub st_mode: u32,
    pub st_nlink: u32,
    pub st_uid: u32,
    pub st_gid: u32,
    pub st_rdev: u64,
    pub __pad1: u64,
    pub st_size: i64,
    pub st_blksize: i32,
    pub __pad2: i32,
    pub st_blocks: i64,
    pub st_atime: i64,
    pub st_atime_nsec: u64,
    pub st_mtime: i64,
    pub st_mtime_nsec: u64,
    pub st_ctime: i64,
    pub st_ctime_nsec: u64,
    pub __unused4: u32,
    pub __unused5: u32,
}

/// x86-64 `struct stat` (asm/stat.h, 144 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatX86 {
    pub st_dev: u64,
    pub st_ino: u64,
    pub st_nlink: u64,
    pub st_mode: u32,
    pub st_uid: u32,
    pub st_gid: u32,
    pub __pad0: u32,
    pub st_rdev: u64,
    pub st_size: i64,
    pub st_blksize: i64,
    pub st_blocks: i64,
    pub st_atime: u64,
    pub st_atime_nsec: u64,
    pub st_mtime: u64,
    pub st_mtime_nsec: u64,
    pub st_ctime: u64,
    pub st_ctime_nsec: u64,
    pub __unused: [i64; 3],
}

/// Convert an arm64 `struct stat` buffer to x86-64 `struct stat`.
///
/// # Safety
/// `src` must point to a readable 128-byte buffer and `dst` to a writable
/// 144-byte buffer (they may not overlap unless `src == dst`, which is not
/// possible here because the sizes differ).
#[inline]
pub unsafe fn stat_arm64_to_x86(src: *const StatArm64, dst: *mut StatX86) {
    let s = ptr::read_unaligned(src);
    let d = StatX86 {
        st_dev: s.st_dev,
        st_ino: s.st_ino,
        st_nlink: s.st_nlink as u64,
        st_mode: s.st_mode,
        st_uid: s.st_uid,
        st_gid: s.st_gid,
        __pad0: 0,
        st_rdev: s.st_rdev,
        st_size: s.st_size,
        st_blksize: s.st_blksize as i64,
        st_blocks: s.st_blocks,
        st_atime: s.st_atime as u64,
        st_atime_nsec: s.st_atime_nsec,
        st_mtime: s.st_mtime as u64,
        st_mtime_nsec: s.st_mtime_nsec,
        st_ctime: s.st_ctime as u64,
        st_ctime_nsec: s.st_ctime_nsec,
        __unused: [0; 3],
    };
    ptr::write_unaligned(dst, d);
}

/// Convert x86-64 `struct stat` to arm64 `struct stat`.
///
/// # Safety
/// `src` must point to a readable 144-byte buffer and `dst` to a writable
/// 128-byte buffer.
#[inline]
pub unsafe fn stat_x86_to_arm64(src: *const StatX86, dst: *mut StatArm64) {
    let s = ptr::read_unaligned(src);
    let d = StatArm64 {
        st_dev: s.st_dev,
        st_ino: s.st_ino,
        st_mode: s.st_mode,
        st_nlink: s.st_nlink as u32,
        st_uid: s.st_uid,
        st_gid: s.st_gid,
        st_rdev: s.st_rdev,
        __pad1: 0,
        st_size: s.st_size,
        st_blksize: s.st_blksize as i32,
        __pad2: 0,
        st_blocks: s.st_blocks,
        st_atime: s.st_atime as i64,
        st_atime_nsec: s.st_atime_nsec,
        st_mtime: s.st_mtime as i64,
        st_mtime_nsec: s.st_mtime_nsec,
        st_ctime: s.st_ctime as i64,
        st_ctime_nsec: s.st_ctime_nsec,
        __unused4: 0,
        __unused5: 0,
    };
    ptr::write_unaligned(dst, d);
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatxTimestamp {
    pub tv_sec: i64,
    pub tv_nsec: u32,
    pub __reserved: i32,
}

/// `struct statx` (linux/stat.h, 256 bytes on every architecture).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Statx {
    pub stx_mask: u32,
    pub stx_blksize: u32,
    pub stx_attributes: u64,
    pub stx_nlink: u32,
    pub stx_uid: u32,
    pub stx_gid: u32,
    pub stx_mode: u16,
    pub __spare0: [u16; 1],
    pub stx_ino: u64,
    pub stx_size: u64,
    pub stx_blocks: u64,
    pub stx_attributes_mask: u64,
    pub stx_atime: StatxTimestamp,
    pub stx_btime: StatxTimestamp,
    pub stx_ctime: StatxTimestamp,
    pub stx_mtime: StatxTimestamp,
    pub stx_rdev_major: u32,
    pub stx_rdev_minor: u32,
    pub stx_dev_major: u32,
    pub stx_dev_minor: u32,
    pub stx_mnt_id: u64,
    pub stx_dio_mem_align: u32,
    pub stx_dio_offset_align: u32,
    pub stx_subvol: u64,
    pub stx_atomic_write_unit_min: u32,
    pub stx_atomic_write_unit_max: u32,
    pub stx_atomic_write_segments_max: u32,
    pub __spare1: [u32; 1],
    pub __spare3: [u64; 9],
}

/// statx has the same layout on arm64 and x86-64; this is a checked copy.
///
/// # Safety
/// Both pointers must be valid for 256 bytes.
#[inline]
pub unsafe fn statx_arm64_to_x86(src: *const Statx, dst: *mut Statx) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Statx>());
}

/// Reverse of [`statx_arm64_to_x86`].
///
/// # Safety
/// Both pointers must be valid for 256 bytes.
#[inline]
pub unsafe fn statx_x86_to_arm64(src: *const Statx, dst: *mut Statx) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Statx>());
}

// ---------------------------------------------------------------------------
// time structs, rlimit, sysinfo, utsname
// ---------------------------------------------------------------------------

/// `struct timespec` / `__kernel_timespec`: 64-bit seconds + 64-bit nanoseconds
/// on both arm64 and x86-64 (16 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timespec {
    pub tv_sec: i64,
    pub tv_nsec: i64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timeval {
    pub tv_sec: i64,
    pub tv_usec: i64,
}

#[inline]
pub unsafe fn timespec_arm64_to_x86(src: *const Timespec, dst: *mut Timespec) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Timespec>());
}

#[inline]
pub unsafe fn timespec_x86_to_arm64(src: *const Timespec, dst: *mut Timespec) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Timespec>());
}

#[inline]
pub unsafe fn timeval_arm64_to_x86(src: *const Timeval, dst: *mut Timeval) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Timeval>());
}

#[inline]
pub unsafe fn timeval_x86_to_arm64(src: *const Timeval, dst: *mut Timeval) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Timeval>());
}

/// `struct rlimit` / `struct rlimit64` (16 bytes on both 64-bit ABIs).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rlimit {
    pub rlim_cur: u64,
    pub rlim_max: u64,
}

#[inline]
pub unsafe fn rlimit_arm64_to_x86(src: *const Rlimit, dst: *mut Rlimit) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Rlimit>());
}

#[inline]
pub unsafe fn rlimit_x86_to_arm64(src: *const Rlimit, dst: *mut Rlimit) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Rlimit>());
}

/// `struct sysinfo` (linux/sysinfo.h, 112 bytes on both 64-bit ABIs).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sysinfo {
    pub uptime: i64,
    pub loads: [u64; 3],
    pub totalram: u64,
    pub freeram: u64,
    pub sharedram: u64,
    pub bufferram: u64,
    pub totalswap: u64,
    pub freeswap: u64,
    pub procs: u16,
    pub pad: u16,
    pub totalhigh: u64,
    pub freehigh: u64,
    pub mem_unit: u32,
}

#[inline]
pub unsafe fn sysinfo_arm64_to_x86(src: *const Sysinfo, dst: *mut Sysinfo) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Sysinfo>());
}

#[inline]
pub unsafe fn sysinfo_x86_to_arm64(src: *const Sysinfo, dst: *mut Sysinfo) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Sysinfo>());
}

/// `struct new_utsname` (6 x 65 bytes = 390 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Utsname {
    pub sysname: [u8; 65],
    pub nodename: [u8; 65],
    pub release: [u8; 65],
    pub version: [u8; 65],
    pub machine: [u8; 65],
    pub domainname: [u8; 65],
}

impl Default for Utsname {
    fn default() -> Self {
        Self {
            sysname: [0; 65],
            nodename: [0; 65],
            release: [0; 65],
            version: [0; 65],
            machine: [0; 65],
            domainname: [0; 65],
        }
    }
}

#[inline]
pub unsafe fn utsname_arm64_to_x86(src: *const Utsname, dst: *mut Utsname) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Utsname>());
}

#[inline]
pub unsafe fn utsname_x86_to_arm64(src: *const Utsname, dst: *mut Utsname) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Utsname>());
}

// ---------------------------------------------------------------------------
// epoll_event (packed on x86-64!)
// ---------------------------------------------------------------------------

/// arm64 `struct epoll_event`: `{ u32 events; 4 bytes padding; u64 data; }`
/// (16 bytes, data at offset 8).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EpollEventArm64 {
    pub events: u32,
    pub _pad: u32,
    pub data: u64,
}

/// x86-64 `struct epoll_event`: packed, 12 bytes (data at offset 4).
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct EpollEventX86 {
    pub events: u32,
    pub data: u64,
}

impl Default for EpollEventX86 {
    fn default() -> Self {
        Self { events: 0, data: 0 }
    }
}

#[inline]
pub unsafe fn epoll_event_arm64_to_x86(src: *const EpollEventArm64, dst: *mut EpollEventX86) {
    let s = src as *const u8;
    let events = ptr::read_unaligned(s as *const u32);
    let data = ptr::read_unaligned(s.add(8) as *const u64);
    ptr::write_unaligned(dst as *mut u32, events);
    ptr::write_unaligned((dst as *mut u8).add(4) as *mut u64, data);
}

#[inline]
pub unsafe fn epoll_event_x86_to_arm64(src: *const EpollEventX86, dst: *mut EpollEventArm64) {
    let s = src as *const u8;
    let events = ptr::read_unaligned(s as *const u32);
    let data = ptr::read_unaligned(s.add(4) as *const u64);
    ptr::write_unaligned(
        dst,
        EpollEventArm64 {
            events,
            _pad: 0,
            data,
        },
    );
}

/// Convert `n` arm64 epoll events to x86-64 event array.
/// Safe for in-place conversion (16-byte -> 12-byte shrink) in addition to
/// separate buffers.
///
/// # Safety
/// `src` must be readable for `n * 16` bytes and `dst` writable for `n * 12`.
#[inline]
pub unsafe fn epoll_events_arm64_to_x86(
    src: *const EpollEventArm64,
    dst: *mut EpollEventX86,
    n: usize,
) {
    let s = src as *const u8;
    let d = dst as *mut u8;
    let mut i = 0;
    while i < n {
        let events = ptr::read_unaligned(s.add(i * 16) as *const u32);
        let data = ptr::read_unaligned(s.add(i * 16 + 8) as *const u64);
        ptr::write_unaligned(d.add(i * 12) as *mut u32, events);
        ptr::write_unaligned(d.add(i * 12 + 4) as *mut u64, data);
        i += 1;
    }
}

/// Convert `n` x86-64 epoll events into an arm64 event array.
/// Buffers must not overlap; use [`epoll_events_x86_inplace_expand`] when
/// expanding a host result in the guest buffer.
///
/// # Safety
/// `src` must be readable for `n * 12` bytes and `dst` writable for `n * 16`.
#[inline]
pub unsafe fn epoll_events_x86_to_arm64(
    src: *const EpollEventX86,
    dst: *mut EpollEventArm64,
    n: usize,
) {
    let s = src as *const u8;
    let d = dst as *mut u8;
    let mut i = 0;
    while i < n {
        let events = ptr::read_unaligned(s.add(i * 12) as *const u32);
        let data = ptr::read_unaligned(s.add(i * 12 + 4) as *const u64);
        ptr::write_unaligned(d.add(i * 16) as *mut u32, events);
        ptr::write_unaligned(d.add(i * 16 + 4) as *mut u32, 0);
        ptr::write_unaligned(d.add(i * 16 + 8) as *mut u64, data);
        i += 1;
    }
}

/// Expand `n` packed x86-64 epoll events to arm64 layout in place.
/// The host kernel writes packed events into the guest's larger arm64 buffer
/// (capacity >= n * 16), so expanding backwards never clobbers unread input.
///
/// # Safety
/// `buf` must be valid for reads of `n * 12` bytes and writes of `n * 16`
/// bytes (i.e. the guest passed an arm64-sized array).
#[inline]
pub unsafe fn epoll_events_x86_inplace_expand(buf: *mut u8, n: usize) {
    let mut i = n;
    while i > 0 {
        i -= 1;
        let s = buf.add(i * 12);
        let events = ptr::read_unaligned(s as *const u32);
        let data = ptr::read_unaligned(s.add(4) as *const u64);
        let d = buf.add(i * 16);
        ptr::write_unaligned(d as *mut u32, events);
        ptr::write_unaligned(d.add(4) as *mut u32, 0);
        ptr::write_unaligned(d.add(8) as *mut u64, data);
    }
}

// ---------------------------------------------------------------------------
// msghdr / cmsghdr / iovec
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Iovec {
    pub iov_base: u64,
    pub iov_len: u64,
}

/// Kernel `struct user_msghdr` / libc `struct msghdr` (56 bytes on both).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Msghdr {
    pub msg_name: u64,
    pub msg_namelen: i32,
    pub msg_iov: u64,
    pub msg_iovlen: u64,
    pub msg_control: u64,
    pub msg_controllen: u64,
    pub msg_flags: u32,
}

/// `struct cmsghdr` (16 bytes on both 64-bit ABIs; cmsg_len is size_t).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cmsghdr {
    pub cmsg_len: usize,
    pub cmsg_level: i32,
    pub cmsg_type: i32,
}

pub const CMSG_ALIGNMENT: usize = core::mem::size_of::<usize>();
pub const CMSG_ALIGN: usize = core::mem::align_of::<usize>();

#[inline]
pub const fn cmsg_align(len: usize) -> usize {
    (len + CMSG_ALIGN - 1) & !(CMSG_ALIGN - 1)
}

/// msghdr layout is identical on arm64 and x86-64. Always deep-copy through a
/// temp when the guest pointer must not be modified (e.g. sendmsg).
///
/// # Safety
/// Both pointers must be valid for 56 bytes.
#[inline]
pub unsafe fn msghdr_arm64_to_x86(src: *const Msghdr, dst: *mut Msghdr) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Msghdr>());
}

#[inline]
pub unsafe fn msghdr_x86_to_arm64(src: *const Msghdr, dst: *mut Msghdr) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Msghdr>());
}

/// # Safety
/// Both pointers must be valid for 16 bytes.
#[inline]
pub unsafe fn cmsghdr_arm64_to_x86(src: *const Cmsghdr, dst: *mut Cmsghdr) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Cmsghdr>());
}

#[inline]
pub unsafe fn cmsghdr_x86_to_arm64(src: *const Cmsghdr, dst: *mut Cmsghdr) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Cmsghdr>());
}

/// First cmsghdr in a control buffer, or `None` if the buffer is too small.
///
/// # Safety
/// `control` must be readable for `controllen` bytes.
#[inline]
pub unsafe fn cmsg_first(control: *const u8, controllen: usize) -> Option<*const Cmsghdr> {
    if controllen < size_of::<Cmsghdr>() || control.is_null() {
        return None;
    }
    let c = control as *const Cmsghdr;
    let len = ptr::read_unaligned(c).cmsg_len;
    if len < size_of::<Cmsghdr>() || len > controllen {
        return None;
    }
    Some(c)
}

/// Next cmsghdr after `prev` inside `control`..`control+controllen`.
///
/// # Safety
/// `prev` must point into the same readable buffer.
#[inline]
pub unsafe fn cmsg_next(
    prev: *const Cmsghdr,
    control: *const u8,
    controllen: usize,
) -> Option<*const Cmsghdr> {
    let prev_len = ptr::read_unaligned(prev).cmsg_len;
    let next = (prev as *const u8).add(cmsg_align(prev_len));
    let end = control.add(controllen);
    if next >= end || (end as usize - next as usize) < size_of::<Cmsghdr>() {
        return None;
    }
    let c = next as *const Cmsghdr;
    let len = ptr::read_unaligned(c).cmsg_len;
    if len < size_of::<Cmsghdr>() || len > (end as usize - next as usize) {
        return None;
    }
    Some(c)
}

// ---------------------------------------------------------------------------
// flock
// ---------------------------------------------------------------------------

/// `struct flock` (32 bytes on both 64-bit ABIs; same field offsets).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flock {
    pub l_type: i16,
    pub l_whence: i16,
    pub l_start: i64,
    pub l_len: i64,
    pub l_pid: i32,
}

#[inline]
pub unsafe fn flock_arm64_to_x86(src: *const Flock, dst: *mut Flock) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Flock>());
}

#[inline]
pub unsafe fn flock_x86_to_arm64(src: *const Flock, dst: *mut Flock) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Flock>());
}

// ---------------------------------------------------------------------------
// clone_args / futex_waitv / open_how
// ---------------------------------------------------------------------------

/// `struct clone_args` (linux/sched.h, 88 bytes; layout is arch-independent).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CloneArgs {
    pub flags: u64,
    pub pidfd: u64,
    pub child_tid: u64,
    pub parent_tid: u64,
    pub exit_signal: u64,
    pub stack: u64,
    pub stack_size: u64,
    pub tls: u64,
    pub set_tid: u64,
    pub set_tid_size: u64,
    pub cgroup: u64,
}

#[inline]
pub unsafe fn clone_args_arm64_to_x86(src: *const CloneArgs, dst: *mut CloneArgs) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<CloneArgs>());
}

#[inline]
pub unsafe fn clone_args_x86_to_arm64(src: *const CloneArgs, dst: *mut CloneArgs) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<CloneArgs>());
}

/// `struct futex_waitv` (24 bytes; arch-independent).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FutexWaitv {
    pub val: u64,
    pub uaddr: u64,
    pub flags: u32,
    pub __reserved: u32,
}

#[inline]
pub unsafe fn futex_waitv_arm64_to_x86(src: *const FutexWaitv, dst: *mut FutexWaitv) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<FutexWaitv>());
}

#[inline]
pub unsafe fn futex_waitv_x86_to_arm64(src: *const FutexWaitv, dst: *mut FutexWaitv) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<FutexWaitv>());
}

/// `struct open_how` (24 bytes); `flags` needs open-flag translation.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenHow {
    pub flags: u64,
    pub mode: u64,
    pub resolve: u64,
}

/// # Safety
/// Both pointers must be valid for 24 bytes.
#[inline]
pub unsafe fn open_how_arm64_to_x86(src: *const OpenHow, dst: *mut OpenHow) {
    let s = ptr::read_unaligned(src);
    let d = OpenHow {
        flags: arm64_open_flags_to_x86(s.flags as u32) as u64 | (s.flags & !0xffff_ffff),
        mode: s.mode,
        resolve: s.resolve,
    };
    ptr::write_unaligned(dst, d);
}

#[inline]
pub unsafe fn open_how_x86_to_arm64(src: *const OpenHow, dst: *mut OpenHow) {
    let s = ptr::read_unaligned(src);
    let d = OpenHow {
        flags: x86_open_flags_to_arm64(s.flags as u32) as u64 | (s.flags & !0xffff_ffff),
        mode: s.mode,
        resolve: s.resolve,
    };
    ptr::write_unaligned(dst, d);
}

// ---------------------------------------------------------------------------
// rseq
// ---------------------------------------------------------------------------

/// `struct rseq_cs` (32 bytes, 32-byte aligned).
#[repr(C, align(32))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RseqCs {
    pub version: u32,
    pub flags: u32,
    pub start_ip: u64,
    pub post_commit_offset: u64,
    pub abort_ip: u64,
}

/// `struct rseq` (32 bytes, 32-byte aligned). Same layout on arm64/x86-64.
#[repr(C, align(32))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rseq {
    pub cpu_id_start: u32,
    pub cpu_id: u32,
    pub rseq_cs: u64,
    pub flags: u32,
    pub node_id: u32,
    pub mm_cid: u32,
    pub _pad: [u8; 4],
}

#[inline]
pub unsafe fn rseq_arm64_to_x86(src: *const Rseq, dst: *mut Rseq) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Rseq>());
}

#[inline]
pub unsafe fn rseq_x86_to_arm64(src: *const Rseq, dst: *mut Rseq) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<Rseq>());
}

#[inline]
pub unsafe fn rseq_cs_arm64_to_x86(src: *const RseqCs, dst: *mut RseqCs) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<RseqCs>());
}

#[inline]
pub unsafe fn rseq_cs_x86_to_arm64(src: *const RseqCs, dst: *mut RseqCs) {
    copy_bytes(src as *const u8, dst as *mut u8, size_of::<RseqCs>());
}

// ---------------------------------------------------------------------------
// dirent64 (getdents64)
// ---------------------------------------------------------------------------

/// Byte offsets and structural size of `struct linux_dirent64`.
pub const DIRENT64_INO_OFF: usize = 0;
pub const DIRENT64_OFF_OFF: usize = 8;
pub const DIRENT64_RECLEN_OFF: usize = 16;
pub const DIRENT64_TYPE_OFF: usize = 18;
pub const DIRENT64_NAME_OFF: usize = 19;
/// Minimum (and unaligned header) size of a dirent64 record.
pub const DIRENT64_HEADER_SIZE: usize = 19;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dirent64Entry {
    pub d_ino: u64,
    pub d_off: i64,
    pub d_reclen: u16,
    pub d_type: u8,
    pub name_ptr: u64,
    pub name_len: usize,
}

/// Read one dirent64 header from raw bytes.
///
/// # Safety
/// `p` must be readable for at least 19 bytes.
#[inline]
pub unsafe fn dirent64_decode(p: *const u8) -> Dirent64Entry {
    let d_ino = ptr::read_unaligned(p.add(DIRENT64_INO_OFF) as *const u64);
    let d_off = ptr::read_unaligned(p.add(DIRENT64_OFF_OFF) as *const i64);
    let d_reclen = ptr::read_unaligned(p.add(DIRENT64_RECLEN_OFF) as *const u16);
    let d_type = *p.add(DIRENT64_TYPE_OFF);
    let name_len = (d_reclen as usize).saturating_sub(DIRENT64_NAME_OFF);
    Dirent64Entry {
        d_ino,
        d_off,
        d_reclen,
        d_type,
        name_ptr: p.add(DIRENT64_NAME_OFF) as usize as u64,
        name_len,
    }
}

/// Iterate one record out of a getdents64 buffer. Returns the next offset via
/// `offset` or `None` when the buffer is exhausted or malformed.
///
/// # Safety
/// `buf` must be readable for `len` bytes.
#[inline]
pub unsafe fn dirent64_next(
    buf: *const u8,
    len: usize,
    offset: &mut usize,
) -> Option<Dirent64Entry> {
    if *offset + DIRENT64_HEADER_SIZE > len {
        return None;
    }
    let p = buf.add(*offset);
    let e = dirent64_decode(p);
    let reclen = e.d_reclen as usize;
    if reclen < DIRENT64_HEADER_SIZE || *offset + reclen > len {
        return None;
    }
    *offset += reclen;
    // d_reclen includes the NUL terminator; expose the name without trailing NULs.
    let mut name_len = e.name_len;
    while name_len > 0 && *p.add(DIRENT64_NAME_OFF + name_len - 1) == 0 {
        name_len -= 1;
    }
    Some(Dirent64Entry { name_len, ..e })
}

/// Validate every record in a getdents64 buffer.
///
/// # Safety
/// `buf` must be readable for `len` bytes.
pub unsafe fn dirent64_validate(buf: *const u8, len: usize) -> bool {
    let mut off = 0usize;
    while off < len {
        if off + DIRENT64_HEADER_SIZE > len {
            return false;
        }
        let reclen = ptr::read_unaligned(buf.add(off + DIRENT64_RECLEN_OFF) as *const u16) as usize;
        if reclen < DIRENT64_HEADER_SIZE || off + reclen > len {
            return false;
        }
        off += reclen;
    }
    true
}

/// linux_dirent64 layout is identical on arm64 and x86-64; this copies and
/// validates the record stream byte-for-byte.
///
/// # Safety
/// `src` readable and `dst` writable for `len` bytes.
pub unsafe fn dirent64_arm64_to_x86(src: *const u8, dst: *mut u8, len: usize) -> bool {
    if !dirent64_validate(src, len) {
        return false;
    }
    copy_bytes(src, dst, len);
    true
}

#[inline]
pub unsafe fn dirent64_x86_to_arm64(src: *const u8, dst: *mut u8, len: usize) -> bool {
    dirent64_arm64_to_x86(src, dst, len)
}

// ---------------------------------------------------------------------------
// misc small converters / validation helpers
// ---------------------------------------------------------------------------

/// Prot translation is re-exported for handlers operating on raw pointers.
#[inline]
pub const fn prot_arm64_to_x86(prot: u32) -> u32 {
    arm64_prot_to_x86(prot)
}

// compile-time size checks for layouts used without a runtime test
const _: () = {
    assert!(size_of::<StatArm64>() == 128);
    assert!(size_of::<StatX86>() == 144);
    assert!(size_of::<Statx>() == 256);
    assert!(size_of::<Timespec>() == 16);
    assert!(size_of::<Timeval>() == 16);
    assert!(size_of::<Rlimit>() == 16);
    assert!(size_of::<Sysinfo>() == 112);
    assert!(size_of::<Utsname>() == 390);
    assert!(size_of::<EpollEventArm64>() == 16);
    assert!(size_of::<EpollEventX86>() == 12);
    assert!(size_of::<Msghdr>() == 56);
    assert!(size_of::<Cmsghdr>() == 16);
    assert!(size_of::<Flock>() == 32);
    assert!(size_of::<CloneArgs>() == 88);
    assert!(size_of::<FutexWaitv>() == 24);
    assert!(size_of::<OpenHow>() == 24);
    assert!(size_of::<Rseq>() == 32);
    assert!(size_of::<RseqCs>() == 32);
};

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::offset_of;

    #[test]
    fn layout_offsets() {
        // arm64 stat verified against asm-generic/stat.h with clang
        assert_eq!(offset_of!(StatArm64, st_dev), 0);
        assert_eq!(offset_of!(StatArm64, st_mode), 16);
        assert_eq!(offset_of!(StatArm64, st_rdev), 32);
        assert_eq!(offset_of!(StatArm64, st_size), 48);
        assert_eq!(offset_of!(StatArm64, st_blksize), 56);
        assert_eq!(offset_of!(StatArm64, st_blocks), 64);
        assert_eq!(offset_of!(StatArm64, st_atime), 72);
        assert_eq!(offset_of!(StatArm64, st_ctime_nsec), 112);
        assert_eq!(offset_of!(StatArm64, __unused4), 120);

        // x86-64 stat verified against asm-x86/asm/stat.h with clang
        assert_eq!(offset_of!(StatX86, st_dev), 0);
        assert_eq!(offset_of!(StatX86, st_ino), 8);
        assert_eq!(offset_of!(StatX86, st_nlink), 16);
        assert_eq!(offset_of!(StatX86, st_mode), 24);
        assert_eq!(offset_of!(StatX86, st_rdev), 40);
        assert_eq!(offset_of!(StatX86, st_size), 48);
        assert_eq!(offset_of!(StatX86, st_blocks), 64);
        assert_eq!(offset_of!(StatX86, st_atime), 72);
        assert_eq!(offset_of!(StatX86, __unused), 120);

        assert_eq!(offset_of!(Statx, stx_attributes), 8);
        assert_eq!(offset_of!(Statx, stx_ino), 32);
        assert_eq!(offset_of!(Statx, stx_atime), 64);
        assert_eq!(offset_of!(Statx, stx_mtime), 112);
        assert_eq!(offset_of!(Statx, stx_mnt_id), 144);
        assert_eq!(offset_of!(Statx, __spare3), 184);

        assert_eq!(offset_of!(Sysinfo, loads), 8);
        assert_eq!(offset_of!(Sysinfo, totalram), 32);
        assert_eq!(offset_of!(Sysinfo, procs), 80);
        assert_eq!(offset_of!(Sysinfo, totalhigh), 88);
        assert_eq!(offset_of!(Sysinfo, mem_unit), 104);

        assert_eq!(offset_of!(EpollEventArm64, data), 8);
        assert_eq!(offset_of!(Msghdr, msg_control), 32);
        assert_eq!(offset_of!(Msghdr, msg_flags), 48);
        assert_eq!(offset_of!(Flock, l_start), 8);
        assert_eq!(offset_of!(Flock, l_pid), 24);
        assert_eq!(offset_of!(Rseq, rseq_cs), 8);
        assert_eq!(offset_of!(Rseq, mm_cid), 24);
    }

    #[test]
    fn stat_roundtrip() {
        let a = StatArm64 {
            st_dev: 0x1234,
            st_ino: 0xdead_beef_cafe,
            st_mode: 0o100644,
            st_nlink: 3,
            st_uid: 1000,
            st_gid: 1001,
            st_rdev: 0x5566,
            __pad1: 0,
            st_size: 987654321,
            st_blksize: 4096,
            __pad2: 0,
            st_blocks: 17,
            st_atime: 111,
            st_atime_nsec: 222,
            st_mtime: 333,
            st_mtime_nsec: 444,
            st_ctime: 555,
            st_ctime_nsec: 666,
            __unused4: 0,
            __unused5: 0,
        };
        let mut x = StatX86::default();
        unsafe { stat_arm64_to_x86(&a, &mut x) };
        assert_eq!(x.st_dev, a.st_dev);
        assert_eq!(x.st_ino, a.st_ino);
        assert_eq!(x.st_nlink, 3);
        assert_eq!(x.st_mode, a.st_mode);
        assert_eq!(x.st_uid, a.st_uid);
        assert_eq!(x.st_gid, a.st_gid);
        assert_eq!(x.st_rdev, a.st_rdev);
        assert_eq!(x.st_size, a.st_size);
        assert_eq!(x.st_blksize, 4096);
        assert_eq!(x.st_blocks, 17);
        assert_eq!(x.st_atime, 111);
        assert_eq!(x.st_atime_nsec, 222);
        assert_eq!(x.st_ctime, 555);
        assert_eq!(x.st_ctime_nsec, 666);

        let mut b = StatArm64::default();
        unsafe { stat_x86_to_arm64(&x, &mut b) };
        assert_eq!(a, b);
    }

    #[test]
    fn stat_unaligned_pointers() {
        let a = StatArm64 {
            st_dev: 7,
            st_ino: 9,
            st_mode: 0o040755,
            st_nlink: 2,
            st_uid: 0,
            st_gid: 0,
            st_rdev: 0,
            __pad1: 0,
            st_size: 42,
            st_blksize: 4096,
            __pad2: 0,
            st_blocks: 0,
            st_atime: 1,
            st_atime_nsec: 2,
            st_mtime: 3,
            st_mtime_nsec: 4,
            st_ctime: 5,
            st_ctime_nsec: 6,
            __unused4: 0,
            __unused5: 0,
        };
        let mut raw = [0u8; 128 + 8];
        unsafe {
            ptr::write_unaligned(raw.as_mut_ptr().add(3) as *mut StatArm64, a);
            let mut xraw = [0u8; 144 + 8];
            stat_arm64_to_x86(
                raw.as_ptr().add(3) as *const StatArm64,
                xraw.as_mut_ptr().add(5) as *mut StatX86,
            );
            let x = ptr::read_unaligned(xraw.as_ptr().add(5) as *const StatX86);
            assert_eq!(x.st_size, 42);
            assert_eq!(x.st_mode, 0o040755);
        }
    }

    #[test]
    fn epoll_event_roundtrip_and_batch() {
        let a = EpollEventArm64 {
            events: 0x8000_0001,
            _pad: 0xdead,
            data: 0x1122_3344_5566_7788,
        };
        let mut x = EpollEventX86::default();
        unsafe { epoll_event_arm64_to_x86(&a, &mut x) };
        let xb = unsafe { ptr::read_unaligned(&x as *const _ as *const u8) };
        assert_eq!(xb, (x.events & 0xff) as u8);
        let x_events = x.events;
        let x_data = x.data;
        assert_eq!(x_events, 0x8000_0001);
        assert_eq!(x_data, 0x1122_3344_5566_7788);
        let mut b = EpollEventArm64::default();
        unsafe { epoll_event_x86_to_arm64(&x, &mut b) };
        assert_eq!(b.events, a.events);
        assert_eq!(b.data, a.data);
        assert_eq!(b._pad, 0);

        // batch, including in-place shrink
        let mut arr = [EpollEventArm64::default(); 4];
        for (i, e) in arr.iter_mut().enumerate() {
            e.events = i as u32 + 1;
            e.data = 0x100 + i as u64;
        }
        unsafe {
            epoll_events_arm64_to_x86(arr.as_ptr(), arr.as_mut_ptr() as *mut EpollEventX86, 4);
        }
        let raw = arr.as_ptr() as *const u8;
        for i in 0..4 {
            let ev = unsafe { ptr::read_unaligned(raw.add(i * 12) as *const u32) };
            let da = unsafe { ptr::read_unaligned(raw.add(i * 12 + 4) as *const u64) };
            assert_eq!(ev, i as u32 + 1);
            assert_eq!(da, 0x100 + i as u64);
        }
        // expand back in place
        unsafe { epoll_events_x86_inplace_expand(arr.as_mut_ptr() as *mut u8, 4) };
        for (i, e) in arr.iter().enumerate() {
            assert_eq!(e.events, i as u32 + 1);
            assert_eq!(e.data, 0x100 + i as u64);
            assert_eq!(e._pad, 0);
        }
    }

    #[test]
    fn dirent64_parse() {
        // two records: ".", ".." embedded in a synthetic buffer
        let mut buf = vec![0u8; 0];
        for (i, name) in [".", "..", "hello"].iter().enumerate() {
            let reclen = cmsg_align(DIRENT64_NAME_OFF + name.len() + 1).max(24);
            let base = buf.len();
            buf.resize(base + reclen, 0);
            unsafe {
                ptr::write_unaligned(buf.as_mut_ptr().add(base) as *mut u64, 100 + i as u64);
                ptr::write_unaligned(buf.as_mut_ptr().add(base + 8) as *mut i64, i as i64);
                ptr::write_unaligned(
                    buf.as_mut_ptr().add(base + 16) as *mut u16,
                    reclen as u16,
                );
                *buf.as_mut_ptr().add(base + 18) = 4; // DT_REG
                ptr::copy_nonoverlapping(name.as_ptr(), buf.as_mut_ptr().add(base + 19), name.len());
            }
        }
        assert!(unsafe { dirent64_validate(buf.as_ptr(), buf.len()) });
        let mut off = 0;
        let mut seen = Vec::new();
        while let Some(e) = unsafe { dirent64_next(buf.as_ptr(), buf.len(), &mut off) } {
            let name = unsafe {
                core::slice::from_raw_parts(e.name_ptr as *const u8, e.name_len)
            };
            seen.push(String::from_utf8_lossy(name).into_owned());
            assert_eq!(e.d_type, 4);
        }
        assert_eq!(seen, vec![".", "..", "hello"]);
        assert_eq!(off, buf.len());
        // trailing truncation is rejected
        assert!(!unsafe { dirent64_validate(buf.as_ptr(), buf.len() - 1) });
    }

    #[test]
    fn open_how_flags_translated() {
        let a = OpenHow {
            flags: ARM64_O_VALUE,
            mode: 0o600,
            resolve: 0x20,
        };
        let mut x = OpenHow::default();
        unsafe { open_how_arm64_to_x86(&a, &mut x) };
        assert_eq!(x.flags, X86_O_VALUE);
        assert_eq!(x.mode, 0o600);
        assert_eq!(x.resolve, 0x20);
        let mut b = OpenHow::default();
        unsafe { open_how_x86_to_arm64(&x, &mut b) };
        assert_eq!(b, a);
    }

    const ARM64_O_VALUE: u64 = (crate::flags::ARM64_O_DIRECTORY
        | crate::flags::ARM64_O_NOFOLLOW
        | crate::flags::ARM64_O_DIRECT
        | crate::flags::ARM64_O_LARGEFILE
        | crate::flags::O_CLOEXEC) as u64;
    const X86_O_VALUE: u64 = (crate::flags::X86_O_DIRECTORY
        | crate::flags::X86_O_NOFOLLOW
        | crate::flags::X86_O_DIRECT
        | crate::flags::X86_O_LARGEFILE
        | crate::flags::O_CLOEXEC) as u64;

    #[test]
    fn misc_struct_copies() {
        let ts = Timespec {
            tv_sec: -12,
            tv_nsec: 345,
        };
        let mut t2 = Timespec::default();
        unsafe { timespec_arm64_to_x86(&ts, &mut t2) };
        assert_eq!(ts, t2);

        let rl = Rlimit {
            rlim_cur: 1024,
            rlim_max: u64::MAX,
        };
        let mut r2 = Rlimit::default();
        unsafe { rlimit_arm64_to_x86(&rl, &mut r2) };
        assert_eq!(rl, r2);

        let uts = Utsname::default();
        let mut u2 = Utsname::default();
        unsafe { utsname_arm64_to_x86(&uts, &mut u2) };
        assert_eq!(uts, u2);

        let ca = CloneArgs {
            flags: 0x100,
            stack: 0x1000,
            tls: 0x2000,
            ..Default::default()
        };
        let mut c2 = CloneArgs::default();
        unsafe { clone_args_arm64_to_x86(&ca, &mut c2) };
        assert_eq!(ca, c2);

        let rs = Rseq {
            cpu_id_start: 1,
            cpu_id: 2,
            rseq_cs: 3,
            flags: 4,
            node_id: 5,
            mm_cid: 6,
            _pad: [0; 4],
        };
        let mut r3 = Rseq::default();
        unsafe { rseq_arm64_to_x86(&rs, &mut r3) };
        assert_eq!(rs, r3);
    }
    #[test]
    fn cmsg_traversal() {
        // Two cmsghdrs in a 64-byte control buffer.
        let mut buf = [0u8; 64];
        unsafe {
            let p0 = buf.as_mut_ptr() as *mut Cmsghdr;
            ptr::write_unaligned(
                p0,
                Cmsghdr {
                    cmsg_len: 24, // header 16 + 8 bytes data (SCM_RIGHTS fd int?)
                    cmsg_level: 1,
                    cmsg_type: 1,
                },
            );
            // data at +16..+24
            ptr::write_unaligned(buf.as_mut_ptr().add(16) as *mut u64, 42);
            let p1 = buf.as_mut_ptr().add(cmsg_align(24)) as *mut Cmsghdr;
            ptr::write_unaligned(
                p1,
                Cmsghdr {
                    cmsg_len: 16,
                    cmsg_level: 1,
                    cmsg_type: 2,
                },
            );
            let first = cmsg_first(buf.as_ptr(), buf.len()).unwrap();
            assert_eq!(ptr::read_unaligned(first).cmsg_type, 1);
            let second = cmsg_next(first, buf.as_ptr(), buf.len()).unwrap();
            assert_eq!(ptr::read_unaligned(second).cmsg_type, 2);
            assert!(cmsg_next(second, buf.as_ptr(), buf.len()).is_none());
            // corrupt length -> None
            assert!(cmsg_first(buf.as_ptr(), 8).is_none());
            // stack_t copy
            let st = crate::signal::StackT {
                ss_sp: 0x1000,
                ss_flags: 2,
                _pad: 0,
                ss_size: 0x2000,
            };
            let mut st2 = crate::signal::StackT::default();
            crate::signal::stackt_arm64_to_x86(&st, &mut st2);
            assert_eq!(st, st2);
        }
    }

}
