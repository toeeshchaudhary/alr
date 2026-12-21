//! Diagnostics for guest code: guest backtraces and checked `free` (enabled only when the bridge
//! log file exists, i.e. when tracing is on).

use std::ffi::c_void;

extern "C" {
    fn free(p: *mut c_void);
}

/// "module+offset" for a guest address.
pub fn describe(addr: u64) -> String {
    for m in tachyon_bridge::elf::guest_modules() {
        // Modules are mapped contiguously above their load bias; accept anything within 1 GiB.
        if addr >= m.base && addr - m.base < (1 << 30) {
            let name = m.path.rsplit('/').next().unwrap_or(&m.path);
            return format!("{name}+{:#x}", addr - m.base);
        }
    }
    format!("{addr:#x}")
}

/// Walk the AArch64 frame-pointer chain of the CPU last run on this thread.
pub fn guest_backtrace() -> String {
    let cpu = tachyon_core::jit::last_cpu();
    if cpu.is_null() {
        return "<no guest cpu>".into();
    }
    let c = unsafe { &*cpu };
    let mut out = format!("pc={} lr={}", describe(c.pc), describe(c.x[30]));
    let mut fp = c.x[29];
    for _ in 0..24 {
        if fp == 0 || fp & 7 != 0 || fp < 0x10000 {
            break;
        }
        let (next, ret) = unsafe { (*(fp as *const u64), *((fp + 8) as *const u64)) };
        out.push_str(&format!(" <- {}", describe(ret)));
        if next <= fp {
            break;
        }
        fp = next;
    }
    out
}

/// `free` that reports obviously bogus pointers (with a guest backtrace) before forwarding.
pub extern "C" fn checked_free(p: *mut c_void) {
    if !p.is_null() && (p as usize) < 0x10000 {
        crate::trace(&format!("[diag] free({p:p}) from guest: {}", guest_backtrace()));
        let cpu = tachyon_core::jit::last_cpu();
        if !cpu.is_null() {
            let c = unsafe { &*cpu };
            crate::trace(&format!("[diag] x0..x8 = {:x?} x29={:#x} sp={:#x}", &c.x[..9], c.x[29], c.sp));
            // The caller's frame (android_main) sits at x29 of the frame that called us.
            let fp = c.x[29];
            let mut words = String::new();
            let top = unsafe { *(fp as *const u64) }; // caller's fp
            for i in 0..16u64 {
                let a = fp + i * 8;
                words.push_str(&format!("{:#x}:{:#x} ", a, unsafe { *(a as *const u64) }));
            }
            crate::trace(&format!("[diag] frame@{fp:#x} prev_fp={top:#x}: {words}"));
        }
    }
    unsafe { free(p) }
}

// --- dynamic loading tracing -------------------------------------------------------------

extern "C" {
    fn dlopen(name: *const std::ffi::c_char, flags: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
    fn dlerror() -> *const std::ffi::c_char;
}

fn cstr(p: *const std::ffi::c_char) -> String {
    if p.is_null() {
        "<null>".into()
    } else {
        unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

pub extern "C" fn traced_dlopen(name: *const std::ffi::c_char, flags: i32) -> *mut c_void {
    let h = unsafe { dlopen(name, flags) };
    crate::trace(&format!("[diag] dlopen({}, {flags:#x}) = {h:p}", cstr(name)));
    h
}

pub extern "C" fn traced_dlsym(handle: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void {
    // Guest dlsym of a symbol the bridge overrides (callback wrappers, ABI adapters) must yield
    // the override, exactly as a relocation against that name would.
    if !name.is_null() {
        if let Some(a) = crate::overrides::lookup(&cstr(name)) {
            crate::trace(&format!("[diag] dlsym({}) -> override", cstr(name)));
            return a as usize as *mut c_void;
        }
    }
    let p = unsafe { dlsym(handle, name) };
    crate::trace(&format!("[diag] dlsym({handle:p}, {}) = {p:p}", cstr(name)));
    p
}

pub extern "C" fn traced_dlerror() -> *const std::ffi::c_char {
    let e = unsafe { dlerror() };
    crate::trace(&format!("[diag] dlerror() = {}", cstr(e)));
    e
}
