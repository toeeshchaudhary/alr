//! Symbol overrides: host functions that replace libc imports of guest libraries.
//! `lookup(name)` returns the address of an `extern "C"` (SysV) replacement or None.

pub fn lookup(name: &str) -> Option<u64> {
    match name {
        "dlsym" => return Some(crate::diag::traced_dlsym as *const () as usize as u64),
        // Always on: guest libraries can dlopen other ARM64 libraries (see diag::traced_dlopen).
        "dlopen" => return Some(crate::diag::traced_dlopen as *const () as usize as u64),
        "dlclose" => return Some(crate::diag::guest_dlclose as *const () as usize as u64),
        // thread_local destructors in guest libraries: the host linker aborts on a dso_handle it does not
        // know (a guest module). Registering is a no-op for now: the destructors never run.
        "__cxa_thread_atexit_impl" => return Some(thread_atexit_noop as *const () as usize as u64),
        "dlerror" => return Some(crate::diag::traced_dlerror as *const () as usize as u64),
        _ => {}
    }
    if std::path::Path::new("/data/tachyon-bridge.log").exists() {
        match name {
            "free" => return Some(crate::diag::checked_free as *const () as usize as u64),
            _ => {}
        }
    }
    if let Some(a) = crate::overrides_cb::lookup(name) {
        return Some(a);
    }
    if let Some(a) = crate::overrides_ndk::lookup(name) {
        return Some(a);
    }
    if let Some(a) = crate::jumps::lookup(name) {
        return Some(a);
    }
    crate::overrides_abi::lookup(name)
}

extern "C" fn thread_atexit_noop(_dtor: u64, _arg: u64, _dso: u64) -> i32 {
    0
}
