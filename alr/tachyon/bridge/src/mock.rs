//! Mock loader for tests and bring-up without real AArch64 ELF files.

use crate::loader::{Loader, TlsInfo};
use crate::namespace::Namespace;
use std::collections::HashMap;
use std::ffi::{c_int, c_void};
use std::sync::Mutex;

struct MockLib {
    path: String,
    symbols: HashMap<String, u64>,
    init: Vec<u64>,
    ranges: Vec<(u64, u64)>,
}

struct MockState {
    next_handle: usize,
    libs: HashMap<usize, MockLib>,
    load_requests: Vec<(String, c_int, usize)>,
    fail_load: Option<String>,
}

pub struct MockLoader {
    state: Mutex<MockState>,
}

impl MockLoader {
    pub fn new() -> Self {
        MockLoader {
            state: Mutex::new(MockState {
                next_handle: 0x1000,
                libs: HashMap::new(),
                load_requests: Vec::new(),
                fail_load: None,
            }),
        }
    }

    /// Register a library reachable by `path`. Returns its synthetic handle.
    pub fn add_library(
        &self,
        path: &str,
        symbols: &[(&str, u64)],
        init: Vec<u64>,
        ranges: &[(u64, u64)],
    ) -> *mut c_void {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // Reuse an existing handle for the same path if present.
        if let Some((&h, _)) = s.libs.iter().find(|(_, l)| l.path == path) {
            return h as *mut c_void;
        }
        let h = s.next_handle;
        s.next_handle += 0x1000;
        let mut map = HashMap::new();
        for (k, v) in symbols {
            map.insert((*k).to_string(), *v);
        }
        s.libs.insert(
            h,
            MockLib {
                path: path.to_string(),
                symbols: map,
                init,
                ranges: ranges.to_vec(),
            },
        );
        h as *mut c_void
    }

    pub fn set_fail_load(&self, msg: Option<String>) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.fail_load = msg;
    }

    pub fn load_requests(&self) -> Vec<(String, c_int, usize)> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.load_requests.clone()
    }

    pub fn loaded_count(&self) -> usize {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.libs.len()
    }
}

impl Default for MockLoader {
    fn default() -> Self {
        Self::new()
    }
}

impl Loader for MockLoader {
    fn load(&self, path: &str, flag: c_int, ns: *mut Namespace) -> Result<*mut c_void, String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.load_requests
            .push((path.to_string(), flag, ns as usize));
        if let Some(msg) = &s.fail_load {
            return Err(msg.clone());
        }
        let Some((&h, _)) = s.libs.iter().find(|(_, l)| l.path == path) else {
            return Err(format!("mock loader: unknown library '{}'", path));
        };
        Ok(h as *mut c_void)
    }

    fn unload(&self, handle: *mut c_void) -> Result<(), String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.libs.remove(&(handle as usize)).is_none() {
            return Err("mock loader: unknown handle".to_string());
        }
        Ok(())
    }

    fn resolve(&self, handle: *mut c_void, name: &str) -> Option<u64> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.libs.get(&(handle as usize))?.symbols.get(name).copied()
    }

    fn init_functions(&self, handle: *mut c_void) -> Vec<u64> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.libs
            .get(&(handle as usize))
            .map(|l| l.init.clone())
            .unwrap_or_default()
    }

    fn contains_address(&self, addr: u64) -> bool {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.libs
            .values()
            .any(|l| l.ranges.iter().any(|(a, b)| addr >= *a && addr < *b))
    }

    fn tls_info(&self, _handle: *mut c_void) -> Option<TlsInfo> {
        None
    }

    fn path(&self, handle: *mut c_void) -> Option<String> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.libs.get(&(handle as usize)).map(|l| l.path.clone())
    }
}
