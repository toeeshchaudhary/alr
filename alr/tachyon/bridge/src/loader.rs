//! Pluggable library loader interface.
//!
//! `loadLibrary` / `loadLibraryExt` hand the path to a `Loader` trait object.
//! The default implementation is the from-scratch ELF64 AArch64 loader in
//! `elf.rs`.

use crate::namespace::Namespace;
use std::ffi::{c_int, c_void};

/// TLS metadata for one loaded module. The actual thread pointer setup is the
/// translator's job; the bridge only assigns module ids and TP offsets and
/// records the initial image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TlsInfo {
    /// Static TLS module id (`R_AARCH64_TLS_DTPMOD64`).
    pub modid: u64,
    /// Offset of this module's TLS block from the thread pointer for
    /// initial-exec / local-exec access (`R_AARCH64_TLS_TPREL64` uses
    /// `tp_offset + st_value + addend`). Modules are packed from offset 0.
    pub tp_offset: u64,
    /// `p_memsz` of PT_TLS.
    pub size: u64,
    /// `p_align` of PT_TLS.
    pub align: u64,
    /// Guest address of the initial TLS image inside the mapped library.
    pub image_addr: u64,
    /// `p_filesz` of PT_TLS (bytes to copy from `image_addr` per thread).
    pub image_size: u64,
}

pub trait Loader: Send + Sync {
    /// Map and relocate `path`. Returns an opaque non-null handle.
    fn load(&self, path: &str, flag: c_int, ns: *mut Namespace) -> Result<*mut c_void, String>;

    /// Unmap a handle returned by `load`.
    fn unload(&self, handle: *mut c_void) -> Result<(), String>;

    /// Resolve an exported symbol to a guest address. Returns `None` if the
    /// symbol is not exported by this library (or its dependencies).
    fn resolve(&self, handle: *mut c_void, name: &str) -> Option<u64>;

    /// Initialization functions (`DT_INIT` followed by `DT_INIT_ARRAY`) in
    /// guest address space. Called by the bridge after load.
    fn init_functions(&self, handle: *mut c_void) -> Vec<u64> {
        let _ = handle;
        Vec::new()
    }

    /// True if `addr` lies in guest code/data loaded by this loader.
    fn contains_address(&self, addr: u64) -> bool {
        let _ = addr;
        false
    }

    /// TLS metadata for a loaded library, if it has a PT_TLS segment.
    fn tls_info(&self, handle: *mut c_void) -> Option<TlsInfo> {
        let _ = handle;
        None
    }

    /// Original path for a handle (diagnostics).
    fn path(&self, handle: *mut c_void) -> Option<String> {
        let _ = handle;
        None
    }
}
