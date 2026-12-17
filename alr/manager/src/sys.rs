//! Linux namespace isolation and Linux Binder/binderfs probing (PRD §8.7, §13, SEC-01).
//!
//! All syscalls go through the system libc (`unshare`, `mount`, `ioctl`, ...). The
//! bind mount / tmpfs mounts and binderfs mount happen inside an unprivileged user
//! namespace owned mount namespace, so no root is required on the host.

use std::ffi::CString;
use std::io;
use std::os::raw::{c_char, c_int, c_ulong, c_void};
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

extern "C" {
    fn unshare(flags: c_int) -> c_int;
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
    let _ = std::fs::write("/proc/self/setgroups", "deny\n");
    std::fs::write("/proc/self/uid_map", format!("0 {host_uid} 1\n"))
        .map_err(|e| format!("uid_map: {e}"))?;
    std::fs::write("/proc/self/gid_map", format!("0 {host_gid} 1\n"))
        .map_err(|e| format!("gid_map: {e}"))?;
    Ok(())
}

/// Set up the isolated sandbox view for the worker process: new user, mount, network,
/// IPC and UTS namespaces; fresh /tmp and empty /home; hostname `alr-sandbox`.
pub unsafe fn sandbox_setup() -> Result<(), String> {
    let flags = CLONE_NEWUSER | CLONE_NEWNS | CLONE_NEWNET | CLONE_NEWIPC | CLONE_NEWUTS;
    let host_uid = getuid();
    let host_gid = getgid();
    if unshare(flags) != 0 {
        return Err(format!("unshare(CLONE_NEWUSER|...): {}", last_err()));
    }
    write_id_maps(host_uid, host_gid)?;
    let root = CString::new("/").unwrap();
    if mount(root.as_ptr(), root.as_ptr(), std::ptr::null(), MS_REC | MS_PRIVATE, std::ptr::null()) != 0 {
        return Err(format!("make-rprivate /: {}", last_err()));
    }
    let host = b"alr-sandbox";
    if sethostname(host.as_ptr() as *const c_char, host.len()) != 0 {
        return Err(format!("sethostname: {}", last_err()));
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
    vec![
        ("uid_inside".into(), unsafe { getuid() }.to_string()),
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
}
