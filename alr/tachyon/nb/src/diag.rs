//! Diagnostics for guest code: guest backtraces and checked `free` (enabled only when the bridge
//! log file exists, i.e. when tracing is on).

use std::ffi::c_void;

extern "C" {
    fn free(p: *mut c_void);
}

/// "module+offset" for a guest address.
pub fn describe(addr: u64) -> String {
    // The module with the highest base at or below the address (modules are mapped back to back).
    let best = tachyon_bridge::elf::guest_modules()
        .into_iter()
        .filter(|m| addr >= m.base && addr - m.base < (1 << 30))
        .max_by_key(|m| m.base);
    match best {
        Some(m) => {
            let name = m.path.rsplit('/').next().unwrap_or(&m.path).to_string();
            format!("{name}+{:#x}", addr - m.base)
        }
        None => format!("{addr:#x}"),
    }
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

thread_local! {
    static GUEST_DLERROR: std::cell::RefCell<Option<std::ffi::CString>> = const { std::cell::RefCell::new(None) };
}

fn set_guest_dlerror(msg: String) {
    GUEST_DLERROR.with(|e| *e.borrow_mut() = std::ffi::CString::new(msg.replace('\0', "")).ok());
}

pub extern "C" fn traced_dlopen(name: *const std::ffi::c_char, flags: i32) -> *mut c_void {
    // An ARM64 library opening another ARM64 library: the host linker cannot load it, so the
    // Tachyon loader does (libtorch_client.so -> libtorch_world.so).
    if !name.is_null() {
        if let Some(r) = tachyon_bridge::guest_dlopen(&cstr(name), flags) {
            return match r {
                Ok(h) => {
                    crate::trace(&format!("[diag] guest dlopen({}) = {h:p}", cstr(name)));
                    h
                }
                Err(e) => {
                    crate::trace(&format!("[diag] guest dlopen({}) failed: {e}", cstr(name)));
                    set_guest_dlerror(e);
                    std::ptr::null_mut()
                }
            };
        }
    }
    let h = unsafe { dlopen(name, flags) };
    crate::trace(&format!("[diag] dlopen({}, {flags:#x}) = {h:p}", cstr(name)));
    h
}

pub extern "C" fn guest_dlclose(handle: *mut c_void) -> i32 {
    if tachyon_bridge::is_guest_handle(handle) {
        return 0; // guest libraries stay mapped for the life of the process
    }
    extern "C" {
        fn dlclose(h: *mut c_void) -> i32;
    }
    unsafe { dlclose(handle) }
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
    if !name.is_null() && tachyon_bridge::is_guest_handle(handle) {
        let r = tachyon_bridge::guest_dlsym(handle, &cstr(name));
        crate::trace(&format!("[diag] guest dlsym({handle:p}, {}) = {r:x?}", cstr(name)));
        return match r {
            Some(a) => a as usize as *mut c_void,
            None => {
                set_guest_dlerror(format!("undefined symbol: {}", cstr(name)));
                std::ptr::null_mut()
            }
        };
    }
    let p = unsafe { dlsym(handle, name) };
    crate::trace(&format!("[diag] dlsym({handle:p}, {}) = {p:p}", cstr(name)));
    p
}

pub extern "C" fn traced_dlerror() -> *const std::ffi::c_char {
    let ours = GUEST_DLERROR.with(|e| e.borrow_mut().take());
    if let Some(msg) = ours {
        // One small string per failing guest dlopen/dlsym; leaking keeps the pointer valid.
        return Box::leak(msg.into_boxed_c_str()).as_ptr();
    }
    let e = unsafe { dlerror() };
    crate::trace(&format!("[diag] dlerror() = {}", cstr(e)));
    e
}
