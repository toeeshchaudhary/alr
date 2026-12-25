//! tachyon-bridge: Android NativeBridge shim for TACHYON (AArch64 -> x86-64).
//!
//! Export surface: the `NativeBridgeItf` static (`NativeBridgeCallbacks`, v8),
//! loaded by ART's `libnativebridge.so` via `dlsym`.
//!
//! The translator plugs into this crate through:
//! * [`loader::Loader`] — library loading / symbol resolution (default: the
//!   from-scratch ELF64 AArch64 loader in [`elf`]).
//! * [`executor::Executor`] — receives host-callable trampoline invocations
//!   and init-array calls.

#![allow(clippy::missing_safety_doc)]

pub mod abi;
pub mod elf;
pub mod executor;
pub mod loader;
pub mod mock;
pub mod namespace;
pub mod sys;
pub mod testelf;
pub mod thunk;

use crate::abi::{
    JNICallType, NativeBridgeCallbacks, NativeBridgeNamespace, NativeBridgeRuntimeCallbacks,
    NativeBridgeRuntimeValues, JNI_CALL_TYPE_REGULAR, MAX_COMPATIBLE_VERSION,
    TACHYON_BRIDGE_VERSION,
};
use crate::elf::ElfLoader;
use crate::executor::{CallKind, Executor, NoopExecutor};
use crate::loader::Loader;
use crate::namespace::Namespace;
use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::{Arc, Mutex, RwLock};

// ---------------------------------------------------------------------------
// Global state
// ---------------------------------------------------------------------------

#[derive(Default)]
struct BridgeState {
    initialized: bool,
    runtime_cbs: Option<NativeBridgeRuntimeCallbacks>,
    private_dir: Option<String>,
    instruction_set: Option<String>,
}

static STATE: Mutex<BridgeState> = Mutex::new(BridgeState {
    initialized: false,
    runtime_cbs: None,
    private_dir: None,
    instruction_set: None,
});

static LOADER: RwLock<Option<Arc<dyn Loader>>> = RwLock::new(None);
/// The loader in `LOADER`, for readers that cannot afford its lock and reference count: every
/// thread asks "is this guest code?" on each return to the dispatcher, and shared writes there
/// make them wait for each other. Each installed loader's box is leaked, so it stays readable.
static LOADER_FAST: std::sync::atomic::AtomicPtr<Arc<dyn Loader>> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

/// Call with `LOADER` write-locked.
fn publish_loader(l: Option<&Arc<dyn Loader>>) {
    let p = l.map_or(std::ptr::null_mut(), |l| Box::into_raw(Box::new(l.clone())));
    LOADER_FAST.store(p, std::sync::atomic::Ordering::Release);
}
static EXECUTOR: RwLock<Option<Arc<dyn Executor>>> = RwLock::new(None);

fn lock_state() -> std::sync::MutexGuard<'static, BridgeState> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn current_loader() -> Arc<dyn Loader> {
    {
        let g = LOADER.read().unwrap_or_else(|e| e.into_inner());
        if let Some(l) = g.as_ref() {
            return l.clone();
        }
    }
    let mut g = LOADER.write().unwrap_or_else(|e| e.into_inner());
    if let Some(l) = g.as_ref() {
        return l.clone();
    }
    let l: Arc<dyn Loader> = Arc::new(ElfLoader::new());
    publish_loader(Some(&l));
    *g = Some(l.clone());
    l
}

fn current_executor() -> Arc<dyn Executor> {
    {
        let g = EXECUTOR.read().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = g.as_ref() {
            return e.clone();
        }
    }
    let mut g = EXECUTOR.write().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = g.as_ref() {
        return e.clone();
    }
    let e: Arc<dyn Executor> = Arc::new(NoopExecutor);
    *g = Some(e.clone());
    e
}

static SYMBOL_OVERRIDE: std::sync::RwLock<Option<fn(&str) -> Option<u64>>> = std::sync::RwLock::new(None);

/// Install a resolver consulted for imports a guest library could not satisfy from other guest
/// libraries, BEFORE the host `dlsym` fallback. Return the host address of a replacement
/// (an `extern "C"` function using the SysV ABI) or None to fall through to the host symbol.
pub fn set_symbol_override(f: fn(&str) -> Option<u64>) {
    *SYMBOL_OVERRIDE.write().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

pub(crate) fn symbol_override(name: &str) -> Option<u64> {
    let f = (*SYMBOL_OVERRIDE.read().unwrap_or_else(|e| e.into_inner()))?;
    f(name)
}

/// Install a custom loader. Existing loaded libraries are untouched.
pub fn set_loader<L: Loader + 'static>(loader: L) {
    set_loader_arc(Arc::new(loader));
}

pub fn set_loader_arc(loader: Arc<dyn Loader>) {
    let mut g = LOADER.write().unwrap_or_else(|e| e.into_inner());
    publish_loader(Some(&loader));
    *g = Some(loader);
}

/// Reset the loader to the built-in ELF loader.
pub fn clear_loader() {
    let mut g = LOADER.write().unwrap_or_else(|e| e.into_inner());
    publish_loader(None);
    *g = None;
}

static ON_CODE_MAPPED: std::sync::OnceLock<fn(u64, u64)> = std::sync::OnceLock::new();

/// Have `f(start, end)` called for every guest segment, once addresses in it count as guest code.
pub fn on_code_mapped(f: fn(u64, u64)) {
    let _ = ON_CODE_MAPPED.set(f);
}

pub(crate) fn code_mapped(start: u64, end: u64) {
    if let Some(f) = ON_CODE_MAPPED.get() {
        f(start, end);
    }
}

/// Install the translator executor used by subsequently created trampolines.
pub fn set_executor<E: Executor + 'static>(executor: E) {
    set_executor_arc(Arc::new(executor));
}

pub fn set_executor_arc(executor: Arc<dyn Executor>) {
    let mut g = EXECUTOR.write().unwrap_or_else(|e| e.into_inner());
    *g = Some(executor);
}

/// Reset the executor to the no-op default.
pub fn clear_executor() {
    let mut g = EXECUTOR.write().unwrap_or_else(|e| e.into_inner());
    *g = None;
}

/// Test helper: reset initialization state, loader, executor, namespaces and
/// the last error.
pub fn reset_bridge() {
    {
        let mut st = lock_state();
        *st = BridgeState::default();
    }
    clear_loader();
    clear_executor();
    namespace::reset();
    set_error("");
}

// ---------------------------------------------------------------------------
// Error string (thread-local, dlerror-like)
// ---------------------------------------------------------------------------

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::new("").unwrap());
}

pub fn set_error(msg: impl AsRef<str>) {
    let clean: String = msg.as_ref().chars().map(|c| if c == '\0' { ' ' } else { c }).collect();
    let c = CString::new(clean).unwrap_or_else(|_| CString::new("").unwrap());
    LAST_ERROR.with(|cell| {
        *cell.borrow_mut() = c;
    });
}

pub fn get_error_ptr() -> *const c_char {
    LAST_ERROR.with(|cell| cell.borrow().as_ptr())
}

pub fn last_error_string() -> String {
    LAST_ERROR.with(|cell| cell.borrow().to_string_lossy().into_owned())
}

// ---------------------------------------------------------------------------
// App environment values (getAppEnv)
// ---------------------------------------------------------------------------

struct SyncAbiList([*const c_char; 3]);
unsafe impl Sync for SyncAbiList {}

const ABI0: &[u8] = b"arm64-v8a\0";
const ABI1: &[u8] = b"armeabi-v7a\0";
const ABI2: &[u8] = b"armeabi\0";

static SUPPORTED_ABIS: SyncAbiList = SyncAbiList([
    ABI0.as_ptr() as *const c_char,
    ABI1.as_ptr() as *const c_char,
    ABI2.as_ptr() as *const c_char,
]);

struct SyncRuntimeValues(NativeBridgeRuntimeValues);
unsafe impl Sync for SyncRuntimeValues {}

static APP_ENV: SyncRuntimeValues = SyncRuntimeValues(NativeBridgeRuntimeValues {
    os_arch: b"arm64\0".as_ptr() as *const c_char,
    cpu_abi: b"arm64-v8a\0".as_ptr() as *const c_char,
    cpu_abi2: std::ptr::null(),
    supported_abis: SUPPORTED_ABIS.0.as_ptr() as *const *const c_char,
    abi_count: 3,
});

/// Values returned by `getAppEnv`.
pub fn app_env(isa: &str) -> Option<&'static NativeBridgeRuntimeValues> {
    match isa {
        "arm64" | "arm64-v8a" => Some(&APP_ENV.0),
        _ => None,
    }
}

/// Runtime callbacks captured by `initialize`.
pub fn runtime_callbacks() -> Option<NativeBridgeRuntimeCallbacks> {
    lock_state().runtime_cbs
}

/// Application code-cache / data directory passed to `initialize`.
pub fn app_data_dir() -> Option<String> {
    lock_state().private_dir.clone()
}

/// Instruction set passed to `initialize`.
pub fn instruction_set() -> Option<String> {
    lock_state().instruction_set.clone()
}

pub fn is_initialized() -> bool {
    lock_state().initialized
}

/// True if the given libnativebridge interface version is supported.
pub fn is_compatible_with(version: u32) -> bool {
    version >= 1 && version <= MAX_COMPATIBLE_VERSION
}

// ---------------------------------------------------------------------------
// Path checks
// ---------------------------------------------------------------------------

fn has_arm64_component(path: &str) -> bool {
    path.split('/').any(|c| c == "arm64" || c == "arm64-v8a")
}

fn elf_file_is_arm64(path: &str) -> bool {
    let Ok(data) = std::fs::read(path) else {
        return false;
    };
    data.len() >= 20
        && &data[0..4] == b"\x7fELF"
        && data[4] == 2
        && data[5] == 1
        && data[18] == 0xB7
        && data[19] == 0x00
}

/// A directory counts as ARM64 if its path says so or it holds at least one AArch64 ELF `.so`.
fn dir_has_arm64_libs(path: &str) -> bool {
    let Ok(rd) = std::fs::read_dir(path) else { return false };
    rd.flatten()
        .take(64)
        .any(|e| e.path().to_str().map_or(false, |p| p.ends_with(".so") && elf_file_is_arm64(p)))
}

/// `isSupported(libpath)`: true if the path targets arm64-v8a (directory
/// component `arm64` / `arm64-v8a`), points at an AArch64 ELF file, or is a
/// directory containing AArch64 libraries.
pub fn is_supported_path(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    has_arm64_component(path) || elf_file_is_arm64(path) || dir_has_arm64_libs(path)
}

/// `isPathSupported(library_path)`: true if any colon-separated directory in the
/// path is arm64-supported.
pub fn is_path_supported(library_path: &str) -> bool {
    if library_path.is_empty() {
        return false;
    }
    let parts: Vec<&str> = library_path
        .split(':')
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return false;
    }
    // libnativeloader hands over the app namespace's whole search path (app lib dir plus system
    // dirs). The bridge is needed if ANY entry holds ARM64 libraries, not only if all do.
    parts.iter().any(|p| is_supported_path(p))
}

// ---------------------------------------------------------------------------
// Load / unload / trampoline logic
// ---------------------------------------------------------------------------

pub fn load_library_str(
    path: &str,
    flag: c_int,
    ns: *mut Namespace,
) -> Result<*mut c_void, String> {
    if path.is_empty() {
        return Err("empty library path".to_string());
    }
    // ART sends every library of a class loader here once its parent is a translated app's, also those of
    // other packages, which can be the PC's own (Google services' TLS library). Nothing to translate there.
    if sys::elf_machine(path) == Some(62) {
        return sys::open_native(path).map_err(|e| format!("loadLibrary({path}): {e}"));
    }
    let loader = current_loader();
    let handle = loader
        .load(path, flag, ns)
        .map_err(|e| format!("loadLibrary({}): {}", path, e))?;
    if handle.is_null() {
        return Err(format!("loadLibrary({}): loader returned null handle", path));
    }
    note_guest_lib_dir(path);
    let init_funcs = loader.init_functions(handle);
    if !init_funcs.is_empty() {
        let exec = current_executor();
        for f in init_funcs {
            if let Err(e) = exec.run_init(handle, f) {
                let _ = loader.unload(handle);
                return Err(format!("init function {:#x} failed: {}", f, e));
            }
        }
    }
    Ok(handle)
}

// ---------------------------------------------------------------------------
// Guest-side dlopen / dlsym (an ARM64 library opening another ARM64 library at runtime)
// ---------------------------------------------------------------------------

static GUEST_LIB_DIRS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn note_guest_lib_dir(path: &str) {
    if let Some(dir) = std::path::Path::new(path).parent().and_then(|d| d.to_str()) {
        if !dir.is_empty() {
            let mut g = GUEST_LIB_DIRS.lock().unwrap_or_else(|e| e.into_inner());
            if !g.iter().any(|d| d == dir) {
                g.push(dir.to_string());
            }
        }
    }
}

/// Header-only check (a guest library can be 100 MB): ELF magic and e_machine == EM_AARCH64.
fn file_is_arm64_elf(path: &str) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let mut h = [0u8; 20];
    f.read_exact(&mut h).is_ok() && &h[..4] == b"\x7fELF" && u16::from_le_bytes([h[18], h[19]]) == 183
}

/// Guest `dlopen(name)`: if `name` (absolute, or a bare name found in the directory of an
/// already-loaded guest library) is an ARM64 ELF, load it through the Tachyon loader and return
/// its handle. `None` means "not a guest library": let the host linker handle it.
pub fn guest_dlopen(name: &str, flags: c_int) -> Option<Result<*mut c_void, String>> {
    if name.is_empty() {
        return None;
    }
    let candidates: Vec<String> = if name.contains('/') {
        vec![name.to_string()]
    } else {
        GUEST_LIB_DIRS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|d| format!("{d}/{name}"))
            .collect()
    };
    let path = candidates.into_iter().find(|c| file_is_arm64_elf(c))?;
    Some(load_library_str(&path, flags, std::ptr::null_mut()))
}

/// True if `handle` was returned by the guest loader.
pub fn is_guest_handle(handle: *mut c_void) -> bool {
    !handle.is_null() && current_loader().path(handle).is_some()
}

/// Guest `dlsym` on a guest handle: the symbol's *guest* address.
pub fn guest_dlsym(handle: *mut c_void, name: &str) -> Option<u64> {
    current_loader().resolve(handle, name)
}

pub fn unload_library(handle: *mut c_void) -> Result<(), String> {
    if handle.is_null() {
        return Err("null library handle".to_string());
    }
    if sys::is_native(handle) {
        return Ok(());
    }
    let loader = current_loader();
    loader
        .unload(handle)
        .map_err(|e| format!("unloadLibrary({:p}): {}", handle, e))
}

fn build_trampoline(
    handle: *mut c_void,
    entry: u64,
    name: &str,
    shorty: &str,
    len: u32,
    jni_call_type: JNICallType,
    kind: CallKind,
) -> Result<*mut c_void, String> {
    let ctx = thunk::TrampolineCtx {
        executor: current_executor(),
        handle,
        entry,
        name: name.to_string(),
        shorty: shorty.to_string(),
        len,
        jni_call_type,
        kind,
    };
    thunk::make_trampoline(ctx).map_err(|e| format!("trampoline allocation failed: {}", e))
}

/// Resolve `name` in `handle` and return a host-callable thunk for it.
pub fn get_trampoline_for_symbol(
    handle: *mut c_void,
    name: &str,
    shorty: &str,
    len: u32,
    jni_call_type: JNICallType,
) -> Result<*mut c_void, String> {
    if handle.is_null() {
        return Err("getTrampoline: null library handle".to_string());
    }
    if name.is_empty() {
        return Err("getTrampoline: empty symbol name".to_string());
    }
    if sys::is_native(handle) {
        let f = sys::native_symbol(handle, name);
        return if f.is_null() { Err(format!("getTrampoline: symbol '{name}' not found")) } else { Ok(f) };
    }
    let loader = current_loader();
    let entry = loader
        .resolve(handle, name)
        .ok_or_else(|| format!("getTrampoline: symbol '{}' not found", name))?;
    let kind = if name == "JNI_OnLoad" {
        CallKind::JniOnLoad
    } else {
        CallKind::NativeMethod
    };
    build_trampoline(handle, entry, name, shorty, len, jni_call_type, kind)
}

/// Thunk for a raw guest function pointer (e.g. registered via RegisterNatives).
pub fn get_trampoline_for_ptr(
    method: *const c_void,
    shorty: &str,
    len: u32,
    jni_call_type: JNICallType,
) -> Result<*mut c_void, String> {
    if method.is_null() {
        return Err("getTrampolineForFunctionPointer: null method pointer".to_string());
    }
    build_trampoline(
        std::ptr::null_mut(),
        method as usize as u64,
        "",
        shorty,
        len,
        jni_call_type,
        CallKind::NativeMethod,
    )
}

/// `isNativeBridgeFunctionPointer`: true if the pointer lies in guest code or
/// data mapped by the active loader.
pub fn is_bridge_function_pointer(addr: u64) -> bool {
    if addr == 0 {
        return false;
    }
    let p = LOADER_FAST.load(std::sync::atomic::Ordering::Acquire);
    if p.is_null() {
        return current_loader().contains_address(addr);
    }
    // SAFETY: published from Box::into_raw and never freed.
    unsafe { &*p }.contains_address(addr)
}

// ---------------------------------------------------------------------------
// FFI string helpers
// ---------------------------------------------------------------------------

unsafe fn cstr_to_string(p: *const c_char, what: &str) -> Result<String, String> {
    if p.is_null() {
        return Err(format!("null {}", what));
    }
    Ok(CStr::from_ptr(p).to_string_lossy().into_owned())
}

unsafe fn cstr_optional(p: *const c_char) -> Option<String> {
    if p.is_null() {
        None
    } else {
        Some(CStr::from_ptr(p).to_string_lossy().into_owned())
    }
}

unsafe fn shorty_to_string(shorty: *const c_char, len: u32) -> String {
    if shorty.is_null() {
        return String::new();
    }
    if len > 0 {
        let n = (len as usize).min(4096);
        let bytes = std::slice::from_raw_parts(shorty as *const u8, n);
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).into_owned()
    } else {
        CStr::from_ptr(shorty).to_string_lossy().into_owned()
    }
}

fn ffi_guard<T>(default: T, f: impl FnOnce() -> T) -> T {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(v) => v,
        Err(_) => {
            set_error("panic inside native bridge callback");
            default
        }
    }
}

// ---------------------------------------------------------------------------
// FFI callbacks
// ---------------------------------------------------------------------------


/// Opt-in debug trace: only writes if /data/tachyon-bridge.log already exists (create it to enable).
pub(crate) fn dbg_log(msg: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open("/data/tachyon-bridge.log") {
        let _ = writeln!(f, "[tachyon-bridge] {msg}");
    }
}

unsafe extern "C" fn cb_initialize(
    runtime_cbs: *const NativeBridgeRuntimeCallbacks,
    private_dir: *const c_char,
    instruction_set: *const c_char,
) -> bool {
    dbg_log("cb_initialize");
    ffi_guard(false, || {
        let mut st = lock_state();
        if st.initialized {
            return true;
        }
        let isa = match cstr_to_string(instruction_set, "instruction_set") {
            Ok(s) => s,
            Err(e) => {
                drop(st);
                set_error(e);
                return false;
            }
        };
        // `instruction_set` is the ISA of the RUNTIME process (x86_64 here), not the guest ISA the
        // bridge emulates (always arm64). Record it; never reject on it.
        st.runtime_cbs = if runtime_cbs.is_null() {
            None
        } else {
            Some(unsafe { *runtime_cbs })
        };
        st.private_dir = cstr_optional(private_dir);
        st.instruction_set = Some(isa);
        st.initialized = true;
        true
    })
}

unsafe extern "C" fn cb_load_library(libpath: *const c_char, flag: c_int) -> *mut c_void {
    dbg_log("cb_load_library");
    ffi_guard(std::ptr::null_mut(), || {
        let path = match cstr_to_string(libpath, "libpath") {
            Ok(p) => p,
            Err(e) => {
                set_error(e);
                return std::ptr::null_mut();
            }
        };
        match load_library_str(&path, flag, std::ptr::null_mut()) {
            Ok(h) => h,
            Err(e) => {
                set_error(e);
                std::ptr::null_mut()
            }
        }
    })
}

unsafe extern "C" fn cb_load_library_ext(
    libpath: *const c_char,
    flag: c_int,
    ns: *mut NativeBridgeNamespace,
) -> *mut c_void {
    dbg_log("cb_load_library_ext");
    ffi_guard(std::ptr::null_mut(), || {
        let path = match cstr_to_string(libpath, "libpath") {
            Ok(p) => p,
            Err(e) => {
                set_error(e);
                return std::ptr::null_mut();
            }
        };
        match load_library_str(&path, flag, ns as *mut Namespace) {
            Ok(h) => h,
            Err(e) => {
                set_error(e);
                std::ptr::null_mut()
            }
        }
    })
}

unsafe extern "C" fn cb_get_trampoline(
    handle: *mut c_void,
    name: *const c_char,
    shorty: *const c_char,
    len: u32,
) -> *mut c_void {
    dbg_log("cb_get_trampoline");
    cb_get_trampoline_with_jni_call_type(handle, name, shorty, len, JNI_CALL_TYPE_REGULAR)
}

unsafe extern "C" fn cb_get_trampoline_with_jni_call_type(
    handle: *mut c_void,
    name: *const c_char,
    shorty: *const c_char,
    len: u32,
    jni_call_type: c_int,
) -> *mut c_void {
    ffi_guard(std::ptr::null_mut(), || {
        let sym = match cstr_to_string(name, "name") {
            Ok(s) => s,
            Err(e) => {
                set_error(e);
                return std::ptr::null_mut();
            }
        };
        let sh = shorty_to_string(shorty, len);
        match get_trampoline_for_symbol(handle, &sym, &sh, len, jni_call_type) {
            Ok(t) => t,
            Err(e) => {
                set_error(e);
                std::ptr::null_mut()
            }
        }
    })
}

unsafe extern "C" fn cb_get_trampoline_for_function_pointer(
    method: *const c_void,
    shorty: *const c_char,
    len: u32,
    jni_call_type: c_int,
) -> *mut c_void {
    ffi_guard(std::ptr::null_mut(), || {
        let sh = shorty_to_string(shorty, len);
        match get_trampoline_for_ptr(method, &sh, len, jni_call_type) {
            Ok(t) => t,
            Err(e) => {
                set_error(e);
                std::ptr::null_mut()
            }
        }
    })
}

unsafe extern "C" fn cb_is_supported(libpath: *const c_char) -> bool {
    dbg_log("cb_is_supported");
    ffi_guard(false, || {
        let path = match cstr_to_string(libpath, "libpath") {
            Ok(p) => p,
            Err(e) => {
                set_error(e);
                return false;
            }
        };
        is_supported_path(&path)
    })
}

unsafe extern "C" fn cb_get_app_env(
    instruction_set: *const c_char,
) -> *const NativeBridgeRuntimeValues {
    dbg_log("cb_get_app_env");
    ffi_guard(std::ptr::null(), || {
        let isa = match cstr_to_string(instruction_set, "instruction_set") {
            Ok(s) => s,
            Err(e) => {
                set_error(e);
                return std::ptr::null();
            }
        };
        match app_env(&isa) {
            Some(v) => v as *const NativeBridgeRuntimeValues,
            None => std::ptr::null(),
        }
    })
}

unsafe extern "C" fn cb_is_compatible_with(bridge_version: u32) -> bool {
    dbg_log("cb_is_compatible_with");
    ffi_guard(false, || is_compatible_with(bridge_version))
}

unsafe extern "C" fn cb_get_signal_handler(signal: c_int) -> abi::NativeBridgeSignalHandlerFn {
    ffi_guard(None, || {
        let _ = signal;
        // Stub: the bridge does not install or request any signal handler yet.
        None
    })
}

unsafe extern "C" fn cb_unload_library(handle: *mut c_void) -> c_int {
    dbg_log("cb_unload_library");
    ffi_guard(-1, || match unload_library(handle) {
        Ok(()) => 0,
        Err(e) => {
            set_error(e);
            1
        }
    })
}

unsafe extern "C" fn cb_get_error() -> *const c_char {
    get_error_ptr()
}

unsafe extern "C" fn cb_is_path_supported(library_path: *const c_char) -> bool {
    dbg_log("cb_is_path_supported");
    ffi_guard(false, || {
        let path = match cstr_to_string(library_path, "library_path") {
            Ok(p) => p,
            Err(e) => {
                set_error(e);
                return false;
            }
        };
        is_path_supported(&path)
    })
}

unsafe extern "C" fn cb_init_anonymous_namespace(
    name: *const c_char,
    ld_library_path: *const c_char,
) -> bool {
    ffi_guard(false, || {
        let _ = (name, ld_library_path);
        // Stub: no longer called by libnativebridge ("unused_initAnonymousNamespace").
        true
    })
}

unsafe extern "C" fn cb_create_namespace(
    name: *const c_char,
    ld_library_path: *const c_char,
    default_library_path: *const c_char,
    ns_type: u64,
    permitted_when_isolated_path: *const c_char,
    parent_ns: *mut NativeBridgeNamespace,
) -> *mut NativeBridgeNamespace {
    dbg_log("cb_create_namespace");
    ffi_guard(std::ptr::null_mut(), || {
        let name_s = match cstr_to_string(name, "namespace name") {
            Ok(s) => s,
            Err(e) => {
                set_error(e);
                return std::ptr::null_mut();
            }
        };
        let ld = cstr_optional(ld_library_path).unwrap_or_default();
        let def = cstr_optional(default_library_path).unwrap_or_default();
        let permit = cstr_optional(permitted_when_isolated_path).unwrap_or_default();
        let p = namespace::create(
            &name_s,
            &ld,
            &def,
            ns_type,
            &permit,
            parent_ns as *mut Namespace,
        );
        p as *mut NativeBridgeNamespace
    })
}

unsafe extern "C" fn cb_link_namespaces(
    from: *mut NativeBridgeNamespace,
    to: *mut NativeBridgeNamespace,
    shared_libs_sonames: *const c_char,
) -> bool {
    dbg_log("cb_link_namespaces");
    ffi_guard(false, || {
        let sonames = match cstr_to_string(shared_libs_sonames, "shared_libs_sonames") {
            Ok(s) => s,
            Err(e) => {
                set_error(e);
                return false;
            }
        };
        if namespace::link(from as *mut Namespace, to as *mut Namespace, &sonames) {
            true
        } else {
            set_error("linkNamespaces: invalid namespace pointer");
            false
        }
    })
}

unsafe extern "C" fn cb_get_vendor_namespace() -> *mut NativeBridgeNamespace {
    ffi_guard(std::ptr::null_mut(), || {
        namespace::get_vendor() as *mut NativeBridgeNamespace
    })
}

unsafe extern "C" fn cb_get_exported_namespace(name: *const c_char) -> *mut NativeBridgeNamespace {
    ffi_guard(std::ptr::null_mut(), || {
        let n = match cstr_to_string(name, "namespace name") {
            Ok(s) => s,
            Err(e) => {
                set_error(e);
                return std::ptr::null_mut();
            }
        };
        match namespace::get_exported(&n) {
            Some(p) => p as *mut NativeBridgeNamespace,
            None => std::ptr::null_mut(),
        }
    })
}

unsafe extern "C" fn cb_pre_zygote_fork() {
    ffi_guard((), || {
        // Stub: nothing to clean up before zygote fork yet.
    })
}

unsafe extern "C" fn cb_is_native_bridge_function_pointer(method: *const c_void) -> bool {
    ffi_guard(false, || {
        if method.is_null() {
            return false;
        }
        is_bridge_function_pointer(method as usize as u64)
    })
}

// ---------------------------------------------------------------------------
// Exported NativeBridgeItf (v8)
// ---------------------------------------------------------------------------

/// The symbol ART's `libnativebridge.so` looks up with `dlsym`.
#[no_mangle]
pub static NativeBridgeItf: NativeBridgeCallbacks = NativeBridgeCallbacks {
    version: TACHYON_BRIDGE_VERSION,
    initialize: Some(cb_initialize),
    load_library: Some(cb_load_library),
    get_trampoline: Some(cb_get_trampoline),
    is_supported: Some(cb_is_supported),
    get_app_env: Some(cb_get_app_env),
    is_compatible_with: Some(cb_is_compatible_with),
    get_signal_handler: Some(cb_get_signal_handler),
    unload_library: Some(cb_unload_library),
    get_error: Some(cb_get_error),
    is_path_supported: Some(cb_is_path_supported),
    init_anonymous_namespace: Some(cb_init_anonymous_namespace),
    create_namespace: Some(cb_create_namespace),
    link_namespaces: Some(cb_link_namespaces),
    load_library_ext: Some(cb_load_library_ext),
    get_vendor_namespace: Some(cb_get_vendor_namespace),
    get_exported_namespace: Some(cb_get_exported_namespace),
    pre_zygote_fork: Some(cb_pre_zygote_fork),
    get_trampoline_with_jni_call_type: Some(cb_get_trampoline_with_jni_call_type),
    get_trampoline_for_function_pointer: Some(cb_get_trampoline_for_function_pointer),
    is_native_bridge_function_pointer: Some(cb_is_native_bridge_function_pointer),
};

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn version_and_compat() {
        let _g = TEST_LOCK.lock().unwrap();
        assert_eq!(TACHYON_BRIDGE_VERSION, 8);
        assert_eq!(NativeBridgeItf.version, 8);
        assert!(NativeBridgeItf.initialize.is_some());
        assert!(NativeBridgeItf.load_library_ext.is_some());
        assert!(NativeBridgeItf.is_native_bridge_function_pointer.is_some());
        assert!(is_compatible_with(1));
        assert!(is_compatible_with(3));
        assert!(is_compatible_with(8));
        assert!(!is_compatible_with(0));
        assert!(!is_compatible_with(9));
    }

    #[test]
    fn app_env_values() {
        let v = app_env("arm64").expect("arm64 env");
        unsafe {
            assert_eq!(CStr::from_ptr(v.os_arch).to_str().unwrap(), "arm64");
            assert_eq!(CStr::from_ptr(v.cpu_abi).to_str().unwrap(), "arm64-v8a");
            assert!(v.cpu_abi2.is_null());
            assert_eq!(v.abi_count, 3);
            let list = std::slice::from_raw_parts(v.supported_abis, 3);
            assert_eq!(CStr::from_ptr(list[0]).to_str().unwrap(), "arm64-v8a");
            assert_eq!(CStr::from_ptr(list[1]).to_str().unwrap(), "armeabi-v7a");
            assert_eq!(CStr::from_ptr(list[2]).to_str().unwrap(), "armeabi");
        }
        assert!(app_env("arm64-v8a").is_some());
        assert!(app_env("x86_64").is_none());
    }

    #[test]
    fn path_checks() {
        assert!(is_supported_path("/data/app/foo/lib/arm64/libx.so"));
        assert!(is_supported_path("/system/lib64/arm64/libx.so"));
        assert!(is_supported_path("/foo/arm64-v8a/libx.so"));
        assert!(!is_supported_path("/data/app/foo/lib/x86_64/libx.so"));
        assert!(!is_supported_path(""));
        assert!(is_path_supported("/system/lib64/arm64:/vendor/lib64/arm64"));
        assert!(is_path_supported("/system/lib64:/vendor/lib64/arm64")); // any entry with ARM64 libs is enough
        assert!(!is_path_supported("/system/lib64:/vendor/lib64"));
        assert!(!is_path_supported(""));
        assert!(!is_path_supported(":::"));
    }
}
