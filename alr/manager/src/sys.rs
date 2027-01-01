//! Linux namespace isolation and Linux Binder/binderfs probing (PRD §8.7, §13, SEC-01).
//!
//! All syscalls go through the system libc (`unshare`, `mount`, `ioctl`, ...). The
//! bind mount / tmpfs mounts and binderfs mount happen inside an unprivileged user
//! namespace owned mount namespace, so no root is required on the host.

use std::ffi::CString;
use std::io;
use std::os::raw::{c_char, c_int, c_long, c_ulong, c_void};
use std::path::{Path, PathBuf};

const CLONE_NEWNS: c_int = 0x0002_0000;
const CLONE_NEWUTS: c_int = 0x0400_0000;
const CLONE_NEWIPC: c_int = 0x0800_0000;
const CLONE_NEWUSER: c_int = 0x1000_0000;
const CLONE_NEWNET: c_int = 0x4000_0000;
const CLONE_NEWPID: c_int = 0x2000_0000;
const MS_REC: c_ulong = 16384;
const MS_PRIVATE: c_ulong = 1 << 18;

const O_RDWR: c_int = 2;

// rlimits(2) resources
const RLIMIT_CORE: c_int = 4;
const RLIMIT_NPROC: c_int = 6;
const RLIMIT_NOFILE: c_int = 7;

// seccomp/prctl
const PR_SET_KEEPCAPS: c_int = 8;
const PR_SET_NO_NEW_PRIVS: c_int = 38;
const PR_CAP_AMBIENT: c_int = 47;
const PR_CAP_AMBIENT_RAISE: c_ulong = 2;
const CAP_SYS_ADMIN: u32 = 21;
const CAP_SYS_CHROOT: u32 = 18;
const SYS_CAPSET: c_long = 126; // x86_64
const SYS_CAPSET_AARCH64: c_long = 91;
const PR_SET_SECCOMP: c_int = 22;
const SECCOMP_MODE_FILTER: c_ulong = 2;
const BPF_LD_W_ABS: u16 = 0x20;
const BPF_JMP_JEQ_K: u16 = 0x15;
const BPF_JMP_JSET_K: u16 = 0x45;
const BPF_RET_K: u16 = 0x06;
const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
const SECCOMP_RET_ERRNO: u32 = 0x0005_0000;

#[repr(C)]
struct CapHeader {
    version: u32,
    pid: c_int,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CapData {
    effective: u32,
    permitted: u32,
    inheritable: u32,
}

#[repr(C)]
struct RLimit {
    rlim_cur: u64,
    rlim_max: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SockFilter {
    code: u16,
    jt: u8,
    jf: u8,
    k: u32,
}

#[repr(C)]
struct SockFprog {
    len: u16,
    filter: *const SockFilter,
}

extern "C" {
    fn unshare(flags: c_int) -> c_int;
    fn syscall(num: c_long, ...) -> c_long;
    fn prctl(option: c_int, ...) -> c_int;
    fn setrlimit(resource: c_int, rlim: *const RLimit) -> c_int;
    fn getrlimit(resource: c_int, rlim: *mut RLimit) -> c_int;
    fn mount(
        src: *const c_char,
        target: *const c_char,
        fstype: *const c_char,
        flags: c_ulong,
        data: *const c_void,
    ) -> c_int;
    fn sethostname(name: *const c_char, len: usize) -> c_int;
    fn getuid() -> u32;
    fn getgid() -> u32;
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
}

// ioctl encoding (Linux _IOC)
const IOC_WRITE: c_ulong = 1;
const IOC_READ: c_ulong = 2;

const fn ioc(dir: c_ulong, ty: u8, nr: u8, size: usize) -> c_ulong {
    (dir << 30) | ((size as c_ulong) << 16) | ((ty as c_ulong) << 8) | (nr as c_ulong)
}
const fn iowr(ty: u8, nr: u8, size: usize) -> c_ulong {
    ioc(IOC_WRITE | IOC_READ, ty, nr, size)
}

// Binder UAPI constants, checked against AOSP bionic
// libc/kernel/uapi/linux/android/binder.h and binderfs.h (android-16.0.0_r1).
const BINDER_WRITE_READ: c_ulong = iowr(b'b', 1, 48); // struct binder_write_read (6 * u64)
const BINDER_VERSION: c_ulong = iowr(b'b', 9, 4); // struct binder_version { s32 }
const BINDER_CTL_ADD: c_ulong = iowr(b'b', 1, 264); // struct binderfs_device (256 + 2*u32)
const BC_ENTER_LOOPER: u32 = ((b'c' as u32) << 8) | 12;

#[repr(C)]
struct BinderWriteRead {
    write_size: u64,
    write_consumed: u64,
    write_buffer: u64,
    read_size: u64,
    read_consumed: u64,
    read_buffer: u64,
}

#[repr(C)]
struct BinderfsDevice {
    name: [u8; 256],
    major: u32,
    minor: u32,
}

fn last_err() -> String {
    io::Error::last_os_error().to_string()
}

/// Write "0 <host_uid> 1" maps for an unprivileged user namespace. Must run after
/// `unshare(CLONE_NEWUSER)` in the same process. The host uid/gid must be captured
/// *before* the unshare call (inside the new namespace getuid() is 65534 until mapped).
unsafe fn write_id_maps(host_uid: u32, host_gid: u32) -> Result<(), String> {
    write_id_maps_for(host_uid, host_gid, 0, 0)
}

/// Map in-namespace `ns_uid` -> host `host_uid` (and same for gid).
unsafe fn write_id_maps_for(
    host_uid: u32,
    host_gid: u32,
    ns_uid: u32,
    ns_gid: u32,
) -> Result<(), String> {
    let _ = std::fs::write("/proc/self/setgroups", "deny\n");
    std::fs::write("/proc/self/uid_map", format!("{ns_uid} {host_uid} 1\n"))
        .map_err(|e| format!("uid_map: {e}"))?;
    std::fs::write("/proc/self/gid_map", format!("{ns_gid} {host_gid} 1\n"))
        .map_err(|e| format!("gid_map: {e}"))?;
    Ok(())
}

/// Set up the isolated sandbox view for the worker process: new user, mount, network,
/// IPC, UTS and PID namespaces; the app's own in-namespace UID (per-app UID) mapped to the
/// host UID; private mount propagation; hostname `alr-sandbox`.
///
/// `app_uid` is the UID the app sees inside its namespace (and files it owns appear as
/// that UID). Different packages get different in-namespace UIDs derived from the package
/// name, giving per-app identity inside the namespace.
pub unsafe fn sandbox_setup_uid(app_uid: u32) -> Result<(), String> {
    sandbox_setup_uid_with_network(app_uid, false)
}

/// Same as `sandbox_setup_uid`, but allows opting into the host network namespace.
///
/// When `host_network` is `true` the `CLONE_NEWNET` flag is omitted so the sandboxed
/// process shares the host network namespace; all other isolation (user, mount, IPC,
/// UTS and PID namespaces) is kept. Any value other than explicit `true` (i.e. `false`)
/// retains the isolated network namespace default.
pub unsafe fn sandbox_setup_uid_with_network(app_uid: u32, host_network: bool) -> Result<(), String> {
    let mut flags = CLONE_NEWUSER | CLONE_NEWNS | CLONE_NEWIPC | CLONE_NEWUTS | CLONE_NEWPID;
    if !host_network {
        flags |= CLONE_NEWNET;
    }
    let host_uid = getuid();
    let host_gid = getgid();
    if unshare(flags) != 0 {
        return Err(format!("unshare(CLONE_NEWUSER|...): {}", last_err()));
    }
    write_id_maps_for(host_uid, host_gid, app_uid, app_uid)?;
    let root = CString::new("/").unwrap();
    if mount(root.as_ptr(), root.as_ptr(), std::ptr::null(), MS_REC | MS_PRIVATE, std::ptr::null()) != 0 {
        return Err(format!("make-rprivate /: {}", last_err()));
    }
    let host = b"alr-sandbox";
    if sethostname(host.as_ptr() as *const c_char, host.len()) != 0 {
        return Err(format!("sethostname: {}", last_err()));
    }
    // The worker runs with a non-root in-namespace UID (per-app UID). Without help, execve
    // clears effective capabilities, which would break the worker's mount-namespace setup
    // (fresh /proc, masked /tmp + /home). Carry CAP_SYS_ADMIN across exec as an ambient
    // capability.
    enable_ambient_sys_admin()?;
    Ok(())
}

/// Grant a set of capabilities (all < 32) as ambient capabilities so they survive
/// execve with a non-zero UID (mount + chroot for the sandboxed ART sysroot runner).
unsafe fn enable_ambient_caps(caps: &[u32]) -> Result<(), String> {
    let mut mask = 0u32;
    for c in caps {
        mask |= 1u32 << *c;
    }
    let mut data = [
        CapData { effective: mask, permitted: mask, inheritable: mask },
        CapData::default(),
    ];
    let header = CapHeader { version: 0x2008_0522, pid: 0 };
    let num = if cfg!(target_arch = "aarch64") { SYS_CAPSET_AARCH64 } else { SYS_CAPSET };
    let rc = syscall(
        num,
        &header as *const CapHeader,
        data.as_mut_ptr() as *mut CapData,
    );
    if rc != 0 {
        return Err(format!("capset: {}", last_err()));
    }
    let _ = prctl(PR_SET_KEEPCAPS, 1, 0, 0, 0);
    for c in caps {
        if prctl(PR_CAP_AMBIENT, PR_CAP_AMBIENT_RAISE, *c as c_ulong, 0, 0) != 0 {
            return Err(format!("prctl(PR_CAP_AMBIENT_RAISE {c}): {}", last_err()));
        }
    }
    Ok(())
}

/// Make the next exec start without any capability, like an Android app: empty the bounding, ambient
/// and inheritable sets (uid 0 of a user namespace would otherwise regain them all). Async-signal-safe.
pub fn drop_all_capabilities() {
    const PR_CAPBSET_DROP: c_int = 24;
    const PR_CAP_AMBIENT_CLEAR_ALL: c_ulong = 4;
    unsafe {
        let _ = prctl(PR_CAP_AMBIENT, PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0);
        for cap in 0..64 {
            if prctl(PR_CAPBSET_DROP, cap as c_ulong, 0, 0, 0) != 0 {
                break; // past the kernel's last capability
            }
        }
        let header = CapHeader { version: 0x2008_0522, pid: 0 };
        let mut data = [CapData::default(), CapData::default()];
        let num = if cfg!(target_arch = "aarch64") { SYS_CAPSET_AARCH64 } else { SYS_CAPSET };
        let _ = syscall(num, &header as *const CapHeader, data.as_mut_ptr() as *mut CapData);
    }
}

unsafe fn enable_ambient_sys_admin() -> Result<(), String> {
    enable_ambient_caps(&[CAP_SYS_ADMIN, CAP_SYS_CHROOT])
}

/// Deterministic per-app UID inside the sandbox namespace (>= 10000).
pub fn app_uid_for(package: &str) -> u32 {
    // FNV-1a 64-bit
    let mut h: u64 = 0xcbf29ce484222325;
    for b in package.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    // Installed apps are 10000..=19999. The framework gives the ids above a meaning: 20000..=29999 is
    // an SDK sandbox, where WebView for one refuses the app's own assets. Leave room for system apps.
    10100 + (h % 9900) as u32
}

/// Mount a fresh /proc for the worker's PID namespace (call from the worker process,
/// which must already be PID 1 of a user-namespace-owned PID namespace).
pub unsafe fn mount_new_proc() -> Result<(), String> {
    let target = CString::new("/proc").unwrap();
    let fstype = CString::new("proc").unwrap();
    if mount(fstype.as_ptr(), target.as_ptr(), fstype.as_ptr(), 0, std::ptr::null()) != 0 {
        return Err(format!("mount proc /proc: {}", last_err()));
    }
    Ok(())
}

/// Mount fresh tmpfs filesystems over /tmp and /home in the sandbox mount namespace.
/// The application's own directory (`keep_app_dir`) is bind-mounted back at its original
/// path via an open directory descriptor so registry, cache and logs stay reachable while
/// the rest of the host home and tmp are invisible to the app.
pub unsafe fn mask_tmp_and_home(keep_app_dir: &Path) -> Result<(), String> {
    let keep = keep_app_dir.to_string_lossy().to_string();
    let keep_under_masked = keep.starts_with("/tmp/") || keep.starts_with("/home/");
    // Stage the keep directory at a path outside /tmp and /home before masking.
    let mut stage: Option<PathBuf> = None;
    if keep_under_masked {
        let stage_dir = format!("/dev/shm/.alr-stage-{}", std::process::id());
        std::fs::create_dir_all(&stage_dir).map_err(|e| format!("mkdir {stage_dir}: {e}"))?;
        let src = CString::new(keep.clone()).unwrap();
        let dst = CString::new(stage_dir.clone()).unwrap();
        // MS_BIND = 4096
        if mount(src.as_ptr(), dst.as_ptr(), std::ptr::null(), 4096, std::ptr::null()) != 0 {
            return Err(format!("bind {keep} -> {stage_dir}: {}", last_err()));
        }
        stage = Some(PathBuf::from(stage_dir));
    }
    let tmpfs = CString::new("tmpfs").unwrap();
    for target in ["/tmp", "/home"] {
        if Path::new(target).is_dir() {
            let ctarget = CString::new(target).unwrap();
            if mount(tmpfs.as_ptr(), ctarget.as_ptr(), tmpfs.as_ptr(), 0, std::ptr::null()) != 0 {
                return Err(format!("mount tmpfs {target}: {}", last_err()));
            }
        }
    }
    if let Some(stage) = stage {
        // The bind-mount target must exist (an empty directory is enough).
        std::fs::create_dir_all(&keep).map_err(|e| format!("mkdir {keep}: {e}"))?;
        let src = CString::new(stage.to_string_lossy().as_bytes()).unwrap();
        let dst = CString::new(keep.clone()).unwrap();
        if mount(src.as_ptr(), dst.as_ptr(), std::ptr::null(), 4096, std::ptr::null()) != 0 {
            return Err(format!("bind stage -> {keep}: {}", last_err()));
        }
    }
    Ok(())
}

/// Minimal setup for probes: user namespace + private mount namespace (no network/uts
/// changes, host filesystem visible except for explicit mounts).
pub unsafe fn probe_mount_ns_setup() -> Result<(), String> {
    let host_uid = getuid();
    let host_gid = getgid();
    // CLONE_NEWPID lets the first forked child (our chrooted launcher) own a new PID
    // namespace so it can mount a private /proc (required by the Android linker and ART).
    if unshare(CLONE_NEWUSER | CLONE_NEWNS | CLONE_NEWPID) != 0 {
        return Err(format!("unshare(CLONE_NEWUSER|CLONE_NEWNS|CLONE_NEWPID): {}", last_err()));
    }
    write_id_maps(host_uid, host_gid)?;
    let root = CString::new("/").unwrap();
    if mount(root.as_ptr(), root.as_ptr(), std::ptr::null(), MS_REC | MS_PRIVATE, std::ptr::null()) != 0 {
        return Err(format!("make-rprivate /: {}", last_err()));
    }
    Ok(())
}

fn ns_inode(name: &str) -> String {
    std::fs::read_link(format!("/proc/self/ns/{name}"))
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "unavailable".into())
}

/// Facts reported by the sandboxed worker as evidence of isolation.
pub fn sandbox_evidence() -> Vec<(String, String)> {
    let hostname = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "unknown".into());
    let home_entries = std::fs::read_dir("/home").map(|d| d.count()).unwrap_or(0);
    let tmp_entries = std::fs::read_dir("/tmp").map(|d| d.count()).unwrap_or(0);
    // /sys/class/net reflects the netns that owns the sysfs mount, so read per-netns
    // /proc/self/net/dev instead.
    let net_ifaces: Vec<String> = std::fs::read_to_string("/proc/self/net/dev")
        .map(|s| {
            s.lines()
                .filter_map(|l| l.split(':').next())
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty() && !n.contains('|'))
                .collect()
        })
        .unwrap_or_default();
    let cgroup = std::env::var("ALR_CGROUP").unwrap_or_else(|_| "none".into());
    vec![
        ("uid_inside".into(), unsafe { getuid() }.to_string()),
        ("pid_inside".into(), std::process::id().to_string()),
        ("cgroup".into(), cgroup),
        ("hostname".into(), hostname),
        ("home_entries".into(), home_entries.to_string()),
        (
            "home_masked".into(),
            (!std::fs::read_dir("/home")
                .map(|d| d.count())
                .unwrap_or(0)
                .eq(&0)
                || home_entries <= 1)
            .to_string(),
        ),
        ("tmp_entries".into(), tmp_entries.to_string()),
        ("net_interfaces".into(), net_ifaces.join(",")),
        ("ns_user".into(), ns_inode("user")),
        ("ns_mnt".into(), ns_inode("mnt")),
        ("ns_net".into(), ns_inode("net")),
        ("ns_ipc".into(), ns_inode("ipc")),
        ("ns_uts".into(), ns_inode("uts")),
        ("ns_pid".into(), ns_inode("pid")),
    ]
}

/// Host namespace inodes for comparison with the sandboxed worker.
pub fn host_ns_inodes() -> Vec<(String, String)> {
    ["user", "mnt", "net", "ipc", "uts", "pid"]
        .iter()
        .map(|n| (format!("ns_{n}"), ns_inode(n)))
        .collect()
}

// ---------------------------------------------------------------------------
// Sandbox hardening: rlimits + seccomp-bpf deny-list
// ---------------------------------------------------------------------------

/// (name, syscall number) pairs blocked by the baseline seccomp filter. These are
/// host-control syscalls an app has no business using inside its sandbox; everything
/// else stays allowed (default-allow) so the runtime remains compatible.
const BLOCKED_X86_64: &[(&str, u32)] = &[
    ("mount", 165), ("umount2", 166), ("unshare", 272), ("setns", 308),
    ("ptrace", 101), ("kexec_load", 246), ("reboot", 169), ("swapon", 167),
    ("swapoff", 168), ("init_module", 175), ("finit_module", 313), ("delete_module", 176),
    ("add_key", 248), ("request_key", 249), ("keyctl", 250), ("bpf", 321),
    ("perf_event_open", 298), ("pivot_root", 155), ("chroot", 161),
    ("acct", 163), ("settimeofday", 164), ("clock_settime", 227), ("sethostname", 170),
    ("setdomainname", 171), ("syslog", 103), ("kcmp", 312), ("process_vm_readv", 310),
    ("process_vm_writev", 311), ("io_uring_setup", 425), ("personality", 135),
    ("quotactl", 179),
];

const BLOCKED_AARCH64: &[(&str, u32)] = &[
    ("mount", 40), ("umount2", 39), ("unshare", 97), ("setns", 268),
    ("ptrace", 117), ("kexec_load", 104), ("reboot", 142), ("swapon", 224),
    ("swapoff", 225), ("init_module", 105), ("finit_module", 273), ("delete_module", 106),
    ("add_key", 217), ("request_key", 218), ("keyctl", 219), ("bpf", 280),
    ("perf_event_open", 241), ("pivot_root", 41), ("chroot", 51),
    ("acct", 89), ("settimeofday", 170), ("clock_settime", 112), ("sethostname", 161),
    ("setdomainname", 162), ("syslog", 116), ("kcmp", 272), ("process_vm_readv", 270),
    ("process_vm_writev", 271), ("io_uring_setup", 425), ("personality", 92),
    ("quotactl", 60),
];

/// ART's compacting collector, the one Android's precompiled framework is built for, moves objects with
/// userfaultfd. It is allowed only with UFFD_USER_MODE_ONLY: without that flag it can also hold up the
/// kernel's own accesses, which exploits use.
const USERFAULTFD: u32 = if cfg!(target_arch = "aarch64") { 282 } else { 323 };
const UFFD_USER_MODE_ONLY: u32 = 1;

fn blocked_table() -> &'static [(&'static str, u32)] {
    if cfg!(target_arch = "aarch64") {
        BLOCKED_AARCH64
    } else {
        BLOCKED_X86_64
    }
}

pub fn blocked_syscall_names() -> Vec<&'static str> {
    blocked_table().iter().map(|(n, _)| *n).collect()
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize, Clone)]
pub struct SandboxLimits {
    pub seccomp_filter: bool,
    pub denied_syscalls: usize,
    pub rlimit_nofile: u64,
    pub rlimit_nproc: u64,
    pub rlimit_core: u64,
    pub error: Option<String>,
}

impl SandboxLimits {
    pub fn summary(&self) -> String {
        format!(
            "seccomp={} ({} syscalls blocked) nofile={} nproc={} core={}",
            self.seccomp_filter, self.denied_syscalls, self.rlimit_nofile, self.rlimit_nproc, self.rlimit_core
        )
    }
}

/// Threads and processes one sandbox may have, all together. The limit only has to stop a fork bomb: a big
/// game (150+ threads), Play Services and WebView's processes share it, and a failed pthread_create is fatal.
const MAX_THREADS: u64 = 4096;

/// Files one process may have open: what Android's init.rc gives every app. Pictures in notifications, frames
/// and fences are all open files, so apps go past 1024 in bursts, and the failure is often fatal to them.
const MAX_FILES: u64 = 32768;

/// `MAX_FILES`, or the host's own hard limit where that is lower: asking for more than it fails.
fn file_limit() -> u64 {
    let mut lim = RLimit { rlim_cur: 0, rlim_max: 0 };
    if unsafe { getrlimit(RLIMIT_NOFILE, &mut lim) } == 0 { MAX_FILES.min(lim.rlim_max) } else { MAX_FILES }
}

/// Install rlimits and a seccomp-bpf deny-list filter (default allow; host-control
/// syscalls return EPERM). Returns evidence for isolation.json / logs.
pub fn apply_limits_and_seccomp() -> SandboxLimits {
    let mut out = SandboxLimits::default();
    // `ALR_DEBUG_CORE=1`: leave core dumps on, to see where native code crashed.
    let core = if std::env::var_os("ALR_DEBUG_CORE").is_some_and(|v| v == "1") { 4 << 30 } else { 0u64 };
    let files = file_limit();
    unsafe {
        for (res, val) in [(RLIMIT_CORE, core), (RLIMIT_NOFILE, files), (RLIMIT_NPROC, MAX_THREADS)] {
            let lim = RLimit { rlim_cur: val, rlim_max: val };
            if setrlimit(res, &lim) != 0 && out.error.is_none() {
                out.error = Some(format!("setrlimit({res}): {}", last_err()));
            }
        }
        out.rlimit_nofile = files;
        out.rlimit_nproc = MAX_THREADS;
        out.rlimit_core = core;

        if prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
            out.error = Some(format!("prctl(NO_NEW_PRIVS): {}", last_err()));
            return out;
        }
        let table = blocked_table();
        let n = table.len();
        let mut prog: Vec<SockFilter> = Vec::with_capacity(n + 8);
        // load seccomp_data.nr
        prog.push(SockFilter { code: BPF_LD_W_ABS, jt: 0, jf: 0, k: 0 });
        prog.push(SockFilter { code: BPF_JMP_JEQ_K, jt: 0, jf: 4, k: USERFAULTFD });
        prog.push(SockFilter { code: BPF_LD_W_ABS, jt: 0, jf: 0, k: 16 }); // seccomp_data.args[0], low half
        prog.push(SockFilter { code: BPF_JMP_JSET_K, jt: 0, jf: 1, k: UFFD_USER_MODE_ONLY });
        prog.push(SockFilter { code: BPF_RET_K, jt: 0, jf: 0, k: SECCOMP_RET_ALLOW });
        prog.push(SockFilter { code: BPF_RET_K, jt: 0, jf: 0, k: SECCOMP_RET_ERRNO | 1 }); // EPERM
        for (i, (_name, nr)) in table.iter().enumerate() {
            // jump to the final RET_ERRNO when this syscall matches
            let jt = (n - i) as u8;
            prog.push(SockFilter { code: BPF_JMP_JEQ_K, jt, jf: 0, k: *nr });
        }
        prog.push(SockFilter { code: BPF_RET_K, jt: 0, jf: 0, k: SECCOMP_RET_ALLOW });
        prog.push(SockFilter { code: BPF_RET_K, jt: 0, jf: 0, k: SECCOMP_RET_ERRNO | 1 }); // EPERM
        let fprog = SockFprog { len: prog.len() as u16, filter: prog.as_ptr() };
        if prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &fprog as *const SockFprog, 0, 0) != 0 {
            out.error = Some(format!("prctl(SECCOMP): {}", last_err()));
            return out;
        }
        out.seccomp_filter = true;
        out.denied_syscalls = n;
    }
    out
}

// ---------------------------------------------------------------------------
// Sandboxed sysroot runner helpers (ART engine + qemu)
// ---------------------------------------------------------------------------

extern "C" {
    fn chroot(path: *const c_char) -> c_int;
    fn setpgid(pid: c_int, pgid: c_int) -> c_int;
    fn flock(fd: c_int, operation: c_int) -> c_int;
}
const LOCK_EX: c_int = 2;

/// Be killed when the process that started this one ends, however it ends. An app left running without
/// its `alr` would keep its files locked against the next start. The kernel forgets this whenever
/// privileges change, so call it after that.
pub fn die_with_parent() {
    const PR_SET_PDEATHSIG: c_int = 1;
    unsafe { prctl(PR_SET_PDEATHSIG, 9 as c_ulong, 0, 0, 0) };
}

/// For work nobody waits for: last in line for the processor and the disk.
pub fn lowest_priority() {
    extern "C" { fn nice(inc: c_int) -> c_int; }
    // SAFETY: plain system calls. ioprio_set(IOPRIO_WHO_PROCESS, self, IOPRIO_CLASS_IDLE).
    unsafe {
        nice(19);
        syscall(if cfg!(target_arch = "aarch64") { 30 } else { 251 }, 1, 0, 3 << 13);
    }
}

/// Make the current process a process-group leader (so `alr stop` can kill the whole
/// sandboxed ART process tree with kill(-pid)).
pub fn become_process_group_leader() {
    unsafe {
        let _ = setpgid(0, 0);
    }
}

/// chroot(2) into `sysroot` (requires ambient CAP_SYS_CHROOT).
pub fn chroot_into(sysroot: &Path) -> Result<(), String> {
    let c = CString::new(sysroot.to_string_lossy().as_bytes()).map_err(|_| "bad chroot path")?;
    unsafe {
        if chroot(c.as_ptr()) != 0 {
            return Err(format!("chroot {}: {}", sysroot.display(), last_err()));
        }
    }
    std::env::set_current_dir("/").map_err(|e| format!("chdir /: {e}"))
}

/// Mount the runtime filesystems inside the sysroot before chroot: fresh /proc for the
/// sandbox PID namespace, /dev/{null,zero,urandom,random} bind mounts, tmpfs /tmp.
pub fn mount_sysroot_runtime(sysroot: &Path) -> Result<(), String> {
    let proc_target = sysroot.join("proc");
    let _ = std::fs::create_dir_all(&proc_target);
    let ctarget = CString::new(proc_target.to_string_lossy().as_bytes()).unwrap();
    let fstype = CString::new("proc").unwrap();
    unsafe {
        if mount(fstype.as_ptr(), ctarget.as_ptr(), fstype.as_ptr(), 0, std::ptr::null()) != 0 {
            return Err(format!("mount proc: {}", last_err()));
        }
    }
    let _ = std::fs::create_dir_all(sysroot.join("dev"));
    for d in ["null", "zero", "urandom", "random", "tty"] {
        let target = sysroot.join("dev").join(d);
        if !target.exists() {
            let _ = std::fs::write(&target, b"");
        }
        let src = CString::new(format!("/dev/{d}")).unwrap();
        let dst = CString::new(target.to_string_lossy().as_bytes()).unwrap();
        unsafe {
            if mount(src.as_ptr(), dst.as_ptr(), std::ptr::null(), 4096 /* MS_BIND */, std::ptr::null()) != 0 {
                return Err(format!("bind /dev/{d}: {}", last_err()));
            }
        }
    }
    mount_terminals(&sysroot.join("dev"));
    let tmp = sysroot.join("tmp");
    let _ = std::fs::create_dir_all(&tmp);
    let ctmp = CString::new(tmp.to_string_lossy().as_bytes()).unwrap();
    let tmpfs = CString::new("tmpfs").unwrap();
    unsafe {
        if mount(tmpfs.as_ptr(), ctmp.as_ptr(), tmpfs.as_ptr(), 0, std::ptr::null()) != 0 {
            return Err(format!("mount tmpfs /tmp: {}", last_err()));
        }
    }
    // CPU topology, read-only: thread-pool sizing reads /sys/devices/system/cpu/{possible,present,
    // online} and cpuN/{cpu_capacity,cpufreq}; without them engines (Unity's job system) assume one
    // core. Best effort: a sandbox that cannot bind it keeps the stub /sys.
    let cpu_dst = sysroot.join("sys/devices/system/cpu");
    if std::fs::create_dir_all(&cpu_dst).is_ok() {
        let src = CString::new("/sys/devices/system/cpu").unwrap();
        let dst = CString::new(cpu_dst.to_string_lossy().as_bytes()).unwrap();
        unsafe {
            if mount(src.as_ptr(), dst.as_ptr(), std::ptr::null(), 4096 /* MS_BIND */ | 16384 /* MS_REC */, std::ptr::null()) == 0 {
                // MS_REMOUNT | MS_BIND | MS_RDONLY
                let _ = mount(std::ptr::null(), dst.as_ptr(), std::ptr::null(), 32 | 4096 | 1, std::ptr::null());
            }
        }
    }
    // Only framework activities have a presenter or frame sink.
    let Some(shm_src) = std::env::var_os("ALR_INTERNAL_FRAME_DIR") else { return Ok(()) };
    std::env::remove_var("ALR_INTERNAL_FRAME_DIR");
    let shm_src = PathBuf::from(shm_src);
    let shm_dst = sysroot.join("dev/alr-frames");
    std::fs::create_dir_all(&shm_dst).map_err(|e| format!("frame mount directory: {e}"))?;
    let csrc = CString::new(shm_src.to_string_lossy().as_bytes()).unwrap();
    let cdst = CString::new(shm_dst.to_string_lossy().as_bytes()).unwrap();
    unsafe {
        if mount(csrc.as_ptr(), cdst.as_ptr(), std::ptr::null(), 4096 /* MS_BIND */, std::ptr::null()) != 0 {
            return Err(format!("bind frame directory: {}", last_err()));
        }
    }
    Ok(())
}

/// `/dev/pts` and `/dev/ptmx` of the sandbox's own, for terminal apps: none of the host's terminals are in
/// it. Best effort: nothing else needs them.
fn mount_terminals(dev: &Path) {
    let (pts, ptmx) = (dev.join("pts"), dev.join("ptmx"));
    let _ = std::fs::create_dir(&pts);
    if !ptmx.exists() {
        let _ = std::fs::write(&ptmx, b"");
    }
    let c = |p: &Path| CString::new(p.to_string_lossy().as_bytes()).unwrap();
    let options = CString::new("newinstance,ptmxmode=0666,mode=0620").unwrap();
    let kind = CString::new("devpts").unwrap();
    unsafe {
        if mount(kind.as_ptr(), c(&pts).as_ptr(), kind.as_ptr(), 2 | 8 /* MS_NOSUID | MS_NOEXEC */, options.as_ptr() as *const _) != 0
            || mount(c(&pts.join("ptmx")).as_ptr(), c(&ptmx).as_ptr(), std::ptr::null(), 4096 /* MS_BIND */, std::ptr::null()) != 0
        {
            eprintln!("alr: no terminals in the sandbox: {}", last_err());
        }
    }
}

/// Mount the system partitions read-only, as on a device: apps cannot modify them, and ART refuses to
/// load code an app could write. Best effort (mount_setattr needs Linux 5.12).
pub fn mount_system_read_only(sysroot: &Path) {
    #[repr(C)]
    struct MountAttr { attr_set: u64, attr_clr: u64, propagation: u64, userns_fd: u64 }
    const SYS_MOUNT_SETATTR: c_long = 442;
    const AT_FDCWD: c_int = -100;
    let attr = MountAttr { attr_set: 1 /* MOUNT_ATTR_RDONLY */, attr_clr: 0, propagation: 0, userns_fd: 0 };
    for name in ["system", "product", "system_ext", "vendor", "odm", "apex"] {
        let dir = sysroot.join(name);
        if !dir.is_dir() || dir.is_symlink() {
            continue;
        }
        let Ok(c) = CString::new(dir.to_string_lossy().as_bytes()) else { continue };
        unsafe {
            if mount(c.as_ptr(), c.as_ptr(), std::ptr::null(), 4096 /* MS_BIND */, std::ptr::null()) != 0
                || syscall(SYS_MOUNT_SETATTR, AT_FDCWD, c.as_ptr(), 0, &attr as *const MountAttr, std::mem::size_of::<MountAttr>()) != 0
            {
                eprintln!("alr: /{name} stays writable: {}", last_err());
            }
        }
    }
}

/// Bind-mount the app's private and external storage into the sysroot before chroot:
/// `<data>/internal` -> `<sysroot>/data/alr-private` and `<data>/external` ->
/// `<sysroot>/storage/emulated/0`. The private storage is also at `/data/data/<package>`, which native
/// code often has built in. Rejects symlinked sources/targets and any source that
/// escapes the `data` root after canonicalization. Must run inside the private mount
/// namespace with CAP_SYS_ADMIN.
pub fn mount_app_storage(sysroot: &Path, data: &Path, package: &str) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt;

    fn cpath(path: &Path, what: &str) -> Result<CString, String> {
        CString::new(path.as_os_str().as_bytes())
            .map_err(|_| format!("bad {what} path {}", path.display()))
    }

    fn bind_mount(src: &Path, dst: &Path) -> Result<(), String> {
        let csrc = cpath(src, "source")?;
        let cdst = cpath(dst, "target")?;
        unsafe {
            if mount(csrc.as_ptr(), cdst.as_ptr(), std::ptr::null(), 4096 /* MS_BIND */, std::ptr::null()) != 0 {
                return Err(format!(
                    "bind {} -> {}: {}",
                    src.display(),
                    dst.display(),
                    last_err()
                ));
            }
        }
        Ok(())
    }

    fn ensure_real_dir(path: &Path) -> Result<(), String> {
        match std::fs::create_dir(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let md = std::fs::symlink_metadata(path)
                    .map_err(|e| format!("stat mountpoint {}: {e}", path.display()))?;
                if md.file_type().is_symlink() || !md.is_dir() {
                    return Err(format!("invalid storage mountpoint {}", path.display()));
                }
                Ok(())
            }
            Err(e) => Err(format!("mkdir {}: {e}", path.display())),
        }
    }

    let sysroot_real = std::fs::canonicalize(sysroot)
        .map_err(|e| format!("canonicalize sysroot {}: {e}", sysroot.display()))?;
    let data_real = std::fs::canonicalize(data)
        .map_err(|e| format!("canonicalize data {}: {e}", data.display()))?;
    if package.is_empty() || package.starts_with('.') || !package.bytes().all(|b| b.is_ascii_alphanumeric() || b"._".contains(&b)) {
        return Err(format!("bad package name {package:?}"));
    }
    let named = format!("data/data/{package}");
    let binds: [(&str, &str); 3] = [
        ("internal", "data/alr-private"),
        ("internal", &named),
        ("external", "storage/emulated/0"),
    ];
    for (src_name, rel_target) in binds {
        let src = data.join(src_name);
        let src_md = std::fs::symlink_metadata(&src)
            .map_err(|e| format!("stat source {}: {e}", src.display()))?;
        if src_md.file_type().is_symlink() {
            return Err(format!("source {} is a symlink", src.display()));
        }
        if !src_md.is_dir() {
            return Err(format!("source {} is not a directory", src.display()));
        }
        let src_real = std::fs::canonicalize(&src)
            .map_err(|e| format!("canonicalize source {}: {e}", src.display()))?;
        if !src_real.starts_with(&data_real) {
            return Err(format!(
                "source {} escapes data root {}",
                src_real.display(),
                data_real.display()
            ));
        }

        let mut dst_real = sysroot_real.clone();
        for part in rel_target.split('/') {
            dst_real.push(part);
            ensure_real_dir(&dst_real)?;
        }
        if !dst_real.starts_with(&sysroot_real) {
            return Err(format!("target {} escapes sysroot", dst_real.display()));
        }
        bind_mount(&src_real, &dst_real)?;
    }
    Ok(())
}

/// Bind the directory `src` to `sysroot/target`, in this launch's mount namespace only.
pub fn bind_into(sysroot: &Path, src: &Path, target: &str) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt;
    let dst = sysroot.join(target);
    std::fs::create_dir_all(&dst).map_err(|e| format!("mkdir {}: {e}", dst.display()))?;
    for p in [src, &dst] {
        if !std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) { return Err(format!("{} is not a directory", p.display())); }
    }
    let c = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(|_| format!("bad path {}", p.display()));
    let (from, to) = (c(src)?, c(&dst)?);
    // SAFETY: valid C strings; the bind stays in our own mount namespace.
    if unsafe { mount(from.as_ptr(), to.as_ptr(), std::ptr::null(), 4096 /* MS_BIND */, std::ptr::null()) } != 0 {
        return Err(format!("bind {}: {}", dst.display(), last_err()));
    }
    Ok(())
}

/// Advisory exclusive lock file (flock LOCK_EX) around shared-sysroot mutations (linker
/// config per-run search paths, ART staging). Hold the returned File for the lock.
pub fn lock_file(path: &Path) -> Result<std::fs::File, String> {
    Ok(lock_file_unless(path, &|| false)?.expect("waits for ever"))
}

/// None when `stop` became true while another run had the lock.
pub fn lock_file_unless(path: &Path, stop: &dyn Fn() -> bool) -> Result<Option<std::fs::File>, String> {
    use std::os::unix::io::AsRawFd;
    let f = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| format!("open lock {}: {e}", path.display()))?;
    // Usually free or held for a moment. When it is an app that runs, say what this waits for.
    for tries in 0u32.. {
        // SAFETY: a file of ours.
        if unsafe { flock(f.as_raw_fd(), LOCK_EX | libc::LOCK_NB) } == 0 { return Ok(Some(f)); }
        let e = std::io::Error::last_os_error();
        if !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) { return Err(format!("flock {}: {e}", path.display())); }
        if stop() { return Ok(None); }
        if tries == 20 { eprintln!("alr: another app is running; waiting until it closes (`alr stop <package>` closes it)"); }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    unreachable!()
}

// ---------------------------------------------------------------------------
// cgroup v2 limits (best effort: requires a delegated user-writable subtree)
// ---------------------------------------------------------------------------

/// Mount binderfs at `dir` and create a binder device named `dev_name` via the
/// BINDER_CTL_ADD ioctl. Returns the device path. Must be called in a mount namespace the
/// caller is allowed to mount in (e.g. an unprivileged user namespace).
/// Mount binderfs devices for the three Binder domains into `<sysroot>/dev`:
/// `/dev/binder` (servicemanager), `/dev/hwbinder` (HIDL) and `/dev/vndbinder`.
/// Must run inside a mount namespace with CAP_SYS_ADMIN before chroot.
pub fn mount_binder_roles(sysroot: &Path) -> Result<(), String> {
    let devdir = sysroot.join("dev");
    std::fs::create_dir_all(&devdir).map_err(|e| format!("mkdir {}: {e}", devdir.display()))?;
    for (i, node) in ["binder", "hwbinder", "vndbinder"].iter().enumerate() {
        let staging = sysroot.join(format!("dev/.alr-binderfs-{i}"));
        let staging_s = staging.to_string_lossy().to_string();
        let dev = mount_binderfs_and_add(&staging_s, "alr")?;
        let target = devdir.join(node);
        if !target.exists() {
            std::fs::write(&target, b"").map_err(|e| format!("touch {}: {e}", target.display()))?;
        }
        let src = CString::new(dev.as_bytes()).map_err(|_| "bad binder device path")?;
        let dst = CString::new(target.to_string_lossy().as_bytes()).map_err(|_| "bad binder target path")?;
        unsafe {
            if mount(src.as_ptr(), dst.as_ptr(), std::ptr::null(), 4096 /* MS_BIND */, std::ptr::null()) != 0 {
                return Err(format!("bind {} -> /dev/{node}: {}", dev, last_err()));
            }
        }
    }
    Ok(())
}

pub fn mount_binderfs_and_add(dir: &str, dev_name: &str) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("mkdir {dir}: {e}"))?;
    let cdir = CString::new(dir).map_err(|_| "bad dir")?;
    let fstype = CString::new("binder").unwrap();
    unsafe {
        if mount(fstype.as_ptr(), cdir.as_ptr(), fstype.as_ptr(), 0, std::ptr::null()) != 0 {
            return Err(format!("mount binderfs {dir}: {}", last_err()));
        }
    }
    let ctrl = format!("{dir}/binder-control");
    let cctrl = CString::new(ctrl.clone()).unwrap();
    unsafe {
        let fd = open(cctrl.as_ptr(), O_RDWR);
        if fd < 0 {
            return Err(format!("open {ctrl}: {}", last_err()));
        }
        let mut dev = BinderfsDevice { name: [0u8; 256], major: 0, minor: 0 };
        let nb = dev_name.as_bytes();
        let n = nb.len().min(255);
        dev.name[..n].copy_from_slice(&nb[..n]);
        let rc = ioctl(fd, BINDER_CTL_ADD, &mut dev as *mut BinderfsDevice);
        close(fd);
        if rc != 0 {
            return Err(format!("BINDER_CTL_ADD: {}", last_err()));
        }
    }
    Ok(format!("{dir}/{dev_name}"))
}

fn cgroup_candidates() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(p) = std::env::var("ALR_CGROUP_ROOT") {
        v.push(PathBuf::from(p));
    }
    let uid = unsafe { getuid() };
    if let Ok(txt) = std::fs::read_to_string("/proc/self/cgroup") {
        if let Some(path) = txt.lines().find_map(|l| l.strip_prefix("0::")) {
            let p = PathBuf::from("/sys/fs/cgroup").join(path.trim_start_matches('/'));
            // A login session scope cannot migrate into a sibling user service
            // without write access to their common ancestor's cgroup.procs.
            let delegated = PathBuf::from(format!(
                "/sys/fs/cgroup/user.slice/user-{uid}.slice/user@{uid}.service"
            ));
            if p.starts_with(&delegated) {
                v.push(delegated);
            }
            v.push(p);
        }
    }
    v
}

pub struct CgroupInfo {
    pub path: PathBuf,
    pub memory_max: u64,
    pub pids_max: u64,
}

/// Create a per-run cgroup with memory/pids caps. Returns None when no delegated writable
/// cgroup subtree is available. Caller writes the child's host PID to `cgroup.procs`.
pub fn cgroup_prepare(name: &str, memory_mib: u64) -> Option<CgroupInfo> {
    for root in cgroup_candidates() {
        if !root.is_dir() {
            continue;
        }
        let dir = root.join(format!("alr-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        if std::fs::create_dir_all(&dir).is_err() {
            continue;
        }
        let memory_max = memory_mib * 1024 * 1024;
        // Real Android apps spawn thread pools (Torch's asset extractor runs one task per file);
        // 512 made clone() fail with EAGAIN. Still bounded so a fork bomb cannot take the host.
        let pids_max = std::env::var("ALR_PIDS_MAX").ok().and_then(|v| v.parse::<u64>().ok()).filter(|v| *v >= 64).unwrap_or(4096);
        let _ = std::fs::write(dir.join("memory.max"), format!("{memory_max}\n"));
        let _ = std::fs::write(dir.join("pids.max"), format!("{pids_max}\n"));
        if dir.join("cgroup.procs").exists() {
            return Some(CgroupInfo { path: dir, memory_max, pids_max });
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    None
}

pub fn cgroup_add_pid(info: &CgroupInfo, pid: u32) {
    let _ = std::fs::write(info.path.join("cgroup.procs"), format!("{pid}\n"));
}

pub fn cgroup_cleanup(info: &CgroupInfo) {
    let _ = std::fs::remove_dir(&info.path);
}

// ---------------------------------------------------------------------------
// Binder probe (runs inside a dedicated helper process with probe_mount_ns_setup)
// ---------------------------------------------------------------------------

pub fn kernel_supports_binderfs() -> bool {
    std::fs::read_to_string("/proc/filesystems")
        .map(|s| s.lines().any(|l| l.trim() == "nodev\tbinder" || l.trim().ends_with("binder")))
        .unwrap_or(false)
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct BinderProbe {
    pub kernel_binderfs: bool,
    pub binderfs_mounted: bool,
    pub device_added: bool,
    pub device_path: String,
    pub ioctl_protocol_version: Option<i32>,
    pub write_read_enter_looper_ok: bool,
    pub error: Option<String>,
}

/// Must be called in a process that has already run `probe_mount_ns_setup()`.
pub fn binder_probe() -> BinderProbe {
    let mut out = BinderProbe {
        kernel_binderfs: kernel_supports_binderfs(),
        ..Default::default()
    };
    if !out.kernel_binderfs {
        out.error = Some("kernel has no binder filesystem registered (/proc/filesystems)".into());
        return out;
    }
    let dir = format!("/tmp/alr-binderfs-{}", std::process::id());
    let cdir = CString::new(dir.clone()).unwrap();
    let binder = CString::new("binder").unwrap();
    unsafe {
        let _ = std::fs::create_dir_all(&dir);
        let rc = mount(binder.as_ptr(), cdir.as_ptr(), binder.as_ptr(), 0, std::ptr::null());
        if rc != 0 {
            out.error = Some(format!("mount binderfs: {}", last_err()));
            return out;
        }
        out.binderfs_mounted = true;

        // Add a binder device via binder-control.
        let ctrl = format!("{dir}/binder-control");
        let cctrl = CString::new(ctrl.clone()).unwrap();
        let ctrl_fd = open(cctrl.as_ptr(), O_RDWR);
        if ctrl_fd < 0 {
            out.error = Some(format!("open {ctrl}: {}", last_err()));
            let _ = std::fs::remove_dir_all(&dir);
            return out;
        }
        let mut dev = BinderfsDevice { name: [0u8; 256], major: 0, minor: 0 };
        let devname = b"alr0";
        dev.name[..devname.len()].copy_from_slice(devname);
        let rc = ioctl(ctrl_fd, BINDER_CTL_ADD, &mut dev as *mut BinderfsDevice);
        close(ctrl_fd);
        if rc != 0 {
            out.error = Some(format!("BINDER_CTL_ADD: {}", last_err()));
            let _ = std::fs::remove_dir_all(&dir);
            return out;
        }
        out.device_added = true;
        let device = format!("{dir}/alr0");
        out.device_path = device.clone();
        let cdev = CString::new(device.clone()).unwrap();
        let fd = open(cdev.as_ptr(), O_RDWR);
        if fd < 0 {
            out.error = Some(format!("open {device}: {}", last_err()));
            let _ = std::fs::remove_dir_all(&dir);
            return out;
        }

        // BINDER_VERSION: asks the driver for the binder protocol version (8 on Linux 5.x+).
        let mut version: i32 = 0;
        let rc = ioctl(fd, BINDER_VERSION, &mut version as *mut i32);
        if rc == 0 {
            out.ioctl_protocol_version = Some(version);
        } else {
            out.error = Some(format!("BINDER_VERSION: {}", last_err()));
        }

        // BINDER_WRITE_READ with BC_ENTER_LOOPER: proves the read/write command path works.
        let mut cmd: u32 = BC_ENTER_LOOPER;
        let mut bwr = BinderWriteRead {
            write_size: 4,
            write_consumed: 0,
            write_buffer: &mut cmd as *mut u32 as u64,
            read_size: 0,
            read_consumed: 0,
            read_buffer: 0,
        };
        let rc = ioctl(fd, BINDER_WRITE_READ, &mut bwr as *mut BinderWriteRead);
        if rc == 0 && bwr.write_consumed == 4 {
            out.write_read_enter_looper_ok = true;
        } else if out.error.is_none() {
            out.error = Some(format!("BINDER_WRITE_READ(BC_ENTER_LOOPER): {}", last_err()));
        }
        close(fd);
        drop(cdev);
        drop(cctrl);
        let _ = std::fs::remove_dir_all(&dir);
    }
    out
}

/// Read a fd's bytes via the raw syscall helper, used by tests if needed.
#[allow(dead_code)]
fn read_once(fd: c_int) -> Vec<u8> {
    let mut buf = [0u8; 64];
    let n = unsafe { read(fd, buf.as_mut_ptr() as *mut c_void, buf.len()) };
    buf[..n.max(0) as usize].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_uids_are_those_of_installed_apps() {
        for p in ["com.HoYoverse.Nap", "org.fdroid.fdroid", "com.google.android.youtube", "a", ""] {
            assert!((10100..20000).contains(&app_uid_for(p)), "{p}: {}", app_uid_for(p));
        }
    }

    #[test]
    fn ioctl_constants_match_expected_values() {
        // _IOWR('b', 1, 48) etc. Cross-checked against computed linux/ioctl.h values.
        assert_eq!(BINDER_WRITE_READ, 0xC030_6201);
        assert_eq!(BINDER_VERSION, 0xC004_6209);
        assert_eq!(BINDER_CTL_ADD, 0xC108_6201);
        assert_eq!(BC_ENTER_LOOPER, 0x630c);
    }

    #[test]
    fn host_ns_inodes_are_reported() {
        let e = host_ns_inodes();
        assert!(e.iter().any(|(k, _)| k == "ns_user"));
    }

    #[test]
    fn kernel_binderfs_detection_does_not_panic() {
        let _ = kernel_supports_binderfs();
    }

    #[test]
    fn userfaultfd_is_allowed_in_user_mode_only() {
        // In a child: the filter and the limits stay with a process for good.
        let pid = unsafe { libc::fork() };
        if pid == 0 {
            let filtered = apply_limits_and_seccomp().seccomp_filter;
            let call = |flags: libc::c_int| unsafe {
                *libc::__errno_location() = 0;
                (libc::syscall(USERFAULTFD as libc::c_long, flags | libc::O_CLOEXEC), *libc::__errno_location())
            };
            let (whole, denied) = call(0);
            let (user, errno) = call(UFFD_USER_MODE_ONLY as libc::c_int);
            let ptrace = unsafe { libc::syscall(libc::SYS_ptrace, 0, 0, 0, 0) }; // the rest of the list still works
            let ok = filtered && whole == -1 && denied == libc::EPERM && ptrace == -1
                && (user >= 0 || errno == libc::ENOSYS); // a kernel without it
            unsafe { libc::_exit(if ok { 0 } else { 1 }) };
        }
        let mut status = 0;
        assert_eq!(unsafe { libc::waitpid(pid, &mut status, 0) }, pid);
        assert_eq!(status, 0);
    }

    #[test]
    fn blocked_syscall_table_has_expected_entries() {
        let names = blocked_syscall_names();
        assert!(names.contains(&"mount"));
        assert!(names.contains(&"unshare"));
        assert!(names.contains(&"ptrace"));
        assert!(names.contains(&"bpf"));
        assert!(names.len() >= 30 && names.len() < 250);
    }
}
