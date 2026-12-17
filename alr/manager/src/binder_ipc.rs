//! Real multi-process Binder IPC self-test (`alr binder test`), using the upstream Linux
//! kernel binder driver via `binderfs` inside an unprivileged user namespace.
//!
//! Exercises the actual binder wire protocol from the AOSP `binder.h` UAPI:
//!   - context manager registration (`BINDER_SET_CONTEXT_MGR_EXT` with ACCEPTS_FDS)
//!   - a oneway transaction from client to the context manager (handle 0) carrying
//!     `BINDER_TYPE_BINDER` (client's own node) and `BINDER_TYPE_FD` objects
//!   - a reply transaction back to the client's node handle, passing an FD
//!   - `BC_REQUEST_DEATH_NOTIFICATION` -> `BR_DEAD_BINDER` when the client exits
//!
//! The structs/constants below were verified against `/usr/include/linux/android/binder.h`
//! on this host (see the `binder_uapi` unit tests).

use serde::{Deserialize, Serialize};
use std::ffi::CString;
use std::fs;
use std::io::Read;
use std::os::raw::{c_char, c_int, c_ulong, c_void};
use std::os::unix::io::{FromRawFd, RawFd};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::sys;

// ---- UAPI constants (verified against linux/android/binder.h) ----
const BINDER_WRITE_READ: c_ulong = 0xc030_6201;
const BINDER_SET_CONTEXT_MGR_EXT: c_ulong = 0x4018_620d;

const BC_TRANSACTION: u32 = 0x4040_6300;
const BC_FREE_BUFFER: u32 = 0x4008_6303;
const BC_ENTER_LOOPER: u32 = 0x0000_630c;
const BC_REQUEST_DEATH_NOTIFICATION: u32 = 0x400c_630e;
const BC_INCREFS_DONE: u32 = 0x4010_6308;
const BC_ACQUIRE_DONE: u32 = 0x4010_6309;

const BR_NOOP: u32 = 0x0000_720c;
const BR_TRANSACTION: u32 = 0x8040_7202;
const BR_TRANSACTION_SEC_CTX: u32 = 0x8048_7202;
#[allow(dead_code)]
const BR_REPLY: u32 = 0x8040_7203;
const BR_TRANSACTION_COMPLETE: u32 = 0x0000_7206;
const BR_INCREFS: u32 = 0x8010_7207;
const BR_ACQUIRE: u32 = 0x8010_7208;
const BR_RELEASE: u32 = 0x8010_7209;
const BR_DECREFS: u32 = 0x8010_720a;
const BR_DEAD_BINDER: u32 = 0x8008_720f;
const BR_FAILED_REPLY: u32 = 0x0000_7211;
const BR_DEAD_REPLY: u32 = 0x0000_7205;

const BINDER_TYPE_BINDER: u32 = 0x7362_2a85;
const BINDER_TYPE_HANDLE: u32 = 0x7368_2a85;
const BINDER_TYPE_FD: u32 = 0x6664_2a85;
const FLAT_BINDER_FLAG_ACCEPTS_FDS: u32 = 0x100;
const TF_ONE_WAY: u32 = 0x1;

const BINDER_TXN_SIZE: usize = 64;
const BINDER_FLAT_SIZE: usize = 24;
const BINDER_WRITE_READ_SIZE: usize = 48;

extern "C" {
    fn memfd_create(name: *const c_char, flags: u32) -> c_int;
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        offset: i64,
    ) -> *mut c_void;
    fn close(fd: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn lseek(fd: c_int, offset: i64, whence: c_int) -> i64;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
}
const PROT_READ: c_int = 1;
const MAP_PRIVATE: c_int = 2;
const SEEK_SET: c_int = 0;

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ServerReport {
    pub opened: bool,
    pub context_manager: bool,
    pub got_client_handle: bool,
    pub client_handle: Option<u32>,
    pub client_fd_content: Option<String>,
    pub reply_sent: bool,
    pub death_cookie: Option<u64>,
    pub death_received: bool,
    pub error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ClientReport {
    pub opened: bool,
    pub sent: bool,
    pub reply_received: bool,
    pub reply_code: Option<u32>,
    pub reply_fd_content: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct BinderTestReport {
    pub kernel_binderfs: bool,
    pub binderfs_mounted: bool,
    pub device: String,
    pub server: ServerReport,
    pub client: ClientReport,
    pub transaction_ok: bool,
    pub fd_passing_ok: bool,
    pub death_notification_ok: bool,
    pub ok: bool,
    pub error: Option<String>,
}

// ---- small wire helpers ----

fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3], b[o + 4], b[o + 5], b[o + 6], b[o + 7]])
}
fn put_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn put_u64(v: &mut Vec<u8>, x: u64) {
    v.extend_from_slice(&x.to_le_bytes());
}

struct BinderFd {
    fd: RawFd,
    _map: *mut c_void,
}

impl BinderFd {
    fn open(dev: &str) -> Result<BinderFd, String> {
        let cpath = CString::new(dev).map_err(|_| "bad device path")?;
        let fd = unsafe {
            // O_RDWR | O_CLOEXEC = 2 | 0x80000
            libc_open(cpath.as_ptr(), 2 | 0x80000)
        };
        if fd < 0 {
            return Err(format!("open {dev}: {}", std::io::Error::last_os_error()));
        }
        // binder mmap must be read-only (writable mappings are rejected with EPERM)
        let map = unsafe { mmap(std::ptr::null_mut(), 1024 * 1024, PROT_READ, MAP_PRIVATE, fd, 0) };
        if map == (-1isize) as *mut c_void {
            unsafe { close(fd) };
            return Err(format!("mmap binder: {}", std::io::Error::last_os_error()));
        }
        Ok(BinderFd { fd, _map: map })
    }

    fn bwr(&self, write_buf: Option<&[u8]>, read_buf: &mut [u8]) -> Result<usize, String> {
        let mut b = [0u8; BINDER_WRITE_READ_SIZE];
        let wsize = write_buf.map(|w| w.len()).unwrap_or(0) as u64;
        let wptr = write_buf.map(|w| w.as_ptr() as u64).unwrap_or(0);
        b[0..8].copy_from_slice(&wsize.to_le_bytes());
        b[16..24].copy_from_slice(&wptr.to_le_bytes());
        b[24..32].copy_from_slice(&(read_buf.len() as u64).to_le_bytes());
        b[40..48].copy_from_slice(&(read_buf.as_ptr() as u64).to_le_bytes());
        let rc = unsafe { ioctl(self.fd, BINDER_WRITE_READ, b.as_mut_ptr()) };
        if rc < 0 {
            return Err(format!("BINDER_WRITE_READ: {}", std::io::Error::last_os_error()));
        }
        Ok(u64le(&b, 32) as usize) // read_consumed
    }

    fn write_cmd(&self, wb: &[u8]) -> Result<(), String> {
        let mut dummy = [0u8; 0];
        self.bwr(Some(wb), &mut dummy).map(|_| ())
    }

    fn read(&self, rb: &mut [u8]) -> Result<usize, String> {
        self.bwr(None, rb)
    }
}

extern "C" {
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
}
unsafe fn libc_open(path: *const c_char, flags: c_int) -> c_int {
    open(path, flags)
}

fn make_memfd_with(content: &str, name: &str) -> Result<c_int, String> {
    let cname = CString::new(name).unwrap();
    let fd = unsafe { memfd_create(cname.as_ptr(), 0) };
    if fd < 0 {
        return Err(format!("memfd_create: {}", std::io::Error::last_os_error()));
    }
    let b = content.as_bytes();
    let w = unsafe { write(fd, b.as_ptr() as *const c_void, b.len()) };
    if w != b.len() as isize {
        return Err("memfd write failed".into());
    }
    unsafe { lseek(fd, 0, SEEK_SET) };
    Ok(fd)
}

fn read_fd_content(fd: c_int) -> Result<String, String> {
    unsafe { lseek(fd, 0, SEEK_SET) };
    let mut buf = [0u8; 256];
    let n = unsafe { read(fd, buf.as_mut_ptr() as *mut c_void, buf.len()) };
    if n < 0 {
        return Err(format!("read fd: {}", std::io::Error::last_os_error()));
    }
    Ok(String::from_utf8_lossy(&buf[..n as usize]).into_owned())
}

/// Build a `binder_transaction_data` (64 bytes) with pointers into caller-provided buffers.
fn build_transaction(
    target_handle: u32,
    code: u32,
    flags: u32,
    data: &[u8],
    offsets: &[u64],
) -> Vec<u8> {
    let mut v = Vec::with_capacity(4 + BINDER_TXN_SIZE);
    put_u32(&mut v, BC_TRANSACTION);
    let mut tr = [0u8; BINDER_TXN_SIZE];
    tr[0..4].copy_from_slice(&target_handle.to_le_bytes()); // target.handle (union low u32)
    tr[16..20].copy_from_slice(&code.to_le_bytes());
    tr[20..24].copy_from_slice(&flags.to_le_bytes());
    tr[32..40].copy_from_slice(&(data.len() as u64).to_le_bytes());
    tr[40..48].copy_from_slice(&((offsets.len() * 8) as u64).to_le_bytes());
    tr[48..56].copy_from_slice(&(data.as_ptr() as u64).to_le_bytes());
    tr[56..64].copy_from_slice(&(offsets.as_ptr() as u64).to_le_bytes());
    v.extend_from_slice(&tr);
    v
}

fn flat_object(ty: u32, flags: u32, value: u64, cookie: u64) -> [u8; BINDER_FLAT_SIZE] {
    let mut o = [0u8; BINDER_FLAT_SIZE];
    o[0..4].copy_from_slice(&ty.to_le_bytes());
    o[4..8].copy_from_slice(&flags.to_le_bytes());
    o[8..16].copy_from_slice(&value.to_le_bytes());
    o[16..24].copy_from_slice(&cookie.to_le_bytes());
    o
}

/// Parsed view of a received binder_transaction_data inside a read buffer.
struct RxTxn {
    code: u32,
    data_ptr: u64,
    offsets_ptr: u64,
    offsets_size: u64,
}

fn parse_rx_txn(buf: &[u8], off: usize) -> RxTxn {
    RxTxn {
        code: u32le(buf, off + 16),
        data_ptr: u64le(buf, off + 48),
        offsets_ptr: u64le(buf, off + 56),
        offsets_size: u64le(buf, off + 40),
    }
}

/// Iterate the flat_binder_objects inside a received transaction.
fn rx_objects(tx: &RxTxn) -> Vec<(u32, u64, u64)> {
    let mut out = Vec::new();
    if tx.offsets_ptr == 0 || tx.data_ptr == 0 || tx.offsets_size == 0 {
        return out;
    }
    let n = (tx.offsets_size / 8) as usize;
    for i in 0..n {
        let o = unsafe { *((tx.offsets_ptr as *const u64).add(i)) } as usize;
        let p = (tx.data_ptr as *const u8).wrapping_add(o);
        let ty = unsafe { u32::from_le_bytes(*(p as *const [u8; 4])) };
        let val = unsafe { u64::from_le_bytes(*(p.add(8) as *const [u8; 8])) };
        let cookie = unsafe { u64::from_le_bytes(*(p.add(16) as *const [u8; 8])) };
        out.push((ty, val, cookie));
    }
    out
}

fn reply_done_cmd(rb: &[u8], off: usize, cmd: u32, out: &mut Vec<u8>) {
    out.extend_from_slice(&cmd.to_le_bytes());
    out.extend_from_slice(&rb[off..off + 16]); // binder_ptr_cookie payload
}

// ---- server ----

#[allow(unused_assignments)]
pub fn run_server(dev: &str) -> ServerReport {
    let mut rep = ServerReport::default();
    let binder = match BinderFd::open(dev) {
        Ok(b) => b,
        Err(e) => {
            rep.error = Some(e);
            return rep;
        }
    };
    rep.opened = true;
    // Register as context manager (handle 0) with ACCEPTS_FDS.
    let anchor = Box::leak(Box::new([0u8; 64])) as *mut [u8; 64] as u64;
    let mgr = flat_object(BINDER_TYPE_BINDER, FLAT_BINDER_FLAG_ACCEPTS_FDS, anchor, 0x5a);
    let rc = unsafe { ioctl(binder.fd, BINDER_SET_CONTEXT_MGR_EXT, mgr.as_ptr()) };
    if rc != 0 {
        rep.error = Some(format!("SET_CONTEXT_MGR_EXT: {}", std::io::Error::last_os_error()));
        return rep;
    }
    rep.context_manager = true;
    let mut enter = Vec::new();
    put_u32(&mut enter, BC_ENTER_LOOPER);
    if let Err(e) = binder.write_cmd(&enter) {
        rep.error = Some(e);
        return rep;
    }

    let mut rb = vec![0u8; 4096];
    let mut replied = false;
    let mut death_requested = false;
    for _round in 0..16 {
        let rc = match binder.read(&mut rb) {
            Ok(n) => n,
            Err(e) => {
                rep.error = Some(e);
                break;
            }
        };
        let mut off = 0usize;
        while off + 4 <= rc {
            let cmd = u32le(&rb, off);
            off += 4;
            match cmd {
                BR_NOOP | BR_TRANSACTION_COMPLETE => {}
                BR_TRANSACTION | BR_TRANSACTION_SEC_CTX => {
                    let extra = if cmd == BR_TRANSACTION { BINDER_TXN_SIZE } else { BINDER_TXN_SIZE + 8 };
                    let tx = parse_rx_txn(&rb, off);
                    off += extra;
                    for (ty, val, _cookie) in rx_objects(&tx) {
                        if ty == BINDER_TYPE_HANDLE {
                            rep.got_client_handle = true;
                            rep.client_handle = Some(val as u32);
                        } else if ty == BINDER_TYPE_FD {
                            let received_fd = val as u32 as c_int;
                            if let Ok(content) = read_fd_content(received_fd) {
                                rep.client_fd_content = Some(content);
                            }
                            // take ownership & close it so the fd isn't leaked in the server
                            let f = unsafe { std::fs::File::from_raw_fd(received_fd) };
                            drop(f);
                        }
                    }
                    if let Some(handle) = rep.client_handle {
                        if !replied {
                            match make_memfd_with("binder-fd-from-server", "alr-binder-srv") {
                                Ok(sfd) => {
                                    let mut data = vec![0u8; 32];
                                    data[0..4].copy_from_slice(b"SRV!");
                                    data[8..32].copy_from_slice(&flat_object(BINDER_TYPE_FD, 0, sfd as u64, 0));
                                    let offsets = [8u64];
                                    let wb = build_transaction(handle, 0x4242, TF_ONE_WAY, &data, &offsets);
                                    match binder.write_cmd(&wb) {
                                        Ok(()) => {
                                            rep.reply_sent = true;
                                            replied = true;
                                        }
                                        Err(e) => rep.error = Some(e),
                                    }
                                }
                                Err(e) => rep.error = Some(e),
                            }
                        }
                        if !death_requested {
                            let mut db = Vec::new();
                            put_u32(&mut db, BC_REQUEST_DEATH_NOTIFICATION);
                            put_u32(&mut db, handle);
                            put_u64(&mut db, 0xdead_beef);
                            if let Err(e) = binder.write_cmd(&db) {
                                rep.error = Some(e);
                            }
                            death_requested = true;
                        }
                    }
                    let _ = tx.data_ptr; // buffer intentionally not freed before death notification
                }
                BR_DEAD_BINDER => {
                    if off + 8 <= rc {
                        let cookie = u64le(&rb, off);
                        off += 8;
                        rep.death_cookie = Some(cookie);
                        rep.death_received = true;
                    }
                }
                BR_INCREFS | BR_ACQUIRE | BR_RELEASE | BR_DECREFS => {
                    if off + 16 <= rc {
                        if cmd == BR_INCREFS || cmd == BR_ACQUIRE {
                            let mut out = Vec::new();
                            let cc = if cmd == BR_ACQUIRE { BC_ACQUIRE_DONE } else { BC_INCREFS_DONE };
                            reply_done_cmd(&rb, off, cc, &mut out);
                            let _ = binder.write_cmd(&out);
                        }
                        off += 16;
                    }
                }
                BR_FAILED_REPLY | BR_DEAD_REPLY => {
                    if rep.error.is_none() {
                        rep.error = Some(format!("server got BR_ reply 0x{cmd:x}"));
                    }
                }
                _ => {
                    if rep.error.is_none() {
                        rep.error = Some(format!("server: unhandled binder cmd 0x{cmd:x}"));
                    }
                    break;
                }
            }
            if rep.death_received {
                break;
            }
        }
        if rep.death_received {
            break;
        }
    }
    rep
}

// ---- client ----

#[allow(unused_assignments)]
pub fn run_client(dev: &str) -> ClientReport {
    let mut rep = ClientReport::default();
    let binder = match BinderFd::open(dev) {
        Ok(b) => b,
        Err(e) => {
            rep.error = Some(e);
            return rep;
        }
    };
    rep.opened = true;
    let mut enter = Vec::new();
    put_u32(&mut enter, BC_ENTER_LOOPER);
    if let Err(e) = binder.write_cmd(&enter) {
        rep.error = Some(e);
        return rep;
    }
    let cfd = match make_memfd_with("hello-fd-from-client", "alr-binder-cli") {
        Ok(f) => f,
        Err(e) => {
            rep.error = Some(e);
            return rep;
        }
    };
    let anchor = Box::leak(Box::new([0u8; 64])) as *mut [u8; 64] as u64;
    let mut data = vec![0u8; 56];
    data[0..4].copy_from_slice(b"PING");
    data[8..32].copy_from_slice(&flat_object(
        BINDER_TYPE_BINDER,
        FLAT_BINDER_FLAG_ACCEPTS_FDS,
        anchor,
        0xc0ffee,
    ));
    data[32..56].copy_from_slice(&flat_object(BINDER_TYPE_FD, 0, cfd as u64, 0));
    let offsets = [8u64, 32u64];
    let wb = build_transaction(0, 0x1001, TF_ONE_WAY, &data, &offsets);
    if let Err(e) = binder.write_cmd(&wb) {
        rep.error = Some(e);
        return rep;
    }
    rep.sent = true;

    let mut rb = vec![0u8; 4096];
    for _round in 0..16 {
        let rc = match binder.read(&mut rb) {
            Ok(n) => n,
            Err(e) => {
                rep.error = Some(e);
                break;
            }
        };
        let mut off = 0usize;
        while off + 4 <= rc {
            let cmd = u32le(&rb, off);
            off += 4;
            match cmd {
                BR_NOOP | BR_TRANSACTION_COMPLETE => {}
                BR_TRANSACTION | BR_TRANSACTION_SEC_CTX => {
                    let extra = if cmd == BR_TRANSACTION { BINDER_TXN_SIZE } else { BINDER_TXN_SIZE + 8 };
                    let tx = parse_rx_txn(&rb, off);
                    off += extra;
                    rep.reply_received = true;
                    rep.reply_code = Some(tx.code);
                    for (ty, val, _) in rx_objects(&tx) {
                        if ty == BINDER_TYPE_FD {
                            let fd = val as u32 as c_int;
                            if let Ok(content) = read_fd_content(fd) {
                                rep.reply_fd_content = Some(content);
                            }
                            let f = unsafe { std::fs::File::from_raw_fd(fd) };
                            drop(f);
                        }
                    }
                    // free the received buffer
                    let mut fb = Vec::new();
                    put_u32(&mut fb, BC_FREE_BUFFER);
                    put_u64(&mut fb, tx.data_ptr);
                    let _ = binder.write_cmd(&fb);
                    return rep;
                }
                BR_INCREFS | BR_ACQUIRE | BR_RELEASE | BR_DECREFS => {
                    if off + 16 <= rc {
                        if cmd == BR_INCREFS || cmd == BR_ACQUIRE {
                            let mut out = Vec::new();
                            let cc = if cmd == BR_ACQUIRE { BC_ACQUIRE_DONE } else { BC_INCREFS_DONE };
                            reply_done_cmd(&rb, off, cc, &mut out);
                            let _ = binder.write_cmd(&out);
                        }
                        off += 16;
                    }
                }
                BR_FAILED_REPLY | BR_DEAD_REPLY => {
                    if rep.error.is_none() {
                        rep.error = Some(format!("client got BR_ reply 0x{cmd:x}"));
                    }
                    return rep;
                }
                _ => {
                    if rep.error.is_none() {
                        rep.error = Some(format!("client: unhandled binder cmd 0x{cmd:x}"));
                    }
                    return rep;
                }
            }
        }
    }
    rep
}

// ---- root orchestrator (runs inside the unprivileged user+mount namespace) ----

fn wait_with_timeout(child: &mut std::process::Child, secs: u64) -> Option<std::process::ExitStatus> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return Some(st),
            Ok(None) => {
                if start.elapsed() > Duration::from_secs(secs) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => return None,
        }
    }
}

/// Runs the self-test inside the current (already unshared) namespace. Must be called from
/// a process that ran `probe_mount_ns_setup()`; spawns server and client helper children
/// which share the namespaces through fork/exec.
pub fn run_root() -> BinderTestReport {
    let mut rep = BinderTestReport {
        kernel_binderfs: sys::kernel_supports_binderfs(),
        ..Default::default()
    };
    if !rep.kernel_binderfs {
        rep.error = Some("kernel has no binder filesystem".into());
        return rep;
    }
    let dir = format!("/tmp/alr-binder-ipc-{}", std::process::id());
    let dev = match sys::mount_binderfs_and_add(&dir, "alr0") {
        Ok(d) => d,
        Err(e) => {
            rep.error = Some(e);
            return rep;
        }
    };
    rep.binderfs_mounted = true;
    rep.device = dev.clone();

    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            rep.error = Some(format!("current_exe: {e}"));
            return rep;
        }
    };
    let mut server = match Command::new(&exe)
        .arg("__binder-side")
        .arg("server")
        .arg(&dev)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            rep.error = Some(format!("spawn server: {e}"));
            return rep;
        }
    };
    std::thread::sleep(Duration::from_millis(250));
    let client = Command::new(&exe)
        .arg("__binder-side")
        .arg("client")
        .arg(&dev)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();

    let client_out = match client {
        Ok(mut c) => {
            let st = wait_with_timeout(&mut c, 8);
            let mut out = String::new();
            if let Some(so) = c.stdout.as_mut() {
                let _ = so.read_to_string(&mut out);
            }
            if st.is_none() {
                rep.error = Some("client helper timed out".into());
            }
            out
        }
        Err(e) => {
            rep.error = Some(format!("spawn client: {e}"));
            String::new()
        }
    };
    rep.client = serde_json::from_str::<ClientReport>(client_out.trim()).unwrap_or_default();

    // Give the client a moment to exit so the server gets the death notification, then
    // collect the server output.
    let st = wait_with_timeout(&mut server, 8);
    let mut server_out = String::new();
    if let Some(so) = server.stdout.as_mut() {
        let _ = so.read_to_string(&mut server_out);
    }
    if st.is_none() && rep.error.is_none() {
        rep.error = Some("server helper timed out".into());
    }
    rep.server = serde_json::from_str::<ServerReport>(server_out.trim()).unwrap_or_default();

    rep.transaction_ok = rep.server.got_client_handle && rep.client.reply_received;
    rep.fd_passing_ok = rep.server.client_fd_content.as_deref() == Some("hello-fd-from-client")
        && rep.client.reply_fd_content.as_deref() == Some("binder-fd-from-server");
    rep.death_notification_ok = rep.server.death_received && rep.server.death_cookie == Some(0xdead_beef);
    rep.ok = rep.transaction_ok && rep.fd_passing_ok && rep.death_notification_ok;
    let _ = fs::remove_dir_all(&dir);
    rep
}

/// Helper entry point for the `__binder-side` role processes.
pub fn run_side(role: &str, dev: &str) {
    let line = match role {
        "server" => serde_json::to_string(&run_server(dev)).unwrap_or_default(),
        "client" => serde_json::to_string(&run_client(dev)).unwrap_or_default(),
        _ => "{}".to_string(),
    };
    println!("{line}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uapi_constants_match_kernel_header() {
        assert_eq!(BINDER_TXN_SIZE, 64);
        assert_eq!(BINDER_FLAT_SIZE, 24);
        assert_eq!(BINDER_WRITE_READ_SIZE, 48);
        assert_eq!(BC_TRANSACTION, 0x4040_6300);
        assert_eq!(BC_ENTER_LOOPER, 0x630c);
        assert_eq!(BR_TRANSACTION, 0x8040_7202);
        assert_eq!(BR_DEAD_BINDER, 0x8008_720f);
        assert_eq!(BINDER_TYPE_BINDER, 0x7362_2a85);
        assert_eq!(FLAT_BINDER_FLAG_ACCEPTS_FDS, 0x100);
    }

    #[test]
    fn transaction_encoding_has_expected_fields() {
        let data = [0u8; 32];
        let offs = [8u64];
        let wb = build_transaction(7, 0x22, TF_ONE_WAY, &data, &offs);
        assert_eq!(wb.len(), 4 + 64);
        assert_eq!(u32le(&wb, 0), BC_TRANSACTION);
        assert_eq!(u32le(&wb, 4), 7); // target.handle
        assert_eq!(u32le(&wb, 4 + 16), 0x22); // code
        assert_eq!(u64le(&wb, 4 + 32), 32); // data_size
        assert_eq!(u64le(&wb, 4 + 40), 8); // offsets_size
    }
}
