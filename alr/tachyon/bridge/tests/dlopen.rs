//! C-ABI test: dlopen the built cdylib (`libtachyon_bridge.so`), dlsym
//! `NativeBridgeItf`, and drive the callbacks exactly like libnativebridge.
//!
//! Requires the cdylib to have been built first (`cargo build --offline`).
//! Looks for it via `$TACHYON_BRIDGE_SO`, `$CARGO_TARGET_DIR/debug/`, or
//! `target/debug/`.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use tachyon_bridge::abi::{
    NativeBridgeCallbacks, NativeBridgeRuntimeCallbacks, NativeBridgeRuntimeValues,
};
use tachyon_bridge::testelf::{self, FixtureSpec, Symbol};

extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
    fn dlerror() -> *const c_char;
}

const RTLD_NOW: c_int = 2;

fn find_so() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("TACHYON_BRIDGE_SO") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(td) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(td).join("debug/libtachyon_bridge.so");
        if p.is_file() {
            return Some(p);
        }
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for cand in [
        manifest.join("target/debug/libtachyon_bridge.so"),
        manifest.join("target/release/libtachyon_bridge.so"),
    ] {
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

unsafe extern "C" fn rt_shorty(_e: *mut c_void, _m: *mut c_void) -> *const c_char {
    b"V\0".as_ptr() as *const c_char
}
unsafe extern "C" fn rt_count(_e: *mut c_void, _c: *mut c_void) -> u32 {
    0
}
unsafe extern "C" fn rt_methods(
    _e: *mut c_void,
    _c: *mut c_void,
    _m: *mut c_void,
    _n: u32,
) -> u32 {
    0
}

#[test]
fn dlopen_cdylib_callbacks() {
    let Some(so_path) = find_so() else {
        eprintln!("SKIP dlopen test: libtachyon_bridge.so not built yet");
        return;
    };
    let so_c = CString::new(so_path.to_str().unwrap()).unwrap();
    let handle = unsafe { dlopen(so_c.as_ptr(), RTLD_NOW) };
    assert!(!handle.is_null(), "dlopen failed: {:?}", unsafe {
        if dlerror().is_null() {
            String::new()
        } else {
            CStr::from_ptr(dlerror()).to_string_lossy().into_owned()
        }
    });

    let sym = CString::new("NativeBridgeItf").unwrap();
    let itf_ptr = unsafe { dlsym(handle, sym.as_ptr()) };
    assert!(!itf_ptr.is_null(), "NativeBridgeItf not found in cdylib");
    let itf = unsafe { &*(itf_ptr as *const NativeBridgeCallbacks) };

    // Version / layout sanity through the real dynamic lookup.
    assert_eq!(itf.version, 8);
    assert!(itf.initialize.is_some());
    assert!(itf.load_library.is_some());
    assert!(itf.get_trampoline.is_some());
    assert!(itf.is_supported.is_some());
    assert!(itf.get_app_env.is_some());
    assert!(itf.is_compatible_with.is_some());
    assert!(itf.get_signal_handler.is_some());
    assert!(itf.unload_library.is_some());
    assert!(itf.get_error.is_some());
    assert!(itf.is_path_supported.is_some());
    assert!(itf.init_anonymous_namespace.is_some());
    assert!(itf.create_namespace.is_some());
    assert!(itf.link_namespaces.is_some());
    assert!(itf.load_library_ext.is_some());
    assert!(itf.get_vendor_namespace.is_some());
    assert!(itf.get_exported_namespace.is_some());
    assert!(itf.pre_zygote_fork.is_some());
    assert!(itf.get_trampoline_with_jni_call_type.is_some());
    assert!(itf.get_trampoline_for_function_pointer.is_some());
    assert!(itf.is_native_bridge_function_pointer.is_some());

    let get_error = itf.get_error.unwrap();
    unsafe {
        let err0 = get_error();
        assert!(!err0.is_null());
        assert_eq!(CStr::from_ptr(err0).to_str().unwrap(), "");
    }
    let init = itf.initialize.unwrap();
    let cbs = NativeBridgeRuntimeCallbacks {
        get_method_shorty: Some(rt_shorty),
        get_native_method_count: Some(rt_count),
        get_native_methods: Some(rt_methods),
    };
    let dir = CString::new("/tmp/tachyon-dlopen-cache").unwrap();
    let isa = CString::new("arm64").unwrap();
    unsafe {
        assert!(!init(&cbs, dir.as_ptr(), std::ptr::null()));
        assert!(init(&cbs, dir.as_ptr(), isa.as_ptr()));
        assert!(init(&cbs, dir.as_ptr(), isa.as_ptr())); // idempotent
    }

    // isCompatibleWith
    let compat = itf.is_compatible_with.unwrap();
    unsafe {
        assert!(compat(1));
        assert!(compat(3));
        assert!(compat(8));
        assert!(!compat(0));
        assert!(!compat(9));
    }

    // getAppEnv through the cdylib's static values.
    let get_env = itf.get_app_env.unwrap();
    unsafe {
        let v = get_env(isa.as_ptr());
        assert!(!v.is_null());
        let v = &*(v as *const NativeBridgeRuntimeValues);
        assert_eq!(CStr::from_ptr(v.os_arch).to_str().unwrap(), "arm64");
        assert_eq!(CStr::from_ptr(v.cpu_abi).to_str().unwrap(), "arm64-v8a");
        assert!(v.cpu_abi2.is_null());
        assert_eq!(v.abi_count, 3);
        assert!(get_env(CString::new("x86_64").unwrap().as_ptr()).is_null());
    }

    // isSupported / isPathSupported
    let is_sup = itf.is_supported.unwrap();
    let is_path_sup = itf.is_path_supported.unwrap();
    unsafe {
        let good = CString::new("/data/app/foo/lib/arm64/libx.so").unwrap();
        let bad = CString::new("/data/app/foo/lib/x86_64/libx.so").unwrap();
        assert!(is_sup(good.as_ptr()));
        assert!(!is_sup(bad.as_ptr()));
        let pgood = CString::new("/system/lib64/arm64:/vendor/lib64/arm64").unwrap();
        let pbad = CString::new("/system/lib64:/vendor/lib64/arm64").unwrap();
        assert!(is_path_sup(pgood.as_ptr()));
        assert!(!is_path_sup(pbad.as_ptr()));

    }

    // Build a small AArch64 ELF fixture and load it through the cdylib's
    // built-in ELF loader.
    let spec = FixtureSpec {
        symbols: vec![
            Symbol::func("foo", 0),
            Symbol::func("JNI_OnLoad", 4),
            Symbol::object_data("data_sym", 0),
        ],
        ..Default::default()
    };
    let layout = testelf::build_fixture(&spec).expect("fixture build");
    let n = AtomicUsize::new(0);
    let dir_path = std::env::temp_dir().join(format!(
        "tachyon-dlopen-fixture-{}-{}",
        std::process::id(),
        n.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir_path).unwrap();
    let fixture_path = dir_path.join("dlfixture.so"); // no "arm64" path component!
    fs::write(&fixture_path, &layout.bytes).unwrap();

    let load_library = itf.load_library.unwrap();
    let load_library_ext = itf.load_library_ext.unwrap();
    let get_trampoline = itf.get_trampoline.unwrap();
    let get_trampoline_jni = itf.get_trampoline_with_jni_call_type.unwrap();
    let get_trampoline_ptr = itf.get_trampoline_for_function_pointer.unwrap();
    let unload_library = itf.unload_library.unwrap();
    let create_ns = itf.create_namespace.unwrap();
    let get_exported = itf.get_exported_namespace.unwrap();
    let get_vendor = itf.get_vendor_namespace.unwrap();
    let link_ns = itf.link_namespaces.unwrap();

    unsafe {
        // Fixture path has no arm64 component, so this exercises the ELF
        // header fallback in isSupported.
        let fix_c = CString::new(fixture_path.to_str().unwrap()).unwrap();
        assert!(is_sup(fix_c.as_ptr()), "arm64 ELF file should be isSupported");

        // Namespace APIs.
        let ns_name = CString::new("dl-ns").unwrap();
        let ns_ld = CString::new(dir_path.to_str().unwrap()).unwrap();
        let def = CString::new("").unwrap();
        let ns = create_ns(
            ns_name.as_ptr(),
            ns_ld.as_ptr(),
            def.as_ptr(),
            0,
            std::ptr::null(),
            std::ptr::null_mut(),
        );
        assert!(!ns.is_null());
        let shared = CString::new("libfoo.so").unwrap();
        assert!(link_ns(ns, ns, shared.as_ptr()));
        assert!(!link_ns(
            std::ptr::null_mut(),
            ns,
            shared.as_ptr()
        ));
        let sys = CString::new("system").unwrap();
        assert!(!get_exported(sys.as_ptr()).is_null());
        assert!(!get_vendor().is_null());
        assert!(itf.init_anonymous_namespace.unwrap()(
            std::ptr::null(),
            std::ptr::null()
        ));
        itf.pre_zygote_fork.unwrap()();
        assert!(itf.get_signal_handler.unwrap()(11).is_none());

        // loadLibrary + getTrampoline through the cdylib.
        let h = load_library(fix_c.as_ptr(), 2);
        assert!(!h.is_null(), "loadLibrary failed: {:?}", CStr::from_ptr(get_error()));
        let name = CString::new("JNI_OnLoad").unwrap();
        let shorty = CString::new("VI").unwrap();
        let thunk = get_trampoline_jni(h, name.as_ptr(), shorty.as_ptr(), 2, 1);
        assert!(!thunk.is_null());
        // Default executor is Noop, so the thunk must return 0 without crashing.
        let f: extern "C" fn(u64, u64) -> u64 = std::mem::transmute(thunk);
        assert_eq!(f(0, 0), 0);

        let foo = CString::new("foo").unwrap();
        let s1 = CString::new("V").unwrap();
        let thunk2 = get_trampoline(h, foo.as_ptr(), s1.as_ptr(), 1);
        assert!(!thunk2.is_null());

        // loadLibraryExt with namespace also works.
        let h2 = load_library_ext(fix_c.as_ptr(), 2, ns);
        assert!(!h2.is_null());
        assert_eq!(h2, h, "same path should reuse the loaded library");

        // Raw function pointer trampoline (Noop returns 0).
        let tp = get_trampoline_ptr(0x1234 as *const c_void, s1.as_ptr(), 1, 1);
        assert!(!tp.is_null());
        let fp: extern "C" fn() -> u64 = std::mem::transmute(tp);
        assert_eq!(fp(), 0);

        // unload
        assert_eq!(unload_library(h), 0);
        assert_ne!(unload_library(h), 0);

        // missing library sets error
        let missing = CString::new("/nonexistent/arm64/libmissing.so").unwrap();
        assert!(load_library(missing.as_ptr(), 2).is_null());
        let msg = CStr::from_ptr(get_error()).to_string_lossy().into_owned();
        assert!(msg.contains("libmissing.so"), "msg={}", msg);
        let _ = (loaded_ok(&layout), layout.symbol_values.len());
    }

    assert_eq!(unsafe { dlclose(handle) }, 0);
}

fn loaded_ok(_l: &testelf::FixtureLayout) -> bool {
    true
}
