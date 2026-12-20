//! Bridge-side linker namespace bookkeeping.
//!
//! The real Android linker owns namespaces; for translated libraries the
//! bridge only has to remember search paths and per-namespace links so the
//! default ELF loader can locate `DT_NEEDED` dependencies consistently.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// Opaque to C (passed as `struct native_bridge_namespace_t *`).
#[repr(C)]
pub struct Namespace {
    pub(crate) name: String,
    pub(crate) ld_library_path: String,
    pub(crate) default_library_path: String,
    pub(crate) ns_type: u64,
    pub(crate) permitted_when_isolated_path: String,
    pub(crate) parent: *mut Namespace,
}

struct NsLink {
    from: usize,
    to: usize,
    sonames: Vec<String>,
}

struct NsStore {
    all: Vec<Box<Namespace>>,
    by_name: HashMap<String, *mut Namespace>,
    links: Vec<NsLink>,
}

// The raw pointers point into `all` (Box allocations), which stay alive for
// the lifetime of the store.
unsafe impl Send for NsStore {}

static STORE: OnceLock<Mutex<NsStore>> = OnceLock::new();

fn store() -> &'static Mutex<NsStore> {
    STORE.get_or_init(|| {
        Mutex::new(NsStore {
            all: Vec::new(),
            by_name: HashMap::new(),
            links: Vec::new(),
        })
    })
}

fn lock_store() -> std::sync::MutexGuard<'static, NsStore> {
    store().lock().unwrap_or_else(|e| e.into_inner())
}

pub fn reset() {
    let mut s = lock_store();
    s.all.clear();
    s.by_name.clear();
    s.links.clear();
}

fn split_paths(p: &str) -> Vec<String> {
    p.split(':')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect()
}

pub fn create(
    name: &str,
    ld_library_path: &str,
    default_library_path: &str,
    ns_type: u64,
    permitted_when_isolated_path: &str,
    parent: *mut Namespace,
) -> *mut Namespace {
    let mut s = lock_store();
    if let Some(existing) = s.by_name.get(name) {
        return *existing;
    }
    let mut ns = Box::new(Namespace {
        name: name.to_string(),
        ld_library_path: ld_library_path.to_string(),
        default_library_path: default_library_path.to_string(),
        ns_type,
        permitted_when_isolated_path: permitted_when_isolated_path.to_string(),
        parent,
    });
    let ptr: *mut Namespace = &mut *ns as *mut Namespace;
    s.all.push(ns);
    if !name.is_empty() {
        s.by_name.insert(name.to_string(), ptr);
    }
    ptr
}

pub fn is_valid(ptr: *mut Namespace) -> bool {
    if ptr.is_null() {
        return false;
    }
    let s = lock_store();
    s.all.iter().any(|ns| (&**ns as *const Namespace) as *mut Namespace == ptr)
}

pub fn link(from: *mut Namespace, to: *mut Namespace, shared_libs_sonames: &str) -> bool {
    let mut s = lock_store();
    let valid = |p: *mut Namespace| {
        s.all
            .iter()
            .any(|ns| (&**ns as *const Namespace) as *mut Namespace == p)
    };
    if !valid(from) || !valid(to) {
        return false;
    }
    let sonames: Vec<String> = shared_libs_sonames
        .split(|c| c == ':' || c == ' ' || c == ',')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect();
    s.links.push(NsLink {
        from: from as usize,
        to: to as usize,
        sonames,
    });
    true
}

pub fn namespaces_for_soname_share(soname: &str) -> bool {
    let _ = soname;
    false
}

/// Search directories for `ns` (ld_library_path first, then default path).
pub fn search_paths(ns: *mut Namespace) -> Vec<String> {
    if ns.is_null() {
        return Vec::new();
    }
    let s = lock_store();
    let Some(found) = s
        .all
        .iter()
        .find(|n| (&***n as *const Namespace) as *mut Namespace == ns)
    else {
        return Vec::new();
    };
    let mut out = split_paths(&found.ld_library_path);
    out.extend(split_paths(&found.default_library_path));
    out
}

/// Directories added through `linkNamespaces(from, to, ...)` that are visible
/// from `ns` when searching for `soname`.
pub fn linked_search_paths(ns: *mut Namespace, soname: &str) -> Vec<String> {
    if ns.is_null() {
        return Vec::new();
    }
    let s = lock_store();
    let mut out = Vec::new();
    for link in &s.links {
        if link.from != ns as usize {
            continue;
        }
        let matches = link.sonames.is_empty()
            || link
                .sonames
                .iter()
                .any(|p| p == soname || p == "*" || soname.starts_with(p.trim_end_matches('*')));
        if !matches {
            continue;
        }
        if let Some(target) = s.all.iter().find(|n| {
            (&***n as *const Namespace) as *mut Namespace == link.to as *mut Namespace
        }) {
            for p in split_paths(&target.ld_library_path)
                .into_iter()
                .chain(split_paths(&target.default_library_path))
            {
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
    }
    out
}

fn default_exported(name: &str) -> Option<Namespace> {
    match name {
        "system" | "default" => Some(Namespace {
            name: name.to_string(),
            ld_library_path: String::new(),
            default_library_path: "/system/lib64/arm64:/system/lib64".to_string(),
            ns_type: 0,
            permitted_when_isolated_path: String::new(),
            parent: std::ptr::null_mut(),
        }),
        "vendor" | "sphal" => Some(Namespace {
            name: name.to_string(),
            ld_library_path: String::new(),
            default_library_path:
                "/vendor/lib64/arm64:/vendor/lib64:/system/lib64/arm64:/system/lib64".to_string(),
            ns_type: 0,
            permitted_when_isolated_path: String::new(),
            parent: std::ptr::null_mut(),
        }),
        "classloader-namespace" => Some(Namespace {
            name: name.to_string(),
            ld_library_path: String::new(),
            default_library_path: "/system/lib64/arm64:/system/lib64".to_string(),
            ns_type: 0,
            permitted_when_isolated_path: String::new(),
            parent: std::ptr::null_mut(),
        }),
        _ => None,
    }
}

/// Get (or lazily create) an exported namespace by name.
pub fn get_exported(name: &str) -> Option<*mut Namespace> {
    {
        let s = lock_store();
        if let Some(p) = s.by_name.get(name) {
            return Some(*p);
        }
    }
    let ns = default_exported(name)?;
    let ptr = Box::into_raw(Box::new(ns));
    let mut s = lock_store();
    // Race-safe: if another thread inserted one, use that and free ours.
    if let Some(existing) = s.by_name.get(name) {
        let existing = *existing;
        drop(s);
        unsafe { drop(Box::from_raw(ptr)) };
        return Some(existing);
    }
    s.by_name.insert(name.to_string(), ptr);
    // Keep ownership in `all` via Box::from_raw then push (ptr stays valid).
    let boxed = unsafe { Box::from_raw(ptr) };
    s.all.push(boxed);
    Some(ptr)
}

pub fn get_vendor() -> *mut Namespace {
    get_exported("sphal").unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn create_link_and_paths() {
        let _g = LOCK.lock().unwrap();
        reset();
        let a = create("a", "/ld/a", "/def/a:/def/a2", 1, "/iso", std::ptr::null_mut());
        assert!(!a.is_null());
        assert!(is_valid(a));
        // Duplicate name returns same pointer.
        let a2 = create("a", "/other", "", 0, "", std::ptr::null_mut());
        assert_eq!(a, a2);
        assert_eq!(search_paths(a), vec!["/ld/a", "/def/a", "/def/a2"]);

        let b = create("b", "", "/def/b", 2, "", a);
        assert_ne!(a, b);
        assert!(link(a, b, ""));
        assert!(link(a, b, "libfoo.so:libbar.so"));
        assert_eq!(linked_search_paths(a, "libfoo.so"), vec!["/def/b"]);
        assert_eq!(linked_search_paths(a, "libbaz.so"), vec!["/def/b"]);
        assert_eq!(linked_search_paths(b, "libfoo.so"), Vec::<String>::new());
        assert!(!link(a, std::ptr::null_mut(), "libfoo.so"));
        assert!(!link(std::ptr::null_mut(), b, "libfoo.so"));
        reset();
        assert!(!is_valid(a));
    }

    #[test]
    fn exported_namespaces() {
        let _g = LOCK.lock().unwrap();
        reset();
        let sys = get_exported("system").unwrap();
        assert!(!sys.is_null());
        assert!(is_valid(sys));
        assert_eq!(get_exported("system").unwrap(), sys);
        let sphal = get_vendor();
        assert!(!sphal.is_null());
        assert_eq!(get_exported("sphal").unwrap(), sphal);
        assert_ne!(sys, sphal);
        assert!(get_exported("nope").is_none());
        reset();
    }
}
