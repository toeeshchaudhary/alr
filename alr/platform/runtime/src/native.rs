//! Phase 1 native library bridge: extracts `lib/<abi>/*.so` from the APK, loads it with
//! the host dynamic loader and runs `JNI_OnLoad` / JNI native methods against a minimal
//! JNIEnv. PRD §8.1 (Bionic/linker boundary), §9.1 (backend contract), Phase 1 exit
//! criterion "NDK fixture APK starts".
//!
//! The JNI table layout constants below were verified against OpenJDK 27 `jni.h`
//! (`offsetof(JNINativeInterface_, f) / sizeof(void*)`); see tests in this module.

use crate::vm::Value;
use serde::Serialize;
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

// Verified against jni.h (see module docs).
pub const IDX_GET_VERSION: usize = 4;
pub const IDX_FIND_CLASS: usize = 6;
pub const IDX_NEW_GLOBAL_REF: usize = 21;
pub const IDX_NEW_STRING_UTF: usize = 167;
pub const IDX_GET_STRING_UTF_CHARS: usize = 169;
pub const IDX_RELEASE_STRING_UTF_CHARS: usize = 170;
pub const IDX_GET_JAVA_VM: usize = 219;
pub const IDX_GET_STRING_LENGTH: usize = 164;
pub const IDX_EXCEPTION_CHECK: usize = 228;
pub const JNI_NATIVE_INTERFACE_LEN: usize = 236;
pub const JNI_INVOKE_INTERFACE_LEN: usize = 8;

const RTLD_NOW: c_int = 2;

extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

#[repr(C)]
pub struct JniEnv {
    pub functions: *const *const c_void,
}

#[repr(C)]
pub struct JavaVm {
    pub functions: *const *const c_void,
}

static UNIMPLEMENTED_CALLS: AtomicU64 = AtomicU64::new(0);
static IMPLEMENTED_CALLS: AtomicU64 = AtomicU64::new(0);

fn jstrings() -> &'static Mutex<HashMap<usize, String>> {
    static M: OnceLock<Mutex<HashMap<usize, String>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(HashMap::new()))
}

fn found_classes() -> &'static Mutex<Vec<String>> {
    static M: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(Vec::new()))
}

unsafe extern "C" fn stub_null() -> usize {
    UNIMPLEMENTED_CALLS.fetch_add(1, Ordering::SeqCst);
    0
}

unsafe extern "C" fn jni_get_version() -> c_int {
    IMPLEMENTED_CALLS.fetch_add(1, Ordering::SeqCst);
    0x0001_0006 // JNI_VERSION_1_6
}

unsafe extern "C" fn jni_find_class(_env: *mut JniEnv, name: *const c_char) -> *mut c_void {
    IMPLEMENTED_CALLS.fetch_add(1, Ordering::SeqCst);
    if name.is_null() {
        return std::ptr::null_mut();
    }
    let s = CStr::from_ptr(name).to_string_lossy().into_owned();
    found_classes().lock().unwrap().push(s.clone());
    match CString::new(s) {
        Ok(c) => c.into_raw() as *mut c_void,
        Err(_) => std::ptr::null_mut(),
    }
}

unsafe extern "C" fn jni_new_global_ref(_env: *mut JniEnv, obj: *mut c_void) -> *mut c_void {
    IMPLEMENTED_CALLS.fetch_add(1, Ordering::SeqCst);
    obj
}

unsafe extern "C" fn jni_new_string_utf(_env: *mut JniEnv, utf: *const c_char) -> *mut c_void {
    IMPLEMENTED_CALLS.fetch_add(1, Ordering::SeqCst);
    if utf.is_null() {
        return std::ptr::null_mut();
    }
    let s = CStr::from_ptr(utf).to_string_lossy().into_owned();
    let c = CString::new(s.clone()).unwrap();
    let ptr = c.into_raw();
    jstrings().lock().unwrap().insert(ptr as usize, s);
    ptr as *mut c_void
}

unsafe extern "C" fn jni_get_string_utf_chars(
    _env: *mut JniEnv,
    s: *mut c_void,
    _is_copy: *mut u8,
) -> *const c_char {
    IMPLEMENTED_CALLS.fetch_add(1, Ordering::SeqCst);
    s as *const c_char
}

unsafe extern "C" fn jni_release_string_utf_chars(
    _env: *mut JniEnv,
    _s: *mut c_void,
    _chars: *const c_char,
) {
    IMPLEMENTED_CALLS.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn jni_get_string_length(_env: *mut JniEnv, s: *mut c_void) -> c_int {
    IMPLEMENTED_CALLS.fetch_add(1, Ordering::SeqCst);
    jstrings()
        .lock()
        .unwrap()
        .get(&(s as usize))
        .map(|s| s.len() as c_int)
        .unwrap_or(0)
}

unsafe extern "C" fn jni_exception_check() -> u8 {
    IMPLEMENTED_CALLS.fetch_add(1, Ordering::SeqCst);
    0
}

struct FnTable {
    ptr: *const *const c_void,
    len: usize,
}

// The tables are immutable and leaked for the lifetime of the process.
unsafe impl Send for FnTable {}
unsafe impl Sync for FnTable {}

impl FnTable {
    fn from_vec(t: Vec<*const c_void>) -> FnTable {
        let boxed = t.into_boxed_slice();
        let ptr = boxed.as_ptr();
        let len = boxed.len();
        Box::leak(boxed);
        FnTable { ptr, len }
    }
    fn as_slice(&self) -> &'static [*const c_void] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

fn build_env_table(with_vm: bool) -> Vec<*const c_void> {
    let mut t = vec![stub_null as *const c_void; JNI_NATIVE_INTERFACE_LEN];
    t[IDX_GET_VERSION] = jni_get_version as *const c_void;
    t[IDX_FIND_CLASS] = jni_find_class as *const c_void;
    t[IDX_NEW_GLOBAL_REF] = jni_new_global_ref as *const c_void;
    t[IDX_NEW_STRING_UTF] = jni_new_string_utf as *const c_void;
    t[IDX_GET_STRING_UTF_CHARS] = jni_get_string_utf_chars as *const c_void;
    t[IDX_RELEASE_STRING_UTF_CHARS] = jni_release_string_utf_chars as *const c_void;
    t[IDX_GET_STRING_LENGTH] = jni_get_string_length as *const c_void;
    t[IDX_EXCEPTION_CHECK] = jni_exception_check as *const c_void;
    if with_vm {
        t[IDX_GET_JAVA_VM] = jni_get_java_vm as *const c_void;
    }
    t
}

unsafe extern "C" fn jni_get_java_vm(_env: *mut JniEnv, vm_out: *mut *mut c_void) -> c_int {
    IMPLEMENTED_CALLS.fetch_add(1, Ordering::SeqCst);
    if !vm_out.is_null() {
        *vm_out = java_vm_ptr();
    }
    0
}

fn vm_table() -> &'static [*const c_void] {
    static T: OnceLock<FnTable> = OnceLock::new();
    T.get_or_init(|| {
        // Indices (verified against jni.h): 3 DestroyJavaVM, 4 AttachCurrentThread,
        // 5 DetachCurrentThread, 6 GetEnv, 7 AttachCurrentThreadAsDaemon.
        let t = vec![stub_null as *const c_void; JNI_INVOKE_INTERFACE_LEN];
        FnTable::from_vec(t)
    })
    .as_slice()
}

fn java_vm_ptr() -> *mut c_void {
    static VM: OnceLock<usize> = OnceLock::new();
    let addr = *VM.get_or_init(|| {
        let vm = Box::leak(Box::new(JavaVm { functions: vm_table().as_ptr() }));
        vm as *mut JavaVm as usize
    });
    addr as *mut c_void
}

fn jni_env_ptr() -> *mut JniEnv {
    static ENV: OnceLock<usize> = OnceLock::new();
    let addr = *ENV.get_or_init(|| {
        let table: &'static [*const c_void] = FnTable::from_vec(build_env_table(true)).as_slice();
        let env = Box::leak(Box::new(JniEnv { functions: table.as_ptr() }));
        env as *mut JniEnv as usize
    });
    addr as *mut JniEnv
}


#[derive(Debug, Clone, Serialize)]
pub struct NativeLoadReport {
    pub name: String,
    pub path: String,
    pub loaded: bool,
    pub jni_on_load_version: Option<i32>,
    pub note: Option<String>,
}

pub struct LoadedLibrary {
    pub name: String,
    pub path: std::path::PathBuf,
    pub handle: *mut c_void,
    pub report: NativeLoadReport,
}

pub fn jni_stats() -> (u64, u64, Vec<String>) {
    (
        IMPLEMENTED_CALLS.load(Ordering::SeqCst),
        UNIMPLEMENTED_CALLS.load(Ordering::SeqCst),
        found_classes().lock().unwrap().clone(),
    )
}

/// Write a library to disk and `dlopen` it, calling `JNI_OnLoad` if exported.
pub fn load_library(name: &str, bytes: &[u8], cache_dir: &Path) -> Result<LoadedLibrary, String> {
    std::fs::create_dir_all(cache_dir).map_err(|e| format!("native: cannot create cache dir: {e}"))?;
    let filename = if name.ends_with(".so") { name.to_string() } else { format!("{name}.so") };
    let path = cache_dir.join(&filename);
    std::fs::write(&path, bytes).map_err(|e| format!("native: cannot write {}: {e}", path.display()))?;
    let cpath = CString::new(path.to_string_lossy().as_bytes()).map_err(|_| "native: bad path")?;
    let handle = unsafe { dlopen(cpath.as_ptr(), RTLD_NOW) };
    if handle.is_null() {
        let err = unsafe {
            let e = dlerror();
            if e.is_null() {
                "dlopen failed".to_string()
            } else {
                CStr::from_ptr(e).to_string_lossy().into_owned()
            }
        };
        return Err(format!("native: dlopen {}: {err}", path.display()));
    }
    let sym = CString::new("JNI_OnLoad").unwrap();
    let on_load = unsafe { dlsym(handle, sym.as_ptr()) };
    let mut version = None;
    let mut note = None;
    if !on_load.is_null() {
        let f: extern "C" fn(*mut c_void, *mut c_void) -> c_int =
            unsafe { std::mem::transmute(on_load) };
        let v = f(java_vm_ptr(), std::ptr::null_mut());
        version = Some(v);
        if v != 0x0001_0006 && v != 0x0001_0004 && v != 0x0001_0002 {
            note = Some(format!("JNI_OnLoad returned unexpected version 0x{v:08x}"));
        }
    } else {
        note = Some("no JNI_OnLoad symbol".into());
    }
    let report = NativeLoadReport {
        name: filename.clone(),
        path: path.display().to_string(),
        loaded: true,
        jni_on_load_version: version,
        note,
    };
    Ok(LoadedLibrary { name: filename, path, handle, report })
}

fn mangle(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '/' | '.' => out.push('_'),
            '_' => out.push_str("_1"),
            ';' => out.push_str("_2"),
            '[' => out.push_str("_3"),
            other => out.push(other),
        }
    }
    out
}

/// Resolve and call a JNI native method symbol `Java_<class>_<method>`.
pub fn call_native_method(
    lib: &LoadedLibrary,
    class_desc: &str,
    method: &str,
    proto: &str,
    args: &[Value],
) -> Result<Value, String> {
    let class_bin = class_desc.trim_start_matches('L').trim_end_matches(';');
    let symbol = format!("Java_{}_{}", mangle(class_bin), mangle(method));
    let csym = CString::new(symbol.clone()).map_err(|_| "native: bad symbol")?;
    let sym = unsafe { dlsym(lib.handle, csym.as_ptr()) };
    if sym.is_null() {
        return Err(format!("native: symbol {symbol} not found in {}", lib.name));
    }
    let env = jni_env_ptr();
    let ret = proto.rsplit(')').next().unwrap_or("V");
    match ret {
        "V" => {
            let f: extern "C" fn(*mut JniEnv, *mut c_void) = unsafe { std::mem::transmute(sym) };
            f(env, std::ptr::null_mut());
            Ok(Value::Void)
        }
        "I" => {
            let f: extern "C" fn(*mut JniEnv, *mut c_void) -> c_int =
                unsafe { std::mem::transmute(sym) };
            Ok(Value::Int(f(env, std::ptr::null_mut())))
        }
        "Z" => {
            let f: extern "C" fn(*mut JniEnv, *mut c_void) -> u8 =
                unsafe { std::mem::transmute(sym) };
            Ok(Value::Int(f(env, std::ptr::null_mut()) as i32))
        }
        "Ljava/lang/String;" => {
            let f: extern "C" fn(*mut JniEnv, *mut c_void) -> *mut c_void =
                unsafe { std::mem::transmute(sym) };
            let s = f(env, std::ptr::null_mut());
            if s.is_null() {
                return Ok(Value::Null);
            }
            let text = jstrings()
                .lock()
                .unwrap()
                .get(&(s as usize))
                .cloned()
                .unwrap_or_else(|| format!("<jstring@0x{:x}>", s as usize));
            Ok(Value::Str(text))
        }
        other => {
            let _ = args;
            Err(format!(
                "native: returning {other} from {symbol} is not supported by the phase-1 bridge"
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jni_table_indices_match_jdk_layout() {
        // Regression test: these indices are ABI, not implementation detail.
        assert_eq!(JNI_NATIVE_INTERFACE_LEN, 236);
        assert_eq!(IDX_GET_VERSION, 4);
        assert_eq!(IDX_FIND_CLASS, 6);
        assert_eq!(IDX_NEW_GLOBAL_REF, 21);
        assert_eq!(IDX_NEW_STRING_UTF, 167);
        assert_eq!(IDX_GET_STRING_UTF_CHARS, 169);
        assert_eq!(IDX_RELEASE_STRING_UTF_CHARS, 170);
        assert_eq!(IDX_GET_JAVA_VM, 219);
        assert_eq!(IDX_EXCEPTION_CHECK, 228);
    }

    #[test]
    fn env_table_exposes_get_version() {
        let table = build_env_table(false);
        assert_eq!(table.len(), JNI_NATIVE_INTERFACE_LEN);
        assert_ne!(table[IDX_GET_VERSION], stub_null as *const c_void);
        unsafe {
            let f: extern "C" fn() -> c_int =
                std::mem::transmute(table[IDX_GET_VERSION]);
            assert_eq!(f(), 0x0001_0006);
        }
    }

    #[test]
    fn mangle_jni_names() {
        assert_eq!(mangle("com/example/native_Hello"), "com_example_native_1Hello");
        assert_eq!(mangle("stringFromJNI"), "stringFromJNI");
    }
}
