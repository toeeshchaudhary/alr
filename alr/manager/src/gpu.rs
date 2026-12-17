//! Phase 3 probes: host GPU (EGL + GLES2) and audio (PipeWire) capability checks.
//!
//! The GPU probe loads the host EGL/GLES driver with dlopen, creates a surfaceless EGL
//! display (Mesa `EGL_PLATFORM_SURFACELESS_MESA`), a 16x16 pbuffer GLES2 context, clears to
//! a known colour and reads the pixel back to prove a real accelerated/software GL context
//! works end-to-end. Phase 3 graphics fixtures will build on the same seam.

use serde::Serialize;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_uint, c_void};

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}
const RTLD_NOW: c_int = 2;
const RTLD_GLOBAL: c_int = 0x100;

fn load_lib(name: &str) -> Result<*mut c_void, String> {
    let c = CString::new(name).unwrap();
    let h = unsafe { dlopen(c.as_ptr(), RTLD_NOW | RTLD_GLOBAL) };
    if h.is_null() {
        let e = unsafe {
            let p = dlerror();
            if p.is_null() { "dlopen failed".into() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
        };
        Err(format!("{name}: {e}"))
    } else {
        Ok(h)
    }
}

unsafe fn sym(handle: *mut c_void, name: &str) -> Result<*mut c_void, String> {
    let c = CString::new(name).unwrap();
    let p = dlsym(handle, c.as_ptr());
    if p.is_null() {
        Err(format!("symbol {name} not found"))
    } else {
        Ok(p)
    }
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct GpuReport {
    pub ok: bool,
    pub egl_initialized: bool,
    pub api: String,
    pub egl_vendor: Option<String>,
    pub egl_version: Option<String>,
    pub gl_vendor: Option<String>,
    pub gl_renderer: Option<String>,
    pub gl_version: Option<String>,
    pub glsl_version: Option<String>,
    pub clear_pixel: Option<[u8; 4]>,
    pub clear_expected: [u8; 4],
    pub clear_ok: bool,
    pub gl_error: u32,
    pub error: Option<String>,
}

const EGL_PLATFORM_SURFACELESS_MESA: u32 = 0x31DD;
const EGL_NONE: i32 = 0x3038;
const EGL_SURFACE_TYPE: i32 = 0x3033;
const EGL_PBUFFER_BIT: i32 = 0x0001;
const EGL_RENDERABLE_TYPE: i32 = 0x3040;
const EGL_OPENGL_ES2_BIT: i32 = 0x0004;
const EGL_RED_SIZE: i32 = 0x3024;
const EGL_GREEN_SIZE: i32 = 0x3023;
const EGL_BLUE_SIZE: i32 = 0x3022;
const EGL_ALPHA_SIZE: i32 = 0x3021;
const EGL_WIDTH: i32 = 0x3057;
const EGL_HEIGHT: i32 = 0x3056;
const EGL_CONTEXT_CLIENT_VERSION: i32 = 0x3098;
const EGL_OPENGL_ES_API: u32 = 0x30A0;

const GL_VENDOR: u32 = 0x1F00;
const GL_RENDERER: u32 = 0x1F01;
const GL_VERSION: u32 = 0x1F02;
const GL_SHADING_LANGUAGE_VERSION: u32 = 0x8B8C;
const GL_COLOR_BUFFER_BIT: u32 = 0x4000;
const GL_RGBA: u32 = 0x1908;
const GL_UNSIGNED_BYTE: u32 = 0x1401;

fn str_from_gl(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned())
    }
}

pub fn gpu_probe() -> GpuReport {
    let mut rep = GpuReport::default();
    let egl = match load_lib("libEGL.so.1").or_else(|_| load_lib("libEGL.so")) {
        Ok(h) => h,
        Err(e) => {
            rep.error = Some(e);
            return rep;
        }
    };
    let gles = match load_lib("libGLESv2.so.2").or_else(|_| load_lib("libGLESv2.so")) {
        Ok(h) => h,
        Err(e) => {
            rep.error = Some(e);
            return rep;
        }
    };
    unsafe {
        type EglGetPlatformDisplay = extern "C" fn(u32, *mut c_void, *const i32) -> *mut c_void;
        type EglGetDisplay = extern "C" fn(*mut c_void) -> *mut c_void;
        let get_display: *mut c_void = sym(egl, "eglGetPlatformDisplay").unwrap_or(std::ptr::null_mut());
        let get_display_legacy: *mut c_void = sym(egl, "eglGetDisplay").unwrap_or(std::ptr::null_mut());
        let dpy = if !get_display.is_null() {
            let f: EglGetPlatformDisplay = std::mem::transmute(get_display);
            f(EGL_PLATFORM_SURFACELESS_MESA, std::ptr::null_mut(), std::ptr::null())
        } else if !get_display_legacy.is_null() {
            let f: EglGetDisplay = std::mem::transmute(get_display_legacy);
            f(std::ptr::null_mut())
        } else {
            rep.error = Some("no egl display function".into());
            return rep;
        };
        if dpy.is_null() {
            rep.error = Some("eglGetDisplay returned EGL_NO_DISPLAY".into());
            return rep;
        }
        let init: extern "C" fn(*mut c_void, *mut i32, *mut i32) -> c_uint =
            std::mem::transmute(sym(egl, "eglInitialize").unwrap());
        let (mut maj, mut min) = (0i32, 0i32);
        if init(dpy, &mut maj, &mut min) == 0 {
            rep.error = Some("eglInitialize failed".into());
            return rep;
        }
        rep.egl_initialized = true;
        let query_string: extern "C" fn(*mut c_void, i32) -> *const c_char =
            std::mem::transmute(sym(egl, "eglQueryString").unwrap());
        rep.egl_vendor = str_from_gl(query_string(dpy, 0x3053)); // EGL_VENDOR
        rep.egl_version = str_from_gl(query_string(dpy, 0x3054)); // EGL_VERSION

        let bind_api: extern "C" fn(c_uint) -> c_uint =
            std::mem::transmute(sym(egl, "eglBindAPI").unwrap());
        bind_api(EGL_OPENGL_ES_API);

        let choose_config: extern "C" fn(*mut c_void, *const i32, *mut *mut c_void, i32, *mut i32) -> c_uint =
            std::mem::transmute(sym(egl, "eglChooseConfig").unwrap());
        let cfg_attribs: [i32; 19] = [
            EGL_SURFACE_TYPE, EGL_PBUFFER_BIT,
            EGL_RENDERABLE_TYPE, EGL_OPENGL_ES2_BIT,
            EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8, EGL_ALPHA_SIZE, 8,
            EGL_NONE,
            EGL_NONE, EGL_NONE, EGL_NONE, EGL_NONE, EGL_NONE, EGL_NONE,
        ];
        let mut cfg: *mut c_void = std::ptr::null_mut();
        let mut ncfg = 0i32;
        if choose_config(dpy, cfg_attribs.as_ptr(), &mut cfg, 1, &mut ncfg) == 0 || ncfg < 1 {
            rep.error = Some("eglChooseConfig failed".into());
            return rep;
        }

        let create_pbuffer: extern "C" fn(*mut c_void, *mut c_void, *const i32) -> *mut c_void =
            std::mem::transmute(sym(egl, "eglCreatePbufferSurface").unwrap());
        let pb_attribs: [i32; 5] = [EGL_WIDTH, 16, EGL_HEIGHT, 16, EGL_NONE];
        let surf = create_pbuffer(dpy, cfg, pb_attribs.as_ptr());
        if surf.is_null() {
            rep.error = Some("eglCreatePbufferSurface failed".into());
            return rep;
        }

        let create_ctx: extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *const i32) -> *mut c_void =
            std::mem::transmute(sym(egl, "eglCreateContext").unwrap());
        let ctx_attribs: [i32; 3] = [EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE];
        let ctx = create_ctx(dpy, cfg, std::ptr::null_mut(), ctx_attribs.as_ptr());
        if ctx.is_null() {
            rep.error = Some("eglCreateContext failed".into());
            return rep;
        }
        let make_current: extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> c_uint =
            std::mem::transmute(sym(egl, "eglMakeCurrent").unwrap());
        if make_current(dpy, surf, surf, ctx) == 0 {
            rep.error = Some("eglMakeCurrent failed".into());
            return rep;
        }
        rep.api = "OpenGL ES 2.0 (surfaceless EGL pbuffer)".into();

        let gl_get_string: extern "C" fn(u32) -> *const c_char =
            std::mem::transmute(sym(gles, "glGetString").unwrap());
        rep.gl_vendor = str_from_gl(gl_get_string(GL_VENDOR));
        rep.gl_renderer = str_from_gl(gl_get_string(GL_RENDERER));
        rep.gl_version = str_from_gl(gl_get_string(GL_VERSION));
        rep.glsl_version = str_from_gl(gl_get_string(GL_SHADING_LANGUAGE_VERSION));

        let gl_viewport: extern "C" fn(i32, i32, i32, i32) = std::mem::transmute(sym(gles, "glViewport").unwrap());
        let gl_clear_color: extern "C" fn(f32, f32, f32, f32) = std::mem::transmute(sym(gles, "glClearColor").unwrap());
        let gl_clear: extern "C" fn(u32) = std::mem::transmute(sym(gles, "glClear").unwrap());
        let gl_finish: extern "C" fn() = std::mem::transmute(sym(gles, "glFinish").unwrap());
        let gl_get_error: extern "C" fn() -> u32 = std::mem::transmute(sym(gles, "glGetError").unwrap());
        let gl_read_pixels: extern "C" fn(i32, i32, i32, i32, u32, u32, *mut c_void) =
            std::mem::transmute(sym(gles, "glReadPixels").unwrap());
        gl_viewport(0, 0, 16, 16);
        gl_clear_color(0.25, 0.5, 0.75, 1.0);
        gl_clear(GL_COLOR_BUFFER_BIT);
        gl_finish();
        rep.gl_error = gl_get_error();
        let mut px = [0u8; 4];
        gl_read_pixels(0, 0, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE, px.as_mut_ptr() as *mut c_void);
        rep.clear_pixel = Some(px);
        // expected: 0.25*255=64, 0.5*255=128, 0.75*255=191, 255 (allow small rounding)
        rep.clear_expected = [64, 128, 191, 255];
        let close = |a: u8, b: u8| (a as i32 - b as i32).abs() <= 8;
        rep.clear_ok = rep.gl_error == 0
            && close(px[0], 64)
            && close(px[1], 128)
            && close(px[2], 191)
            && px[3] >= 247;
        rep.ok = rep.egl_initialized && rep.gl_renderer.is_some() && rep.clear_ok;
    }
    rep
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct AudioReport {
    pub ok: bool,
    pub pipewire_socket: Option<String>,
    pub pipewire_running: bool,
    pub pw_cli: bool,
    pub pw_cat: bool,
    pub wpctl: bool,
    pub server_info: Option<String>,
    pub default_sink: Option<String>,
    pub error: Option<String>,
}

fn which(bin: &str) -> bool {
    std::env::var("PATH")
        .map(|p| p.split(':').any(|d| std::path::Path::new(d).join(bin).exists()))
        .unwrap_or(false)
}

pub fn audio_probe() -> AudioReport {
    let mut rep = AudioReport::default();
    rep.pw_cli = which("pw-cli");
    rep.pw_cat = which("pw-cat");
    rep.wpctl = which("wpctl");
    let sock = std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .map(|d| format!("{d}/pipewire-0"));
    rep.pipewire_running = sock.as_ref().map(|p| std::path::Path::new(p).exists()).unwrap_or(false);
    rep.pipewire_socket = sock;
    if !rep.pipewire_running {
        rep.error = Some("PipeWire socket not found ($XDG_RUNTIME_DIR/pipewire-0)".into());
        return rep;
    }
    if rep.pw_cli {
        if let Ok(out) = std::process::Command::new("pw-cli").args(["info", "0"]).output() {
            let txt = String::from_utf8_lossy(&out.stdout);
            let info: Vec<&str> = txt
                .lines()
                .filter(|l| {
                    let t = l.trim();
                    t.starts_with("name:") || t.starts_with("version:") || t.starts_with("core.name")
                })
                .take(6)
                .collect();
            if !info.is_empty() {
                rep.server_info = Some(info.join(" | "));
            }
        }
    }
    if rep.wpctl {
        if let Ok(out) = std::process::Command::new("wpctl").args(["status"]).output() {
            let txt = String::from_utf8_lossy(&out.stdout);
            let mut in_sinks = false;
            for l in txt.lines() {
                if l.contains("Audio/Sink") || l.contains("Sinks:") {
                    in_sinks = true;
                    continue;
                }
                if in_sinks {
                    let t = l.trim();
                    if t.is_empty() { break; }
                    if t.contains("*. ") || t.starts_with('*') || l.contains('*') {
                        rep.default_sink = Some(t.to_string());
                        break;
                    }
                }
            }
        }
    }
    rep.ok = rep.pipewire_running && (rep.pw_cli || rep.wpctl);
    rep
}
