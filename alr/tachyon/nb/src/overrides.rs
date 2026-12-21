//! Symbol overrides: host functions that replace libc imports of guest libraries.
//! `lookup(name)` returns the address of an `extern "C"` (SysV) replacement or None.

pub fn lookup(name: &str) -> Option<u64> {
    if let Some(a) = crate::overrides_cb::lookup(name) {
        return Some(a);
    }
    crate::overrides_abi::lookup(name)
}
