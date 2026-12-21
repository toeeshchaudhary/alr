//! Symbol overrides: host functions that replace libc imports of guest libraries.
//! `lookup(name)` returns the address of an `extern "C"` (SysV) replacement or None.

pub fn lookup(name: &str) -> Option<u64> {
    match name {
        "dlsym" => return Some(crate::diag::traced_dlsym as *const () as usize as u64),
        _ => {}
    }
    if std::path::Path::new("/data/tachyon-bridge.log").exists() {
        match name {
            "free" => return Some(crate::diag::checked_free as *const () as usize as u64),
            "dlopen" => return Some(crate::diag::traced_dlopen as *const () as usize as u64),
            "dlerror" => return Some(crate::diag::traced_dlerror as *const () as usize as u64),
            _ => {}
        }
    }
    if let Some(a) = crate::overrides_cb::lookup(name) {
        return Some(a);
    }
    crate::overrides_abi::lookup(name)
}
