//! Integration tests for the bridge callbacks, ELF loader and trampolines.
//! Run with `cargo test --offline`.

use std::ffi::{c_char, c_void, CStr, CString};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use tachyon_bridge::abi::{NativeBridgeCallbacks, NativeBridgeRuntimeCallbacks, NativeBridgeRuntimeValues};
use tachyon_bridge::elf::ElfLoader;
use tachyon_bridge::executor::{CallKind, HostRet, MockExecutor};
use tachyon_bridge::loader::{Loader, TlsInfo};
use tachyon_bridge::mock::MockLoader;
use tachyon_bridge::testelf::{self, *};
use tachyon_bridge::{
    self as bridge, namespace, reset_bridge, set_executor_arc, set_loader_arc,
    NativeBridgeItf,
};

static TEST_LOCK: Mutex<()> = Mutex::new(());
static DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn guard() -> MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn fresh_dir() -> PathBuf {
    let n = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "tachyon-bridge-test-{}-{}",
        std::process::id(),
        n
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_fixture_in(dir: &Path, spec: &FixtureSpec, filename: &str) -> (PathBuf, FixtureLayout) {
    let layout = testelf::build_fixture(spec).expect("fixture build");
    let path = dir.join(filename);
    fs::write(&path, &layout.bytes).expect("write fixture");
    (path, layout)
}

fn write_fixture(spec: &FixtureSpec, filename: &str) -> (PathBuf, FixtureLayout) {
    write_fixture_in(&fresh_dir(), spec, filename)
}

fn itf() -> &'static NativeBridgeCallbacks {
    &NativeBridgeItf
}

fn perms_at(addr: u64) -> String {
    let maps = fs::read_to_string("/proc/self/maps").expect("read maps");
    for line in maps.lines() {
        let mut it = line.split_whitespace();
        let range = match it.next() {
            Some(r) => r,
            None => continue,
        };
        let perms = it.next().unwrap_or("");
        let (s, e) = range.split_once('-').unwrap();
        let s = u64::from_str_radix(s, 16).unwrap();
        let e = u64::from_str_radix(e, 16).unwrap();
        if addr >= s && addr < e {
            return perms.to_string();
        }
    }
    panic!("address {:#x} not found in /proc/self/maps", addr);
}

fn free_exec_addr() -> u64 {
    let maps = fs::read_to_string("/proc/self/maps").unwrap();
    let mut ranges = Vec::new();
    for line in maps.lines() {
        let range = line.split_whitespace().next().unwrap();
        let (s, e) = range.split_once('-').unwrap();
        ranges.push((
            u64::from_str_radix(s, 16).unwrap(),
            u64::from_str_radix(e, 16).unwrap(),
        ));
    }
    let mut cand = 0x2000_0000u64;
    loop {
        let end = cand + 0x10_0000;
        if !ranges.iter().any(|(s, e)| cand < *e && end > *s) {
            return cand;
        }
        cand += 0x10_0000;
    }
}

unsafe fn read_u64(addr: u64) -> u64 {
    std::ptr::read_unaligned(addr as *const u64)
}
unsafe fn read_u32(addr: u64) -> u32 {
    std::ptr::read_unaligned(addr as *const u32)
}
unsafe fn read_u8(addr: u64) -> u8 {
    *(addr as *const u8)
}

fn simple_spec() -> FixtureSpec {
    FixtureSpec {
        symbols: vec![
            Symbol::func("foo", 0),
            Symbol::func("bar", 4),
            Symbol::object_data("data_sym", 0),
            Symbol::object_rodata("ro_sym", 0),
        ],
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------
// initialize / app env / callback basics
// ---------------------------------------------------------------------------

unsafe extern "C" fn mock_shorty(_e: *mut c_void, _m: *mut c_void) -> *const c_char {
    b"V\0".as_ptr() as *const c_char
}
unsafe extern "C" fn mock_count(_e: *mut c_void, _c: *mut c_void) -> u32 {
    0
}
unsafe extern "C" fn mock_methods(
    _e: *mut c_void,
    _c: *mut c_void,
    _m: *mut c_void,
    _n: u32,
) -> u32 {
    0
}

#[test]
fn initialize_stores_state_and_is_idempotent() {
    let _g = guard();
    reset_bridge();
    assert!(bridge::last_error_string().is_empty());
    let init = itf().initialize.unwrap();
    let cbs = NativeBridgeRuntimeCallbacks {
        get_method_shorty: Some(mock_shorty),
        get_native_method_count: Some(mock_count),
        get_native_methods: Some(mock_methods),
    };
    let dir = CString::new("/data/user/0/com.example/code_cache").unwrap();
    let isa = CString::new("arm64").unwrap();

    // Null ISA is rejected.
    unsafe {
        assert!(!init(&cbs, dir.as_ptr(), std::ptr::null()));
        assert!(!bridge::last_error_string().is_empty());
        // The ISA argument is the RUNTIME's own ISA (ART passes x86_64 on this host); the bridge
        // must accept it, since the guest ISA it emulates is always arm64.
        let host = CString::new("x86_64").unwrap();
        assert!(init(&cbs, dir.as_ptr(), host.as_ptr()));
    }
    assert!(bridge::is_initialized());
    let stored = bridge::runtime_callbacks().unwrap();
    assert_eq!(
        stored.get_method_shorty.unwrap() as usize,
        mock_shorty as *const () as usize
    );
    assert_eq!(
        stored.get_native_method_count.unwrap() as usize,
        mock_count as *const () as usize
    );
    assert_eq!(bridge::app_data_dir().as_deref(), Some("/data/user/0/com.example/code_cache"));
    assert_eq!(bridge::instruction_set().as_deref(), Some("x86_64"));

    // Idempotent: second call returns true and keeps the original state.
    unsafe {
        let other_dir = CString::new("/other").unwrap();
        let isa2 = CString::new("arm64-v8a").unwrap();
        assert!(init(std::ptr::null(), other_dir.as_ptr(), isa2.as_ptr()));
    }
    assert_eq!(bridge::app_data_dir().as_deref(), Some("/data/user/0/com.example/code_cache"));
    assert_eq!(bridge::instruction_set().as_deref(), Some("x86_64"));

    // Null private_dir is accepted.
    reset_bridge();
    assert!(!bridge::is_initialized());
    unsafe {
        assert!(init(std::ptr::null(), std::ptr::null(), isa.as_ptr()));
    }
    assert_eq!(bridge::app_data_dir(), None);
    assert!(bridge::runtime_callbacks().is_none());
    reset_bridge();
}

#[test]
fn app_env_via_callback() {
    let _g = guard();
    let get_env = itf().get_app_env.unwrap();
    for isa in ["arm64", "arm64-v8a"] {
        let c = CString::new(isa).unwrap();
        let v = unsafe { get_env(c.as_ptr()) };
        assert!(!v.is_null());
        let v: &NativeBridgeRuntimeValues = unsafe { &*v };
        unsafe {
            assert_eq!(CStr::from_ptr(v.os_arch).to_str().unwrap(), "arm64");
            assert_eq!(CStr::from_ptr(v.cpu_abi).to_str().unwrap(), "arm64-v8a");
            assert!(v.cpu_abi2.is_null());
            assert_eq!(v.abi_count, 3);
            let abs = std::slice::from_raw_parts(v.supported_abis, v.abi_count as usize);
            assert_eq!(CStr::from_ptr(abs[0]).to_str().unwrap(), "arm64-v8a");
            assert_eq!(CStr::from_ptr(abs[1]).to_str().unwrap(), "armeabi-v7a");
            assert_eq!(CStr::from_ptr(abs[2]).to_str().unwrap(), "armeabi");
        }
    }
    let bad = CString::new("x86_64").unwrap();
    assert!(unsafe { get_env(bad.as_ptr()) }.is_null());
    assert!(unsafe { get_env(std::ptr::null()) }.is_null());
}

#[test]
fn basic_callbacks_and_stubs() {
    let _g = guard();
    reset_bridge();
    assert!(bridge::last_error_string().is_empty());
    unsafe {
        assert!(!itf().is_supported.unwrap()(std::ptr::null()));
        let good = CString::new("/data/app/x/lib/arm64/libx.so").unwrap();
        let bad = CString::new("/data/app/x/lib/x86_64/libx.so").unwrap();
        assert!(itf().is_supported.unwrap()(good.as_ptr()));
        assert!(!itf().is_supported.unwrap()(bad.as_ptr()));

        let pgood = CString::new("/system/lib64/arm64:/vendor/lib64/arm64").unwrap();
        let pbad = CString::new("/system/lib64:/vendor/lib64").unwrap();
        assert!(itf().is_path_supported.unwrap()(pgood.as_ptr()));
        assert!(!itf().is_path_supported.unwrap()(pbad.as_ptr()));
        assert!(!itf().is_path_supported.unwrap()(std::ptr::null()));

        // version/compat
        assert!(itf().is_compatible_with.unwrap()(3));
        assert!(itf().is_compatible_with.unwrap()(8));
        assert!(!itf().is_compatible_with.unwrap()(0));
        assert!(!itf().is_compatible_with.unwrap()(9));

        // signal handler stub
        assert!(itf().get_signal_handler.unwrap()(11).is_none());

        // preZygoteFork and initAnonymousNamespace stubs
        itf().pre_zygote_fork.unwrap()();
        assert!(itf().init_anonymous_namespace.unwrap()(
            std::ptr::null(),
            std::ptr::null()
        ));

        // error is set on failure
        let missing = CString::new("/nonexistent/lib/arm64/libnope.so").unwrap();
        assert!(itf().load_library.unwrap()(missing.as_ptr(), 2).is_null());
        let msg = CStr::from_ptr(itf().get_error.unwrap()())
            .to_string_lossy()
            .into_owned();
        assert!(msg.contains("libnope.so"), "error was {:?}", msg);
        assert!(itf().load_library.unwrap()(std::ptr::null(), 2).is_null());

        // unload of null/invalid handles
        assert_ne!(itf().unload_library.unwrap()(std::ptr::null_mut()), 0);
        assert_ne!(
            itf().unload_library.unwrap()(0xdead_beef as *mut c_void),
            0
        );
        assert!(!bridge::last_error_string().is_empty());
    }
    reset_bridge();
}

#[test]
fn namespace_callbacks() {
    let _g = guard();
    reset_bridge();
    namespace::reset();
    unsafe {
        let name = CString::new("test-ns").unwrap();
        let ld = CString::new("/data/ld").unwrap();
        let def = CString::new("/data/def").unwrap();
        let perm = CString::new("/data/perm").unwrap();
        let ns = itf().create_namespace.unwrap()(
            name.as_ptr(),
            ld.as_ptr(),
            def.as_ptr(),
            2,
            perm.as_ptr(),
            std::ptr::null_mut(),
        );
        assert!(!ns.is_null());
        // Recreating same name returns the same pointer.
        let ns2 = itf().create_namespace.unwrap()(
            name.as_ptr(),
            ld.as_ptr(),
            def.as_ptr(),
            2,
            perm.as_ptr(),
            std::ptr::null_mut(),
        );
        assert_eq!(ns, ns2);

        let ns_b = itf().create_namespace.unwrap()(
            CString::new("test-ns-b").unwrap().as_ptr(),
            CString::new("/data/b").unwrap().as_ptr(),
            CString::new("").unwrap().as_ptr(),
            0,
            std::ptr::null(),
            ns,
        );
        assert!(!ns_b.is_null());

        let libs = CString::new("libfoo.so:libbar.so").unwrap();
        assert!(itf().link_namespaces.unwrap()(ns, ns_b, libs.as_ptr()));
        assert!(!itf().link_namespaces.unwrap()(
            ns,
            0x1234 as *mut tachyon_bridge::abi::NativeBridgeNamespace,
            libs.as_ptr()
        ));
        assert!(!itf().link_namespaces.unwrap()(ns, ns_b, std::ptr::null()));
        assert!(!bridge::last_error_string().is_empty());

        let sys_name = CString::new("system").unwrap();
        let sphal_name = CString::new("sphal").unwrap();
        let sys_ns = itf().get_exported_namespace.unwrap()(sys_name.as_ptr());
        let sphal_ns = itf().get_exported_namespace.unwrap()(sphal_name.as_ptr());
        let vendor_ns = itf().get_vendor_namespace.unwrap()();
        assert!(!sys_ns.is_null());
        assert!(!sphal_ns.is_null());
        assert_eq!(vendor_ns, sphal_ns);
        let bogus = CString::new("does-not-exist").unwrap();
        assert!(itf().get_exported_namespace.unwrap()(bogus.as_ptr()).is_null());
        assert!(itf().get_exported_namespace.unwrap()(std::ptr::null()).is_null());
    }
    reset_bridge();
}

// ---------------------------------------------------------------------------
// Mock loader + trampoline flow through callbacks
// ---------------------------------------------------------------------------

#[test]
fn mock_loader_bridge_flow_and_trampolines() {
    let _g = guard();
    reset_bridge();
    let loader = Arc::new(MockLoader::new());
    let handle = loader.add_library(
        "/fake/libtest.so",
        &[("JNI_OnLoad", 0x1000), ("nativeFoo", 0x2000)],
        vec![0x3000],
        &[(0x1000, 0x1100)],
    );
    let exec = Arc::new(MockExecutor::new());
    exec.set_return(HostRet {
        rax: 0x1234_5678,
        xmm0: [7, 8],
    });
    set_loader_arc(loader.clone());
    set_executor_arc(exec.clone());

    let isa = CString::new("arm64").unwrap();
    let dir = CString::new("/tmp/cache").unwrap();
    unsafe {
        assert!(itf().initialize.unwrap()(
            std::ptr::null(),
            dir.as_ptr(),
            isa.as_ptr()
        ));
        let path = CString::new("/fake/libtest.so").unwrap();
        let h = itf().load_library.unwrap()(path.as_ptr(), 2);
        assert_eq!(h, handle);
    }
    assert_eq!(exec.init_calls(), vec![(handle as usize, 0x3000)]);

    unsafe {
        // legacy getTrampoline
        let name = CString::new("nativeFoo").unwrap();
        let shorty = CString::new("I").unwrap();
        let t1 = itf().get_trampoline.unwrap()(handle, name.as_ptr(), shorty.as_ptr(), 1);
        assert!(!t1.is_null());
        let f: extern "C" fn(u64, u64) -> u64 = std::mem::transmute(t1);
        assert_eq!(f(0xAA, 0xBB), 0x1234_5678);

        // JNI_OnLoad through getTrampolineWithJNICallType
        let onload = CString::new("JNI_OnLoad").unwrap();
        let vi = CString::new("VI").unwrap();
        let t2 = itf().get_trampoline_with_jni_call_type.unwrap()(
            handle,
            onload.as_ptr(),
            vi.as_ptr(),
            2,
            1,
        );
        assert!(!t2.is_null());
        let f2: extern "C" fn(u64, u64) -> u64 = std::mem::transmute(t2);
        assert_eq!(f2(0xCAFE, 0xBEEF), 0x1234_5678);

        // CriticalNative call type
        let t3 = itf().get_trampoline_with_jni_call_type.unwrap()(
            handle,
            name.as_ptr(),
            shorty.as_ptr(),
            1,
            2,
        );
        assert!(!t3.is_null());
        let f3: extern "C" fn(u64) -> u64 = std::mem::transmute(t3);
        assert_eq!(f3(0x77), 0x1234_5678);

        // getTrampolineForFunctionPointer
        let t4 = itf().get_trampoline_for_function_pointer.unwrap()(
            0x9999 as *const c_void,
            shorty.as_ptr(),
            1,
            1,
        );
        assert!(!t4.is_null());
        let f4: extern "C" fn() -> u64 = std::mem::transmute(t4);
        assert_eq!(f4(), 0x1234_5678);

        // Unknown symbol -> null + error
        let missing = CString::new("missingSymbol").unwrap();
        assert!(itf().get_trampoline.unwrap()(
            handle,
            missing.as_ptr(),
            shorty.as_ptr(),
            1
        )
        .is_null());
        assert!(bridge::last_error_string().contains("missingSymbol"));

        // isNativeBridgeFunctionPointer
        assert!(itf().is_native_bridge_function_pointer.unwrap()(0x1050 as *const c_void));
        assert!(!itf().is_native_bridge_function_pointer.unwrap()(0x1200 as *const c_void));
        assert!(!itf().is_native_bridge_function_pointer.unwrap()(std::ptr::null()));

        // unload
        assert_eq!(itf().unload_library.unwrap()(handle), 0);
        assert_eq!(loader.loaded_count(), 0);
        assert_ne!(itf().unload_library.unwrap()(handle), 0);
    }

    let calls = exec.calls();
    assert_eq!(calls.len(), 4);
    // call 0: legacy getTrampoline -> nativeFoo regular
    assert_eq!(calls[0].kind, CallKind::NativeMethod);
    assert_eq!(calls[0].handle, handle as usize);
    assert_eq!(calls[0].entry, 0x2000);
    assert_eq!(calls[0].name, "nativeFoo");
    assert_eq!(calls[0].shorty, "I");
    assert_eq!(calls[0].len, 1);
    assert_eq!(calls[0].jni_call_type, 1);
    assert_eq!(calls[0].args.gpr[0], 0xAA);
    assert_eq!(calls[0].args.gpr[1], 0xBB);
    // call 1: JNI_OnLoad
    assert_eq!(calls[1].kind, CallKind::JniOnLoad);
    assert_eq!(calls[1].entry, 0x1000);
    assert_eq!(calls[1].name, "JNI_OnLoad");
    assert_eq!(calls[1].shorty, "VI");
    assert_eq!(calls[1].len, 2);
    assert_eq!(calls[1].args.gpr[0], 0xCAFE);
    // call 2: critical native
    assert_eq!(calls[2].jni_call_type, 2);
    assert_eq!(calls[2].shorty, "I");
    // call 3: function pointer
    assert_eq!(calls[3].entry, 0x9999);
    assert_eq!(calls[3].handle, 0);
    assert_eq!(calls[3].name, "");
    assert_eq!(calls[3].kind, CallKind::NativeMethod);

    // loadLibraryExt records namespace pointer
    reset_bridge();
    exec.clear();
    let loader2 = Arc::new(MockLoader::new());
    let h2 = loader2.add_library("/fake/libns.so", &[("f", 1)], vec![], &[]);
    set_loader_arc(loader2.clone());
    namespace::reset();
    let ns_name = CString::new("ns-load").unwrap();
    unsafe {
        let ns = itf().create_namespace.unwrap()(
            ns_name.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            std::ptr::null(),
            std::ptr::null_mut(),
        );
        let p = CString::new("/fake/libns.so").unwrap();
        assert_eq!(itf().load_library_ext.unwrap()(p.as_ptr(), 2, ns), h2);
    }
    let reqs = loader2.load_requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].0, "/fake/libns.so");
    assert_eq!(reqs[0].1, 2);
    assert_ne!(reqs[0].2, 0);
    reset_bridge();
}

#[test]
fn mock_load_failure_sets_error() {
    let _g = guard();
    reset_bridge();
    let loader = Arc::new(MockLoader::new());
    loader.set_fail_load(Some("simulated load failure".into()));
    set_loader_arc(loader);
    let isa = CString::new("arm64").unwrap();
    unsafe {
        assert!(itf().initialize.unwrap()(
            std::ptr::null(),
            std::ptr::null(),
            isa.as_ptr()
        ));
        let p = CString::new("/fake/whatever.so").unwrap();
        assert!(itf().load_library.unwrap()(p.as_ptr(), 2).is_null());
        let msg = CStr::from_ptr(itf().get_error.unwrap()())
            .to_string_lossy()
            .into_owned();
        assert!(msg.contains("simulated load failure"), "msg={}", msg);
    }
    reset_bridge();
}

// ---------------------------------------------------------------------------
// Default ELF loader
// ---------------------------------------------------------------------------

#[test]
fn elf_loader_relocations_tls_init_and_protections() {
    let _g = guard();
    let mut spec = FixtureSpec::default();
    spec.text = vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
    spec.rodata = vec![0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x02, 0x03, 0x04];
    spec.data = vec![0u8; 80];
    spec.data[56..64].copy_from_slice(&0x1234u64.to_le_bytes());
    spec.tls = Some(TlsSpec {
        image: (1u8..=16).collect(),
        memsz: 32,
        align: 16,
    });
    spec.symbols = vec![
        Symbol::func("foo", 0),
        Symbol::func("JNI_OnLoad", 4),
        Symbol::object_data("slot_rel", 0),
        Symbol::object_data("slot_abs", 8),
        Symbol::object_data("slot_glob", 16),
        Symbol::object_data("slot_jump", 24),
        Symbol::object_data("slot_tprel", 32),
        Symbol::object_data("slot_dtpmod", 40),
        Symbol::object_data("slot_dtprel", 48),
        Symbol::object_data("slot_relr", 56),
        Symbol::object_data("slot_abs32", 64),
        Symbol::object_rodata("ro_sym", 0),
        Symbol::tls("tlsvar", 8, 8),
    ];
    spec.relocs = vec![
        Reloc::data(0, R_AARCH64_RELATIVE, Some("foo"), 0),
        Reloc::data(8, R_AARCH64_ABS64, Some("foo"), 16),
        Reloc::data(16, R_AARCH64_GLOB_DAT, Some("foo"), 0),
        Reloc::data(32, R_AARCH64_TLS_TPREL64, Some("tlsvar"), 4),
        Reloc::data(40, R_AARCH64_TLS_DTPMOD64, Some("tlsvar"), 0),
        Reloc::data(48, R_AARCH64_TLS_DTPREL64, Some("tlsvar"), 4),
        Reloc::data(64, R_AARCH64_ABS32, Some("foo"), 4),
    ];
    spec.plt_relocs = vec![Reloc::data(24, R_AARCH64_JUMP_SLOT, Some("JNI_OnLoad"), 0)];
    spec.relr_slots = vec![56];
    spec.init_symbols = vec!["foo".into(), "bar".into()];
    spec.symbols.push(Symbol::func("bar", 4));
    spec.dt_init = None;
    // init array entries need separate slots; avoid overlap with our data slots
    // by moving init array into its own data region (builder places it after
    // user data, so init_symbols only add RELATIVE relocs there).

    let (path, layout) = write_fixture(&spec, "libreloc.so");
    let loader = ElfLoader::new();
    let handle = loader
        .load(path.to_str().unwrap(), 2, std::ptr::null_mut())
        .expect("load fixture");
    assert!(!handle.is_null());

    let foo = loader.resolve(handle, "foo").expect("resolve foo");
    let load_bias = foo - layout.symbol_values["foo"];
    assert_eq!(
        foo,
        load_bias + layout.symbol_values["foo"],
        "identity mapping"
    );
    // All symbols are at their link-time vaddr + load_bias.
    for (name, vaddr) in &layout.symbol_values {
        if name == "tlsvar" {
            continue;
        }
        let resolved = loader.resolve(handle, name).unwrap_or_else(|| panic!("resolve {}", name));
        assert_eq!(resolved, load_bias + *vaddr, "symbol {}", name);
    }
    // Code bytes are readable at the resolved address.
    unsafe {
        assert_eq!(read_u8(foo), 0x11);
        assert_eq!(read_u8(foo + 1), 0x22);
        assert_eq!(read_u8(loader.resolve(handle, "ro_sym").unwrap()), 0xDE);
    }

    // Relocation slots.
    unsafe {
        let rel = loader.resolve(handle, "slot_rel").unwrap();
        let abs = loader.resolve(handle, "slot_abs").unwrap();
        let glob = loader.resolve(handle, "slot_glob").unwrap();
        let jump = loader.resolve(handle, "slot_jump").unwrap();
        let tprel = loader.resolve(handle, "slot_tprel").unwrap();
        let dtpmod = loader.resolve(handle, "slot_dtpmod").unwrap();
        let dtprel = loader.resolve(handle, "slot_dtprel").unwrap();
        let relr = loader.resolve(handle, "slot_relr").unwrap();
        let abs32 = loader.resolve(handle, "slot_abs32").unwrap();

        assert_eq!(read_u64(rel), foo);
        assert_eq!(read_u64(abs), foo + 16);
        assert_eq!(read_u64(glob), foo);
        let jni_onload = loader.resolve(handle, "JNI_OnLoad").unwrap();
        assert_eq!(read_u64(jump), jni_onload);
        let tls = loader.tls_info(handle).expect("tls info");
        assert_eq!(tls.modid, 1);
        assert_eq!(tls.tp_offset % 16, 0);
        assert_eq!(tls.size, 32);
        assert_eq!(tls.image_size, 16);
        assert_eq!(
            read_u64(tprel),
            tls.tp_offset.wrapping_add(8).wrapping_add(4)
        );
        assert_eq!(read_u64(dtpmod), tls.modid);
        assert_eq!(read_u64(dtprel), 8 + 4);
        assert_eq!(read_u64(relr), 0x1234u64.wrapping_add(load_bias));
        assert_eq!(read_u32(abs32), (foo.wrapping_add(4)) as u32);

        // TLS image bytes are at the mapped image address.
        let img = std::slice::from_raw_parts(tls.image_addr as *const u8, 16);
        assert_eq!(img, &(1u8..=16).collect::<Vec<u8>>()[..]);
    }

    // init_array: foo and bar (builder placed them in declaration order).
    let bar = loader.resolve(handle, "bar").unwrap();
    let inits = loader.init_functions(handle);
    assert_eq!(inits, vec![foo, bar]);

    // Permissions from /proc/self/maps.
    assert!(perms_at(foo).starts_with("r-x"), "text={}", perms_at(foo));
    let ro = loader.resolve(handle, "ro_sym").unwrap();
    assert!(perms_at(ro).starts_with("r--"), "rodata={}", perms_at(ro));
    let data = loader.resolve(handle, "slot_rel").unwrap();
    assert!(perms_at(data).starts_with("rw-"), "data={}", perms_at(data));

    // Address range detection.
    assert!(loader.contains_address(foo));
    assert!(loader.contains_address(data));
    assert!(!loader.contains_address(1));
    assert!(!loader.contains_address(0));

    // Unload.
    loader.unload(handle).expect("unload");
    assert!(!loader.contains_address(foo));
    assert_eq!(loader.loaded_count(), 0);
    assert!(loader.resolve(handle, "foo").is_none());
    assert!(loader.unload(handle).is_err());
}

#[test]
fn elf_loader_dt_init_ordering() {
    let _g = guard();
    let mut spec = simple_spec();
    spec.init_symbols = vec!["foo".into(), "bar".into()];
    spec.dt_init = Some("bar".into());
    let (path, layout) = write_fixture(&spec, "libinit.so");
    let loader = ElfLoader::new();
    let h = loader
        .load(path.to_str().unwrap(), 2, std::ptr::null_mut())
        .expect("load");
    let foo = loader.resolve(h, "foo").unwrap();
    let bar = loader.resolve(h, "bar").unwrap();
    let bias = foo - layout.symbol_values["foo"];
    assert_eq!(bar, bias + layout.symbol_values["bar"]);
    assert_eq!(loader.init_functions(h), vec![bar, foo, bar]);
    loader.unload(h).unwrap();
}

#[test]
fn bridge_load_runs_init_functions_via_executor() {
    let _g = guard();
    reset_bridge();
    let exec = Arc::new(MockExecutor::new());
    set_executor_arc(exec.clone());
    let isa = CString::new("arm64").unwrap();
    unsafe {
        assert!(itf().initialize.unwrap()(
            std::ptr::null(),
            std::ptr::null(),
            isa.as_ptr()
        ));
    }
    let mut spec = simple_spec();
    spec.init_symbols = vec!["foo".into(), "bar".into()];
    let (path, layout) = write_fixture(&spec, "libinitcb.so");
    let path_c = CString::new(path.to_str().unwrap()).unwrap();
    let handle = unsafe { itf().load_library.unwrap()(path_c.as_ptr(), 2) };
    assert!(!handle.is_null());
    let foo = bridge::get_trampoline_for_symbol(handle, "foo", "", 0, 1)
        .expect("foo symbol"); // sanity: resolution works
    assert!(!foo.is_null());

    let inits = exec.init_calls();
    assert_eq!(inits.len(), 2);
    assert_eq!(inits[0].0, handle as usize);
    assert_eq!(inits[1].0, handle as usize);
    // Verify they are the resolved init symbols (relative high addresses).
    assert!(inits[0].1 > 0x1000);
    assert!(inits[1].1 > 0x1000);
    assert_eq!(
        inits[0].1.wrapping_sub(layout.symbol_values["foo"]),
        inits[1].1.wrapping_sub(layout.symbol_values["bar"])
    );

    unsafe {
        assert_eq!(itf().unload_library.unwrap()(handle), 0);
    }
    reset_bridge();
}

#[test]
fn bridge_init_failure_aborts_load() {
    let _g = guard();
    reset_bridge();
    let loader = Arc::new(ElfLoader::new());
    set_loader_arc(loader.clone());
    let exec = Arc::new(MockExecutor::new());
    exec.set_init_error(Some("init exploded".into()));
    set_executor_arc(exec);
    let mut spec = simple_spec();
    spec.init_symbols = vec!["foo".into()];
    let (path, _layout) = write_fixture(&spec, "libinitfail.so");
    let res = bridge::load_library_str(path.to_str().unwrap(), 2, std::ptr::null_mut());
    assert!(res.is_err());
    let err = res.err().unwrap();
    assert!(err.contains("init function"), "err={}", err);
    assert!(err.contains("init exploded"), "err={}", err);
    assert_eq!(loader.loaded_count(), 0, "failed load must unload the library");
    reset_bridge();
}

#[test]
fn elf_loader_dt_needed_resolution() {
    let _g = guard();
    let dir = fresh_dir();
    let dep_spec = FixtureSpec {
        symbols: vec![Symbol::func("dep_fn", 0)],
        soname: Some("libdep.so".into()),
        ..Default::default()
    };
    let (dep_path, _dep_layout) = write_fixture_in(&dir, &dep_spec, "libdep.so");

    let mut main_spec = FixtureSpec::default();
    main_spec.symbols = vec![
        Symbol::undefined("dep_fn"),
        Symbol::object_data("slot", 0),
    ];
    main_spec.needed = vec!["libdep.so".into()];
    main_spec.relocs = vec![Reloc::data(0, R_AARCH64_JUMP_SLOT, Some("dep_fn"), 0)];
    main_spec.soname = Some("libmain.so".into());
    let (main_path, _main_layout) = write_fixture_in(&dir, &main_spec, "libmain.so");

    let loader = ElfLoader::new();
    let h = loader
        .load(main_path.to_str().unwrap(), 2, std::ptr::null_mut())
        .expect("load main");
    let slot = loader.resolve(h, "slot").expect("slot");
    let dep_fn = loader.resolve(h, "dep_fn").expect("dep_fn through dependency graph");
    assert_ne!(dep_fn, 0);
    let val = unsafe { read_u64(slot) };
    assert_eq!(val, dep_fn);
    assert!(loader.contains_address(dep_fn));
    assert_eq!(loader.loaded_count(), 2, "dep + main");
    assert_eq!(
        loader.path(loader.resolve(h, "slot").map(|_| h).unwrap()).unwrap(),
        main_path.to_str().unwrap()
    );
    // Unloading main leaves dep loaded (no refcounting; see REPORT.md).
    loader.unload(h).unwrap();
    assert_eq!(loader.loaded_count(), 1);
    assert!(loader.resolve(0 as *mut c_void, "dep_fn").is_none());
    let _ = dep_path;
}

#[test]
fn elf_loader_missing_needed_and_unresolved_symbols() {
    let _g = guard();
    // Missing DT_NEEDED with perturbation but no relocation: allowed.
    let mut spec = FixtureSpec::default();
    spec.needed = vec!["libdoesnotexist.so".into()];
    spec.symbols = vec![Symbol::func("foo", 0)];
    let (path, _) = write_fixture(&spec, "libmissingneeded.so");
    let loader = ElfLoader::new();
    let h = loader
        .load(path.to_str().unwrap(), 2, std::ptr::null_mut())
        .expect("missing needed but no relocs loads");
    loader.unload(h).unwrap();

    // Strong unresolved symbol referenced by a relocation fails.
    let mut spec = FixtureSpec::default();
    spec.symbols = vec![
        Symbol::undefined("tachyon_definitely_missing_symbol_xyz"),
        Symbol::object_data("slot", 0),
    ];
    spec.relocs = vec![Reloc::data(
        0,
        R_AARCH64_ABS64,
        Some("tachyon_definitely_missing_symbol_xyz"),
        0,
    )];
    let (path2, _) = write_fixture(&spec, "libunresolved.so");
    let loader2 = ElfLoader::new();
    let err = loader2.load(path2.to_str().unwrap(), 2, std::ptr::null_mut()).unwrap_err();
    assert!(err.contains("unresolved symbol"), "err={}", err);
    assert!(err.contains("tachyon_definitely_missing_symbol_xyz"));
    assert_eq!(loader2.loaded_count(), 0);

    // Weak unresolved symbol resolves to 0.
    let mut spec = FixtureSpec::default();
    spec.symbols = vec![
        Symbol::undefined_weak("tachyon_weak_symbol_xyz"),
        Symbol::object_data("slot", 0),
    ];
    spec.relocs = vec![Reloc::data(
        0,
        R_AARCH64_ABS64,
        Some("tachyon_weak_symbol_xyz"),
        0,
    )];
    let (path3, _) = write_fixture(&spec, "libweak.so");
    let loader3 = ElfLoader::new();
    let h3 = loader3
        .load(path3.to_str().unwrap(), 2, std::ptr::null_mut())
        .expect("weak symbol load");
    let slot = loader3.resolve(h3, "slot").unwrap();
    assert_eq!(unsafe { read_u64(slot) }, 0);
    loader3.unload(h3).unwrap();
}

#[test]
fn elf_loader_gnu_hash_only_and_both() {
    let _g = guard();
    for mode in [HashMode::GnuOnly, HashMode::Both] {
        let spec = FixtureSpec {
            hash_mode: mode,
            symbols: vec![
                Symbol::func("foo", 0),
                Symbol::func("bar", 4),
                Symbol::object_data("obj", 8),
            ],
            ..Default::default()
        };
        let (path, layout) = write_fixture(&spec, &format!("libhash-{:?}.so", mode));
        let loader = ElfLoader::new();
        let h = loader
            .load(path.to_str().unwrap(), 2, std::ptr::null_mut())
            .expect("load hash fixture");
        let foo = loader.resolve(h, "foo").expect("foo");
        let bias = foo - layout.symbol_values["foo"];
        assert_eq!(loader.resolve(h, "bar").unwrap(), bias + layout.symbol_values["bar"]);
        assert_eq!(loader.resolve(h, "obj").unwrap(), bias + layout.symbol_values["obj"]);
        assert!(loader.resolve(h, "nope").is_none());
        loader.unload(h).unwrap();
    }
}

#[test]
fn elf_loader_tls_modules_get_distinct_offsets() {
    let _g = guard();
    let dir = fresh_dir();
    let spec_a = FixtureSpec {
        tls: Some(TlsSpec {
            image: vec![1, 2, 3, 4],
            memsz: 32,
            align: 16,
        }),
        symbols: vec![Symbol::func("a", 0)],
        ..Default::default()
    };
    let spec_b = FixtureSpec {
        tls: Some(TlsSpec {
            image: vec![5, 6, 7, 8],
            memsz: 16,
            align: 32,
        }),
        symbols: vec![Symbol::func("b", 0)],
        ..Default::default()
    };
    let (pa, _) = write_fixture_in(&dir, &spec_a, "libtlsa.so");
    let (pb, _) = write_fixture_in(&dir, &spec_b, "libtlsb.so");
    let loader = ElfLoader::new();
    let ha = loader.load(pa.to_str().unwrap(), 2, std::ptr::null_mut()).unwrap();
    let hb = loader.load(pb.to_str().unwrap(), 2, std::ptr::null_mut()).unwrap();
    let ta: TlsInfo = loader.tls_info(ha).unwrap();
    let tb: TlsInfo = loader.tls_info(hb).unwrap();
    assert_eq!(ta.modid, 1);
    assert_eq!(tb.modid, 2);
    assert_eq!(ta.tp_offset, 0);
    assert_eq!(ta.size, 32);
    assert_eq!(ta.align, 16);
    assert_eq!(tb.tp_offset, 32); // aligned up from 32 with align 32
    assert_ne!(ta.image_addr, tb.image_addr);
    loader.unload(ha).unwrap();
    loader.unload(hb).unwrap();
}

#[test]
fn elf_loader_et_exec_fixed_mapping_and_conflict() {
    let _g = guard();
    let dir = fresh_dir();
    let addr = free_exec_addr();
    let spec_a = FixtureSpec {
        exec_vaddr: Some(addr),
        text: vec![0xAB, 0xCD, 0xEF, 0x01],
        symbols: vec![Symbol::func("foo", 0), Symbol::object_data("data_sym", 0)],
        ..Default::default()
    };
    let spec_b = FixtureSpec {
        exec_vaddr: Some(addr),
        text: vec![0x55, 0x66, 0x77, 0x88],
        symbols: vec![Symbol::func("foo", 0)],
        ..Default::default()
    };
    let (pa, la) = write_fixture_in(&dir, &spec_a, "libexec_a.so");
    let (pb, lb) = write_fixture_in(&dir, &spec_b, "libexec_b.so");

    let loader = ElfLoader::new();
    let ha = loader
        .load(pa.to_str().unwrap(), 2, std::ptr::null_mut())
        .expect("exec load");
    let foo = loader.resolve(ha, "foo").expect("foo");
    assert_eq!(foo, la.symbol_values["foo"], "ET_EXEC load bias must be 0");
    assert_eq!(foo, addr + (la.text_vaddr - addr));
    unsafe {
        assert_eq!(read_u8(foo), 0xAB);
        assert_eq!(read_u8(foo + 3), 0x01);
    }

    // Second ET_EXEC at the same fixed address must fail cleanly.
    let err = loader
        .load(pb.to_str().unwrap(), 2, std::ptr::null_mut())
        .expect_err("address conflict");
    assert!(err.contains("mmap fixed"), "err={}", err);
    assert_eq!(loader.loaded_count(), 1);

    loader.unload(ha).unwrap();
    let hb = loader
        .load(pb.to_str().unwrap(), 2, std::ptr::null_mut())
        .expect("load after unload");
    assert_eq!(loader.resolve(hb, "foo").unwrap(), lb.symbol_values["foo"]);
    unsafe {
        assert_eq!(read_u8(lb.symbol_values["foo"]), 0x55);
    }
    loader.unload(hb).unwrap();
}

#[test]
fn elf_loader_malformed_and_unsupported() {
    let _g = guard();
    let dir = fresh_dir();
    let base_spec = simple_spec();
    let (good_path, _) = write_fixture_in(&dir, &base_spec, "good.so");
    let good_bytes = fs::read(&good_path).unwrap();

    let loader = ElfLoader::new();
    let check_err = |name: &str, bytes: &[u8], needle: &str| {
        let p = dir.join(name);
        fs::write(&p, bytes).unwrap();
        let err = loader
            .load(p.to_str().unwrap(), 2, std::ptr::null_mut())
            .expect_err(&format!("{} should fail", name));
        assert!(err.contains(needle), "{}: err={:?} wanted {:?}", name, err, needle);
        assert_eq!(loader.loaded_count(), 0, "{} left state behind", name);
    };

    check_err("trunc.so", &good_bytes[..32], "too small");
    let mut bad_magic = good_bytes.clone();
    bad_magic[0] = 0;
    check_err("magic.so", &bad_magic, "magic");
    let mut bad_class = good_bytes.clone();
    bad_class[4] = 1;
    check_err("class.so", &bad_class, "ELF64");
    let mut bad_machine = good_bytes.clone();
    bad_machine[18] = 62; // x86-64
    bad_machine[19] = 0;
    check_err("machine.so", &bad_machine, "machine");
    let mut bad_memsz = good_bytes.clone();
    // first phdr p_memsz at 64 + 40
    let small = 1u64.to_le_bytes();
    bad_memsz[64 + 40..64 + 48].copy_from_slice(&small);
    check_err("memsz.so", &bad_memsz, "p_filesz");
    let mut no_ph = good_bytes.clone();
    no_ph[56..58].copy_from_slice(&0u16.to_le_bytes());
    check_err("noph.so", &no_ph, "no program headers");

    // Unsupported relocation types.
    for (name, rtype, needle) in [
        ("reloc_unknown.so", 9999u32, "unsupported relocation type 9999"),
        ("reloc_tlsdesc.so", 1031u32, "TLSDESC"),
        ("reloc_irel.so", 1032u32, "IRELATIVE"),
    ] {
        let mut spec = FixtureSpec::default();
        spec.symbols = vec![Symbol::func("foo", 0), Symbol::object_data("slot", 0)];
        spec.relocs = vec![Reloc::data(0, rtype, Some("foo"), 0)];
        let (p, layout) = write_fixture_in(&dir, &spec, name);
        let err = loader.load(p.to_str().unwrap(), 2, std::ptr::null_mut()).unwrap_err();
        assert!(err.contains(needle), "{}: err={}", name, err);
        assert_eq!(loader.loaded_count(), 0);
        let _ = layout;
    }

    // Loader still healthy after all failures.
    let h = loader
        .load(good_path.to_str().unwrap(), 2, std::ptr::null_mut())
        .expect("valid load after failures");
    assert!(loader.resolve(h, "foo").is_some());
    loader.unload(h).unwrap();
}

#[test]
fn namespace_dependency_search_and_links() {
    let _g = guard();
    namespace::reset();
    let dir_a = fresh_dir();
    let dir_b = fresh_dir();

    let dep_spec = FixtureSpec {
        symbols: vec![Symbol::func("dep_fn", 0)],
        soname: Some("libdep.so".into()),
        ..Default::default()
    };
    write_fixture_in(&dir_b, &dep_spec, "libdep.so");

    let mut main_spec = FixtureSpec::default();
    main_spec.symbols = vec![
        Symbol::undefined("dep_fn"),
        Symbol::object_data("slot", 0),
    ];
    main_spec.needed = vec!["libdep.so".into()];
    main_spec.relocs = vec![Reloc::data(0, R_AARCH64_JUMP_SLOT, Some("dep_fn"), 0)];
    let (main_path, _) = write_fixture_in(&dir_a, &main_spec, "libnmain.so");

    // Without namespace: dep is in another directory -> unresolved.
    let loader = ElfLoader::new();
    let err = loader
        .load(main_path.to_str().unwrap(), 2, std::ptr::null_mut())
        .expect_err("dep not on path");
    assert!(err.contains("unresolved symbol"), "err={}", err);

    // With namespace ld_library_path = dir_b: works.
    let ns = namespace::create(
        "test-ns-paths",
        dir_b.to_str().unwrap(),
        "",
        0,
        "",
        std::ptr::null_mut(),
    );
    let h = loader
        .load(main_path.to_str().unwrap(), 2, ns)
        .expect("ns search load");
    let slot = loader.resolve(h, "slot").unwrap();
    let dep_fn = loader.resolve(h, "dep_fn").unwrap();
    assert_eq!(unsafe { read_u64(slot) }, dep_fn);
    loader.unload(h).unwrap();

    // Link namespaces: ns_a sees dir_a, ns_b has dir_b. Link libdep.so.
    namespace::reset();
    let ns_a = namespace::create(
        "ns-a",
        dir_a.to_str().unwrap(),
        "",
        0,
        "",
        std::ptr::null_mut(),
    );
    let ns_b = namespace::create(
        "ns-b",
        dir_b.to_str().unwrap(),
        "",
        0,
        "",
        std::ptr::null_mut(),
    );
    let loader2 = ElfLoader::new();
    // Without link: fails.
    assert!(loader2
        .load(main_path.to_str().unwrap(), 2, ns_a)
        .is_err());
    // Wrong soname link: still fails.
    assert!(namespace::link(ns_a, ns_b, "libother.so"));
    assert!(loader2
        .load(main_path.to_str().unwrap(), 2, ns_a)
        .is_err());
    // Correct soname link: succeeds.
    assert!(namespace::link(ns_a, ns_b, "libdep.so"));
    let h2 = loader2
        .load(main_path.to_str().unwrap(), 2, ns_a)
        .expect("linked namespace load");
    let dep_fn2 = loader2.resolve(h2, "dep_fn").unwrap();
    assert_ne!(dep_fn2, 0);
    assert_eq!(unsafe { read_u64(loader2.resolve(h2, "slot").unwrap()) }, dep_fn2);
    loader2.unload(h2).unwrap();
    namespace::reset();
}

#[test]
fn elf_loader_protections_and_relro() {
    let _g = guard();
    let mut spec = FixtureSpec::default();
    spec.symbols = vec![
        Symbol::func("foo", 0),
        Symbol::object_data("data_sym", 0),
        Symbol::object_rodata("ro_sym", 0),
    ];
    spec.relro = Some((0, 4096));
    let (path, _layout) = write_fixture(&spec, "librelro.so");
    let loader = ElfLoader::new();
    let h = loader
        .load(path.to_str().unwrap(), 2, std::ptr::null_mut())
        .unwrap();
    let foo = loader.resolve(h, "foo").unwrap();
    let data = loader.resolve(h, "data_sym").unwrap();
    let ro = loader.resolve(h, "ro_sym").unwrap();
    assert!(perms_at(foo).starts_with("r-x"));
    assert!(perms_at(ro).starts_with("r--"));
    // RELRO makes the data page read-only.
    assert!(
        perms_at(data).starts_with("r--"),
        "data page should be RELRO read-only, got {}",
        perms_at(data)
    );
    // Reading data still works.
    unsafe {
        let _ = read_u8(data);
    }
    loader.unload(h).unwrap();
}

#[test]
fn elf_loader_et_exec_from_bridge_callback() {
    let _g = guard();
    reset_bridge();
    let addr = free_exec_addr();
    let spec = FixtureSpec {
        exec_vaddr: Some(addr),
        symbols: vec![Symbol::func("foo", 0)],
        ..Default::default()
    };
    let (path, layout) = write_fixture(&spec, "libexec_cb.so");
    let isa = CString::new("arm64").unwrap();
    unsafe {
        assert!(itf().initialize.unwrap()(
            std::ptr::null(),
            std::ptr::null(),
            isa.as_ptr()
        ));
        let p = CString::new(path.to_str().unwrap()).unwrap();
        let h = itf().load_library.unwrap()(p.as_ptr(), 2);
        assert!(!h.is_null());
        assert!(itf().is_native_bridge_function_pointer.unwrap()(
            layout.symbol_values["foo"] as *const c_void
        ));
        // getTrampoline resolves the symbol through the default ELF loader.
        let sym = CString::new("foo").unwrap();
        let shorty = CString::new("V").unwrap();
        let thunk = itf().get_trampoline.unwrap()(
            h,
            sym.as_ptr(),
            shorty.as_ptr(),
            1,
        );
        assert!(!thunk.is_null());
        assert_eq!(itf().unload_library.unwrap()(h), 0);
    }
    reset_bridge();
}

#[test]
fn elf_loader_relr_bitmap_form() {
    let _g = guard();
    let mut spec = FixtureSpec::default();
    spec.data = vec![0u8; 64];
    for (i, off) in [0usize, 8, 16, 24, 32, 40].iter().enumerate() {
        let v = (i as u64 + 1) * 0x100;
        spec.data[*off..*off + 8].copy_from_slice(&v.to_le_bytes());
    }
    spec.symbols = vec![
        Symbol::object_data("s0", 0),
        Symbol::object_data("s1", 8),
        Symbol::object_data("s2", 16),
        Symbol::object_data("s3", 24),
        Symbol::object_data("s4", 32),
        Symbol::object_data("s5", 40),
        Symbol::func("anchor", 0),
    ];
    // Group 1: direct word for s0 + bitmap bits for s1,s2,s3.
    // Direct entry for s4 (relr_slots), s5 untouched.
    spec.relr_bitmap_groups = vec![(0, 0b111)];
    spec.relr_slots = vec![32];
    let (path, layout) = write_fixture(&spec, "librelrbitmap.so");
    let loader = ElfLoader::new();
    let h = loader
        .load(path.to_str().unwrap(), 2, std::ptr::null_mut())
        .expect("load relr bitmap fixture");
    let anchor = loader.resolve(h, "anchor").unwrap();
    let bias = anchor - layout.symbol_values["anchor"];
    let expect = [0x100u64, 0x200, 0x300, 0x400, 0x500, 0x600];
    for (i, off) in [0usize, 8, 16, 24, 32, 40].iter().enumerate() {
        let a = loader.resolve(h, &format!("s{}", i)).unwrap();
        let got = unsafe { read_u64(a) };
        let want = if i < 5 {
            expect[i].wrapping_add(bias)
        } else {
            expect[i] // s5 has no relr entry
        };
        assert_eq!(got, want, "slot {}", i);
        let _ = off;
    }
    loader.unload(h).unwrap();
}

#[test]
fn real_android16_ld_android_so_if_present() {
    let _g = guard();
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let p = PathBuf::from(home).join(
        ".cache/alr/android16-arm64/sysroot/system/lib64/ld-android.so",
    );
    if !p.is_file() {
        eprintln!("SKIP real ld-android.so test (file not present)");
        return;
    }
    let loader = ElfLoader::new();
    let h = loader
        .load(p.to_str().unwrap(), 2, std::ptr::null_mut())
        .expect("load real Android 16 arm64 ld-android.so");
    let a = loader.resolve(h, "__loader_shared_globals").expect("symbol");
    assert_ne!(a, 0);
    let b = loader.resolve(h, "__loader_dlopen").expect("symbol");
    assert_eq!(a, b); // both aliases at 0x4000 in ld-android.so
    assert!(loader.contains_address(a));
    // Text page must be executable, data page writable/relro-protected.
    assert!(perms_at(a).starts_with("r-x"), "perms={}", perms_at(a));
    loader.unload(h).unwrap();
}

/// A library built for the PC is opened as it is, and its functions need no trampoline.
#[test]
#[cfg(target_arch = "x86_64")]
fn native_library_is_not_translated() {
    let Some(path) = ["/usr/lib/libz.so.1", "/lib/x86_64-linux-gnu/libz.so.1", "/usr/lib64/libz.so.1"]
        .into_iter().find(|p| std::path::Path::new(p).exists()) else { return };
    let h = tachyon_bridge::load_library_str(path, 0, std::ptr::null_mut()).unwrap();
    let f = tachyon_bridge::get_trampoline_for_symbol(h, "zlibCompileFlags", "J", 1, 1).unwrap();
    let flags: extern "C" fn() -> std::ffi::c_ulong = unsafe { std::mem::transmute(f) };
    assert_ne!(flags(), 0);
    assert!(tachyon_bridge::get_trampoline_for_symbol(h, "no_such_function", "V", 1, 1).is_err());
    tachyon_bridge::unload_library(h).unwrap();
}

#[test]
fn pages_given_back_have_the_file_content_again() {
    // What packers rely on: MADV_DONTNEED on a library's pages brings back what is in the file.
    extern "C" {
        fn madvise(addr: *mut c_void, len: usize, advice: i32) -> i32;
    }
    let _g = guard();
    let mut spec = simple_spec();
    spec.text = (0..5 * 4096u32).map(|i| (i % 251) as u8 + 1).collect();
    let text = spec.text.clone();
    let (path, _) = write_fixture(&spec, "libgiveback.so");
    let loader = ElfLoader::new();
    let handle = loader.load(path.to_str().unwrap(), 0, std::ptr::null_mut()).expect("load");
    let foo = loader.resolve(handle, "foo").unwrap();
    let in_memory = || unsafe { std::slice::from_raw_parts(foo as *const u8, text.len()) }.to_vec();
    assert!(in_memory() == text);
    let page = (foo + 4095) & !4095;
    assert_eq!(unsafe { madvise(page as *mut c_void, 3 * 4096, 4) }, 0);
    assert!(in_memory() == text, "pages came back empty");
    loader.unload(handle).expect("unload");
}
