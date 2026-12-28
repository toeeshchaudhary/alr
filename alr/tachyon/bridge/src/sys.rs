//! Thin, dependency-free bindings for the few libc calls the loader needs.

use std::ffi::c_void;
use std::sync::atomic::{AtomicI64, Ordering};

pub const PROT_NONE: i32 = 0x0;
pub const PROT_READ: i32 = 0x1;
pub const PROT_WRITE: i32 = 0x2;
pub const PROT_EXEC: i32 = 0x4;

pub const MAP_PRIVATE: i32 = 0x02;
pub const MAP_FIXED: i32 = 0x10;
pub const MAP_ANONYMOUS: i32 = 0x20;
pub const MAP_FIXED_NOREPLACE: i32 = 0x100000;

pub const MAP_FAILED: *mut c_void = usize::MAX as *mut c_void;

pub const PAGE_SIZE: u64 = 4096;

extern "C" {
    fn mmap(
        addr: *mut c_void,
        length: usize,
        prot: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut c_void;
    fn munmap(addr: *mut c_void, length: usize) -> i32;
    fn mprotect(addr: *mut c_void, len: usize, prot: i32) -> i32;
    fn dlsym(handle: *mut c_void, symbol: *const std::ffi::c_char) -> *mut c_void;
    fn dlopen(filename: *const std::ffi::c_char, flags: i32) -> *mut c_void;
    fn dlerror() -> *const std::ffi::c_char;
}

/// `RTLD_DEFAULT` on glibc/bionic.
const RTLD_DEFAULT: *mut c_void = std::ptr::null_mut();

pub fn map_anon(len: usize, prot: i32) -> Result<*mut u8, String> {
    let flags = MAP_PRIVATE | MAP_ANONYMOUS;
    let p = unsafe { mmap(std::ptr::null_mut(), len, prot, flags, -1, 0) };
    if p == MAP_FAILED {
        return Err(format!("mmap(len={:#x}, prot={}) failed", len, prot));
    }
    Ok(p as *mut u8)
}

/// Reserve memory at an exact address (used for ET_EXEC identity mapping).
pub fn map_fixed_noreplace(addr: u64, len: usize, prot: i32) -> Result<*mut u8, String> {
    let flags = MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE;
    let p = unsafe { mmap(addr as *mut c_void, len, prot, flags, -1, 0) };
    if p == MAP_FAILED {
        // The kernel may return a different address if MAP_FIXED_NOREPLACE is
        // unknown to very old kernels; treat mismatch as failure.
        return Err(format!("mmap fixed at {:#x} (len={:#x}) failed", addr, len));
    }
    if p as u64 != addr {
        let _ = unsafe { munmap(p, len) };
        return Err(format!(
            "mmap fixed at {:#x} returned unexpected address {:#x}",
            addr, p as u64
        ));
    }
    Ok(p as *mut u8)
}

/// Put a private, writable mapping of `file` from `offset` on over `[addr, addr + len)`, inside memory
/// the caller reserved. With `exec`, only if the pages may be made executable later (not so on a
/// `noexec` mount). False if it cannot be done; the memory is then still a private, writable one,
/// but its content is undefined.
pub fn map_file_over(addr: u64, len: usize, file: &std::fs::File, offset: u64, exec: bool) -> bool {
    use std::os::fd::AsRawFd;
    let prot = if exec { PROT_READ | PROT_EXEC } else { PROT_READ | PROT_WRITE };
    let at = addr as *mut c_void;
    // SAFETY: the range is the caller's own.
    unsafe {
        let p = mmap(at, len, prot, MAP_PRIVATE | MAP_FIXED, file.as_raw_fd(), offset as i64);
        if p == at && (!exec || mprotect(at, len, PROT_READ | PROT_WRITE) == 0) {
            return true;
        }
        mmap(at, len, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0);
    }
    false
}

pub fn unmap(addr: *mut u8, len: usize) -> Result<(), String> {
    let r = unsafe { munmap(addr as *mut c_void, len) };
    if r != 0 {
        return Err(format!("munmap({:p}, {:#x}) failed", addr, len));
    }
    Ok(())
}

pub fn protect(addr: *mut u8, len: usize, prot: i32) -> Result<(), String> {
    if len == 0 {
        return Ok(());
    }
    let r = unsafe { mprotect(addr as *mut c_void, len, prot) };
    if r != 0 {
        return Err(format!(
            "mprotect({:p}, {:#x}, {}) failed",
            addr, len, prot
        ));
    }
    Ok(())
}

/// Host symbol lookup used as a last-resort fallback for undefined symbols
/// (e.g. thunked bionic/libc symbols). Returns 0 if not found.
pub fn host_dlsym(name: &str) -> u64 {
    let Ok(cname) = std::ffi::CString::new(name) else {
        return 0;
    };
    let p = unsafe { dlsym(RTLD_DEFAULT, cname.as_ptr()) };
    if !p.is_null() {
        return p as usize as u64;
    }
    // Host (x86-64) libraries opened on behalf of guest DT_NEEDED entries.
    let handles = HOST_LIBS.lock().unwrap_or_else(|e| e.into_inner());
    for &h in handles.iter() {
        let p = unsafe { dlsym(h as *mut c_void, cname.as_ptr()) };
        if !p.is_null() {
            return p as usize as u64;
        }
    }
    0
}

static HOST_LIBS: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

/// Open a native (host-architecture) library by path or soname so that guest imports of its
/// symbols resolve to the host implementation. Returns false if it cannot be opened.
pub fn host_dlopen(name: &str) -> bool {
    let Ok(cname) = std::ffi::CString::new(name) else {
        return false;
    };
    let h = unsafe { dlopen(cname.as_ptr(), 2 | 0x100) }; // RTLD_NOW | RTLD_GLOBAL
    if h.is_null() {
        return false;
    }
    let mut v = HOST_LIBS.lock().unwrap_or_else(|e| e.into_inner());
    if !v.contains(&(h as usize)) {
        v.push(h as usize);
    }
    true
}

static NATIVE: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

/// Open a library built for this computer that ART handed to the bridge. The handle stays open.
pub fn open_native(path: &str) -> Result<*mut c_void, String> {
    let cpath = std::ffi::CString::new(path).map_err(|e| e.to_string())?;
    let h = unsafe { dlopen(cpath.as_ptr(), 2) }; // RTLD_NOW
    if h.is_null() {
        let e = unsafe { dlerror() };
        if e.is_null() { return Err("dlopen failed".into()); }
        return Err(unsafe { std::ffi::CStr::from_ptr(e) }.to_string_lossy().into_owned());
    }
    let mut v = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    if !v.contains(&(h as usize)) { v.push(h as usize); }
    Ok(h)
}

pub fn is_native(handle: *mut c_void) -> bool {
    NATIVE.lock().unwrap_or_else(|e| e.into_inner()).contains(&(handle as usize))
}

/// A symbol of an `open_native` library; null if it has none by that name.
pub fn native_symbol(handle: *mut c_void, name: &str) -> *mut c_void {
    let Ok(name) = std::ffi::CString::new(name) else { return std::ptr::null_mut() };
    unsafe { dlsym(handle, name.as_ptr()) }
}

/// e_machine of an ELF file, if it is one.
pub fn elf_machine(path: &str) -> Option<u16> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = [0u8; 20];
    f.read_exact(&mut h).ok()?;
    if &h[..4] != b"\x7fELF" {
        return None;
    }
    Some(u16::from_le_bytes([h[18], h[19]]))
}

// Keep an atomic available so tests can observe mmap accounting without extra
// dependencies.
static MAP_CALLS: AtomicI64 = AtomicI64::new(0);

pub fn bump_map_counter() {
    MAP_CALLS.fetch_add(1, Ordering::Relaxed);
}

pub fn map_counter() -> i64 {
    MAP_CALLS.load(Ordering::Relaxed)
}
