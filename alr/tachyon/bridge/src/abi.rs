//! Android NativeBridge ABI definitions (Android 16 / libnativebridge v8).
//!
//! Layout was taken from
//! `~/.cache/alr/aosp/x/art/libnativebridge/include/nativebridge/native_bridge.h`
//! and cross-checked against the offsets used by the real x86-64
//! `libnativebridge.so` in `~/.cache/alr/android16`:
//!
//! * `callbacks->isCompatibleWith`  is loaded from `0x30`
//! * `callbacks->getSignalHandler`  is loaded from `0x38`
//! * `callbacks->unloadLibrary`     is loaded from `0x40`
//! * `callbacks->getError`          is loaded from `0x48`
//! * `callbacks->isPathSupported`   is loaded from `0x50`
//! * `callbacks->createNamespace`   is loaded from `0x60`
//! * `callbacks->linkNamespaces`    is loaded from `0x68`
//! * `callbacks->loadLibraryExt`    is loaded from `0x70`
//! * `callbacks->getVendorNamespace` is loaded from `0x78`
//! * `callbacks->getExportedNamespace` is loaded from `0x80`
//! * `callbacks->preZygoteFork`     is loaded from `0x88`
//! * `callbacks->getTrampolineWithJNICallType` is loaded from `0x90`
//! * `callbacks->getTrampolineForFunctionPointer` is loaded from `0x98`
//! * `callbacks->isNativeBridgeFunctionPointer` is loaded from `0xa0`

#![allow(non_camel_case_types)]

use std::ffi::{c_char, c_int, c_void};

/// ABI version implemented by this bridge. Version 8 is the highest version
/// understood by Android 16 libnativebridge (`IDENTIFY_NATIVELY_BRIDGED_FUNCTION_POINTERS_VERSION`).
pub const TACHYON_BRIDGE_VERSION: u32 = 8;

/// Highest libnativebridge interface version we accept in `isCompatibleWith`.
pub const MAX_COMPATIBLE_VERSION: u32 = 8;

/// `JNICallType` (C enum int).
pub type JNICallType = c_int;

/// `JNICallType` values from native_bridge.h.
pub const JNI_CALL_TYPE_REGULAR: c_int = 1;
pub const JNI_CALL_TYPE_CRITICAL_NATIVE: c_int = 2;

/// `NativeBridgeSignalHandlerFn` = `bool (*)(int, siginfo_t*, void*)`.
pub type NativeBridgeSignalHandlerFn = Option<unsafe extern "C" fn(c_int, *mut c_void, *mut c_void) -> bool>;

/// Runtime callbacks supplied by ART. `JNIEnv*`, `jmethodID`, `jclass` and
/// `JNINativeMethod*` are kept as opaque pointers; only the pointer shapes
/// matter to the bridge.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct NativeBridgeRuntimeCallbacks {
    pub get_method_shorty:
        Option<unsafe extern "C" fn(env: *mut c_void, mid: *mut c_void) -> *const c_char>,
    pub get_native_method_count:
        Option<unsafe extern "C" fn(env: *mut c_void, clazz: *mut c_void) -> u32>,
    pub get_native_methods: Option<
        unsafe extern "C" fn(
            env: *mut c_void,
            clazz: *mut c_void,
            methods: *mut c_void,
            method_count: u32,
        ) -> u32,
    >,
}

/// `NativeBridgeRuntimeValues` layout. Defined inside `native_bridge.cc` (not
/// the public header) but its field offsets are confirmed by disassembly of
/// `InitializeNativeBridge` in the real Android 16 `libnativebridge.so`:
/// `cpu_abi` at +0x08, `cpu_abi2` at +0x10, `abi_count` at +0x20.
#[repr(C)]
pub struct NativeBridgeRuntimeValues {
    pub os_arch: *const c_char,
    pub cpu_abi: *const c_char,
    pub cpu_abi2: *const c_char,
    pub supported_abis: *const *const c_char,
    pub abi_count: i32,
}

/// Opaque namespace token passed to/from libnativebridge. The real struct is
/// owned by the bridge (see `namespace.rs`).
#[repr(C)]
pub struct NativeBridgeNamespace {
    _private: [u8; 0],
}

/// The v8 NativeBridgeCallbacks table. Field order is load bearing.
#[repr(C)]
pub struct NativeBridgeCallbacks {
    pub version: u32,

    pub initialize: Option<
        unsafe extern "C" fn(
            runtime_cbs: *const NativeBridgeRuntimeCallbacks,
            private_dir: *const c_char,
            instruction_set: *const c_char,
        ) -> bool,
    >,

    pub load_library: Option<unsafe extern "C" fn(libpath: *const c_char, flag: c_int) -> *mut c_void>,

    pub get_trampoline: Option<
        unsafe extern "C" fn(
            handle: *mut c_void,
            name: *const c_char,
            shorty: *const c_char,
            len: u32,
        ) -> *mut c_void,
    >,

    pub is_supported: Option<unsafe extern "C" fn(libpath: *const c_char) -> bool>,

    pub get_app_env:
        Option<unsafe extern "C" fn(instruction_set: *const c_char) -> *const NativeBridgeRuntimeValues>,

    pub is_compatible_with: Option<unsafe extern "C" fn(bridge_version: u32) -> bool>,

    pub get_signal_handler:
        Option<unsafe extern "C" fn(signal: c_int) -> NativeBridgeSignalHandlerFn>,

    pub unload_library: Option<unsafe extern "C" fn(handle: *mut c_void) -> c_int>,

    pub get_error: Option<unsafe extern "C" fn() -> *const c_char>,

    pub is_path_supported: Option<unsafe extern "C" fn(library_path: *const c_char) -> bool>,

    pub init_anonymous_namespace:
        Option<unsafe extern "C" fn(name: *const c_char, ld_library_path: *const c_char) -> bool>,

    pub create_namespace: Option<
        unsafe extern "C" fn(
            name: *const c_char,
            ld_library_path: *const c_char,
            default_library_path: *const c_char,
            ns_type: u64,
            permitted_when_isolated_path: *const c_char,
            parent_ns: *mut NativeBridgeNamespace,
        ) -> *mut NativeBridgeNamespace,
    >,

    pub link_namespaces: Option<
        unsafe extern "C" fn(
            from: *mut NativeBridgeNamespace,
            to: *mut NativeBridgeNamespace,
            shared_libs_sonames: *const c_char,
        ) -> bool,
    >,

    pub load_library_ext: Option<
        unsafe extern "C" fn(
            libpath: *const c_char,
            flag: c_int,
            ns: *mut NativeBridgeNamespace,
        ) -> *mut c_void,
    >,

    pub get_vendor_namespace: Option<unsafe extern "C" fn() -> *mut NativeBridgeNamespace>,

    pub get_exported_namespace:
        Option<unsafe extern "C" fn(name: *const c_char) -> *mut NativeBridgeNamespace>,

    pub pre_zygote_fork: Option<unsafe extern "C" fn()>,

    pub get_trampoline_with_jni_call_type: Option<
        unsafe extern "C" fn(
            handle: *mut c_void,
            name: *const c_char,
            shorty: *const c_char,
            len: u32,
            jni_call_type: c_int,
        ) -> *mut c_void,
    >,

    pub get_trampoline_for_function_pointer: Option<
        unsafe extern "C" fn(
            method: *const c_void,
            shorty: *const c_char,
            len: u32,
            jni_call_type: c_int,
        ) -> *mut c_void,
    >,

    pub is_native_bridge_function_pointer:
        Option<unsafe extern "C" fn(method: *const c_void) -> bool>,
}

// The struct is made of plain integers and function pointers, so sharing a
// static instance across threads is fine.
unsafe impl Sync for NativeBridgeCallbacks {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    #[test]
    fn callbacks_layout_matches_libnativebridge() {
        assert_eq!(size_of::<NativeBridgeCallbacks>(), 168);
        assert_eq!(offset_of!(NativeBridgeCallbacks, version), 0x00);
        assert_eq!(offset_of!(NativeBridgeCallbacks, initialize), 0x08);
        assert_eq!(offset_of!(NativeBridgeCallbacks, load_library), 0x10);
        assert_eq!(offset_of!(NativeBridgeCallbacks, get_trampoline), 0x18);
        assert_eq!(offset_of!(NativeBridgeCallbacks, is_supported), 0x20);
        assert_eq!(offset_of!(NativeBridgeCallbacks, get_app_env), 0x28);
        assert_eq!(offset_of!(NativeBridgeCallbacks, is_compatible_with), 0x30);
        assert_eq!(offset_of!(NativeBridgeCallbacks, get_signal_handler), 0x38);
        assert_eq!(offset_of!(NativeBridgeCallbacks, unload_library), 0x40);
        assert_eq!(offset_of!(NativeBridgeCallbacks, get_error), 0x48);
        assert_eq!(offset_of!(NativeBridgeCallbacks, is_path_supported), 0x50);
        assert_eq!(
            offset_of!(NativeBridgeCallbacks, init_anonymous_namespace),
            0x58
        );
        assert_eq!(offset_of!(NativeBridgeCallbacks, create_namespace), 0x60);
        assert_eq!(offset_of!(NativeBridgeCallbacks, link_namespaces), 0x68);
        assert_eq!(offset_of!(NativeBridgeCallbacks, load_library_ext), 0x70);
        assert_eq!(
            offset_of!(NativeBridgeCallbacks, get_vendor_namespace),
            0x78
        );
        assert_eq!(
            offset_of!(NativeBridgeCallbacks, get_exported_namespace),
            0x80
        );
        assert_eq!(offset_of!(NativeBridgeCallbacks, pre_zygote_fork), 0x88);
        assert_eq!(
            offset_of!(NativeBridgeCallbacks, get_trampoline_with_jni_call_type),
            0x90
        );
        assert_eq!(
            offset_of!(
                NativeBridgeCallbacks,
                get_trampoline_for_function_pointer
            ),
            0x98
        );
        assert_eq!(
            offset_of!(
                NativeBridgeCallbacks,
                is_native_bridge_function_pointer
            ),
            0xa0
        );
    }

    #[test]
    fn runtime_values_layout() {
        assert_eq!(size_of::<NativeBridgeRuntimeValues>(), 40);
        assert_eq!(offset_of!(NativeBridgeRuntimeValues, os_arch), 0x00);
        assert_eq!(offset_of!(NativeBridgeRuntimeValues, cpu_abi), 0x08);
        assert_eq!(offset_of!(NativeBridgeRuntimeValues, cpu_abi2), 0x10);
        assert_eq!(offset_of!(NativeBridgeRuntimeValues, supported_abis), 0x18);
        assert_eq!(offset_of!(NativeBridgeRuntimeValues, abi_count), 0x20);
    }

    #[test]
    fn runtime_callbacks_layout() {
        assert_eq!(size_of::<NativeBridgeRuntimeCallbacks>(), 24);
        assert_eq!(
            offset_of!(NativeBridgeRuntimeCallbacks, get_method_shorty),
            0
        );
        assert_eq!(
            offset_of!(NativeBridgeRuntimeCallbacks, get_native_method_count),
            8
        );
        assert_eq!(
            offset_of!(NativeBridgeRuntimeCallbacks, get_native_methods),
            16
        );
    }
}
