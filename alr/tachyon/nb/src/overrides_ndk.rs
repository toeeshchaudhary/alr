//! NDK functions that take callbacks. The host library must get a host-callable thunk, never the
//! guest address. Most take plain function pointers and are listed in `lookup` with the argument
//! positions of the callbacks; the rest pass them in structures and have a wrapper each.
//!
//! Thunks are cached per guest address, so an `unregister` call passes the same pointer its
//! `register` call did.

use crate::overrides_cb::{host_sym, thunk_for};
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CString};
use std::sync::Mutex;

type Raw = unsafe extern "C" fn(u64, u64, u64, u64, u64, u64) -> u64;

/// Address of the host's `name`, or 0. The guest may have opened the library privately, so look in
/// the NDK libraries themselves when the global scope does not have it.
fn resolve(name: &'static str) -> usize {
    static FOUND: Mutex<Option<HashMap<&'static str, usize>>> = Mutex::new(None);
    let _hold = tachyon_core::hold::Hold::new();
    let mut g = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    let found = g.get_or_insert_with(HashMap::new);
    if let Some(&p) = found.get(name) {
        return p;
    }
    extern "C" {
        fn dlopen(name: *const c_char, flags: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    let mut p = host_sym(name);
    if p == 0 {
        let sym = CString::new(name).unwrap_or_default();
        for lib in [c"libaaudio.so", c"libandroid.so", c"libmediandk.so", c"libbinder_ndk.so", c"libEGL.so", c"libGLESv2.so", c"libz.so", c"libOpenSLES.so"] {
            let h = unsafe { dlopen(lib.as_ptr(), 2 /* RTLD_NOW */) };
            if !h.is_null() {
                p = unsafe { dlsym(h, sym.as_ptr()) } as usize;
                if p != 0 {
                    break;
                }
            }
        }
    }
    found.insert(name, p);
    p
}

/// Call the host function `name` with thunks in place of the arguments at `callbacks`.
fn forward(name: &'static str, callbacks: &[usize], mut a: [u64; 6]) -> u64 {
    let f = resolve(name);
    if f == 0 {
        crate::trace(&format!("[ndk] {name}: no host function"));
        return 0;
    }
    for &i in callbacks {
        a[i] = thunk_for(a[i], name);
    }
    let f: Raw = unsafe { std::mem::transmute(f) };
    unsafe { f(a[0], a[1], a[2], a[3], a[4], a[5]) }
}

macro_rules! ndk_callbacks {
    ($wanted:expr; $($name:literal => [$($i:literal),+];)+) => {
        match $wanted {
            // A function this platform lacks must stay missing: apps probe with dlsym.
            $($name if cfg!(not(target_os = "android")) || resolve($name) != 0 => {
                extern "C" fn wrapper(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64) -> u64 {
                    forward($name, &[$($i),+], [a, b, c, d, e, f])
                }
                Some(wrapper as *const () as usize)
            })+
            _ => None,
        }
    };
}

/// `AImageReader_ImageListener` / `AImageReader_BufferRemovedListener`.
#[repr(C)]
struct Listener {
    context: *mut c_void,
    callback: u64,
}

fn set_listener(name: &'static str, reader: u64, listener: *const Listener) -> u64 {
    if listener.is_null() {
        return forward(name, &[], [reader, 0, 0, 0, 0, 0]);
    }
    let l = unsafe { &*listener };
    // The host copies the structure.
    let host = Listener { context: l.context, callback: thunk_for(l.callback, name) };
    forward(name, &[], [reader, &host as *const Listener as u64, 0, 0, 0, 0])
}

extern "C" fn image_listener(reader: u64, listener: *const Listener) -> u64 {
    set_listener("AImageReader_setImageListener", reader, listener)
}

extern "C" fn buffer_removed_listener(reader: u64, listener: *const Listener) -> u64 {
    set_listener("AImageReader_setBufferRemovedListener", reader, listener)
}

/// `AMediaCodecOnAsyncNotifyCallback`: passed by value, which is a pointer to a copy in AAPCS64
/// and the bytes themselves on the stack in SysV.
#[repr(C)]
#[derive(Clone, Copy)]
struct CodecCallbacks([u64; 4]);

extern "C" fn codec_async_callback(codec: u64, callbacks: *const CodecCallbacks, user: u64) -> i32 {
    let f = resolve("AMediaCodec_setAsyncNotifyCallback");
    if f == 0 {
        return -10000; // AMEDIA_ERROR_UNKNOWN
    }
    let f: unsafe extern "C" fn(u64, CodecCallbacks, u64) -> i32 = unsafe { std::mem::transmute(f) };
    let guest = unsafe { *callbacks };
    unsafe { f(codec, CodecCallbacks(guest.0.map(|p| thunk_for(p, "AMediaCodec callback"))), user) }
}

/// OpenSL ES takes its callbacks through tables of functions, which nothing here sees: the library makes them
/// callable itself, with the function it is given before the first of its objects exists.
extern "C" fn create_sound_engine(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64) -> u64 {
    extern "C" fn callable(f: u64) -> u64 {
        if crate::is_guest_code(f) { thunk_for(f, "OpenSL ES callback") } else { f }
    }
    let hook = resolve("alr_sl_callable") as *mut extern "C" fn(u64) -> u64;
    if !hook.is_null() {
        unsafe { hook.write(callable) };
    }
    forward("slCreateEngine", &[], [a, b, c, d, e, f])
}

/// The host's `z_stream`, whose layout is the guest's: an app may bring its own allocator. zlib replaces a missing one
/// with its own, and either may still be there when the stream is set up again, so only guest code gets a thunk.
fn zlib_init(name: &'static str, strm: u64, args: [u64; 7]) -> i32 {
    let f = resolve(name);
    if f == 0 {
        return -6; // Z_VERSION_ERROR
    }
    if strm != 0 {
        for at in [64, 72] {
            let hook = unsafe { &mut *((strm + at) as *mut u64) };
            if crate::is_guest_code(*hook) {
                *hook = thunk_for(*hook, "zlib allocator");
            }
        }
    }
    let f: unsafe extern "C" fn(u64, u64, u64, u64, u64, u64, u64, u64) -> i32 = unsafe { std::mem::transmute(f) };
    unsafe { f(strm, args[0], args[1], args[2], args[3], args[4], args[5], args[6]) }
}

macro_rules! zlib_inits {
    ($wanted:expr; $($name:literal)+) => {
        match $wanted {
            $($name if cfg!(not(target_os = "android")) || resolve($name) != 0 => {
                extern "C" fn wrapper(s: u64, a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64) -> i32 {
                    zlib_init($name, s, [a, b, c, d, e, f, g])
                }
                Some(wrapper as *const () as usize)
            })+
            _ => None,
        }
    };
}

pub fn lookup(name: &str) -> Option<u64> {
    if let Some(f) = zlib_inits! { name; "inflateInit_" "inflateInit2_" "inflateBackInit_" "deflateInit_" "deflateInit2_" } {
        return Some(f as u64);
    }
    let f = match name {
        "AImageReader_setImageListener" => Some(image_listener as *const () as usize),
        "AImageReader_setBufferRemovedListener" => Some(buffer_removed_listener as *const () as usize),
        "AMediaCodec_setAsyncNotifyCallback" => Some(codec_async_callback as *const () as usize),
        "slCreateEngine" if cfg!(not(target_os = "android")) || resolve("slCreateEngine") != 0 => Some(create_sound_engine as *const () as usize),
        _ => ndk_callbacks! { name;
            "inflateBack" => [1, 3];
            "AAudioStreamBuilder_setDataCallback" => [1];
            "AAudioStreamBuilder_setErrorCallback" => [1];
            "AAudioStreamBuilder_setPresentationEndCallback" => [1];
            "AChoreographer_postFrameCallback" => [1];
            "AChoreographer_postFrameCallback64" => [1];
            "AChoreographer_postFrameCallbackDelayed" => [1];
            "AChoreographer_postFrameCallbackDelayed64" => [1];
            "AChoreographer_postVsyncCallback" => [1];
            "AChoreographer_registerRefreshRateCallback" => [1];
            "AChoreographer_unregisterRefreshRateCallback" => [1];
            "ALooper_addFd" => [4];
            "AInputQueue_attachLooper" => [3];
            "ASensorManager_createEventQueue" => [3];
            "ASurfaceTransaction_setOnComplete" => [2];
            "ASurfaceTransaction_setOnCommit" => [2];
            "ASurfaceTransaction_setBufferWithRelease" => [5];
            "AThermal_registerThermalStatusListener" => [1];
            "AThermal_unregisterThermalStatusListener" => [1];
            "AIBinder_Class_define" => [1, 2, 3];
            "AIBinder_DeathRecipient_new" => [0];
            "AIBinder_DeathRecipient_setOnUnlinked" => [1];
            "__android_log_set_logger" => [0];
            "__android_log_set_aborter" => [0];
            "eglSetBlobCacheFuncsANDROID" => [1, 2];
            "eglDebugMessageControlKHR" => [0];
            "glDebugMessageCallback" => [0];
            "glDebugMessageCallbackKHR" => [0];
        },
    };
    f.map(|p| p as u64)
}
