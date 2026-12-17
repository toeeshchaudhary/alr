//! Phase 2 start: present an ALR application window as a Wayland toplevel on the host
//! compositor (`alr window`).
//!
//! This is a real xdg-shell client: wl_compositor + wl_shm + xdg_wm_base, a shared-memory
//! ARGB8888 buffer rendered locally (a minimal "ALR" poster frame), a resizable toplevel
//! with a title, and a configure/ack_configure handshake. It is the presentation seam that
//! an Android Surface will be bridged into in the next step.

use serde::Serialize;
use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, OwnedFd};
use std::time::{Duration, Instant};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_shm::WlShm;
use wayland_client::protocol::wl_keyboard::{self, KeyState, WlKeyboard};
use wayland_client::protocol::wl_seat::{Capability, Event as SeatEvent, WlSeat};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::xdg::shell::client::xdg_surface::XdgSurface;
use wayland_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};

pub struct WindowOptions {
    pub title: String,
    pub width: i32,
    pub height: i32,
    pub seconds: f32,
}

#[derive(Serialize, Debug, Clone)]
pub struct WindowReport {
    pub ok: bool,
    pub display: String,
    pub title: String,
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub configured: bool,
    pub frames_committed: u32,
    pub duration_ms: u64,
    pub mode: String,
    pub compositor: bool,
    pub shm: bool,
    pub xdg_wm_base: bool,
    pub seat: bool,
    pub keyboard_bound: bool,
    pub keys_received: u32,
    pub last_key: Option<u32>,
    pub resize_configured: Option<[i32; 2]>,
}

#[derive(Default)]
struct State {
    compositor: Option<WlCompositor>,
    shm: Option<WlShm>,
    wm_base: Option<XdgWmBase>,
    seat: Option<WlSeat>,
    keyboard: Option<WlKeyboard>,
    configured: bool,
    close_requested: bool,
    keys_received: u32,
    last_key: Option<u32>,
    pending_size: Option<(i32, i32)>,
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _state: &mut Self,
        _proxy: &WlRegistry,
        _event: <WlRegistry as wayland_client::Proxy>::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlCompositor, ()> for State {
    fn event(
        _state: &mut Self,
        _proxy: &WlCompositor,
        _event: <WlCompositor as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<WlSurface, ()> for State {
    fn event(
        _state: &mut Self,
        _proxy: &WlSurface,
        _event: <WlSurface as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<WlShm, ()> for State {
    fn event(
        _state: &mut Self,
        _proxy: &WlShm,
        _event: <WlShm as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<WlShmPool, ()> for State {
    fn event(
        _state: &mut Self,
        _proxy: &WlShmPool,
        _event: <WlShmPool as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<WlBuffer, ()> for State {
    fn event(
        _state: &mut Self,
        _proxy: &WlBuffer,
        _event: <WlBuffer as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<XdgWmBase, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &XdgWmBase,
        event: <XdgWmBase as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            xdg_wm_base::Event::Ping { serial } => proxy.pong(serial),
            _ => {}
        }
        let _ = state;
    }
}
impl Dispatch<XdgSurface, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &XdgSurface,
        event: <XdgSurface as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wayland_protocols::xdg::shell::client::xdg_surface::Event::Configure { serial } => {
                proxy.ack_configure(serial);
                state.configured = true;
            }
            _ => {}
        }
    }
}
impl Dispatch<WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &WlSeat,
        event: <WlSeat as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let SeatEvent::Capabilities { capabilities } = event {
            if let WEnum::Value(caps) = capabilities {
                if caps.contains(Capability::Keyboard) && state.keyboard.is_none() {
                    state.keyboard = Some(proxy.get_keyboard(qh, ()));
                }
            }
        }
    }
}

impl Dispatch<WlKeyboard, ()> for State {
    fn event(
        state: &mut Self,
        _proxy: &WlKeyboard,
        event: <WlKeyboard as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Key { key, state: ks, .. } => {
                if ks == WEnum::Value(KeyState::Pressed) {
                    state.keys_received += 1;
                    state.last_key = Some(key);
                    // Escape or q closes the ALR window
                    if key == 1 || key == 16 {
                        state.close_requested = true;
                    }
                }
            }
            wl_keyboard::Event::Keymap { .. } => {}
            wl_keyboard::Event::Enter { .. }
            | wl_keyboard::Event::Leave { .. }
            | wl_keyboard::Event::Modifiers { .. }
            | wl_keyboard::Event::RepeatInfo { .. } => {}
            _ => {}
        }
    }
}

impl Dispatch<XdgToplevel, ()> for State {
    fn event(
        state: &mut Self,
        _proxy: &XdgToplevel,
        event: <XdgToplevel as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wayland_protocols::xdg::shell::client::xdg_toplevel::Event::Close => {
                state.close_requested = true;
            }
            wayland_protocols::xdg::shell::client::xdg_toplevel::Event::Configure {
                width,
                height,
                ..
            } => {
                if width > 0 && height > 0 {
                    state.pending_size = Some((width, height));
                }
            }
            _ => {}
        }
    }
}

// 5x7 bitmap glyphs for A, L, R (enough for the ALR wordmark).
fn glyph(c: char) -> [u8; 7] {
    match c {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        _ => [0; 7],
    }
}

fn put_px(buf: &mut [u8], stride: usize, w: i32, h: i32, x: i32, y: i32, rgba: [u8; 4]) {
    if x < 0 || y < 0 || x >= w || y >= h {
        return;
    }
    let off = y as usize * stride + x as usize * 4;
    // wl_shm ARGB8888 is little-endian B,G,R,A in memory
    buf[off] = rgba[2];
    buf[off + 1] = rgba[1];
    buf[off + 2] = rgba[0];
    buf[off + 3] = rgba[3];
}

fn fill_rect(buf: &mut [u8], stride: usize, w: i32, h: i32, x0: i32, y0: i32, x1: i32, y1: i32, c: [u8; 4]) {
    for y in y0..y1 {
        for x in x0..x1 {
            put_px(buf, stride, w, h, x, y, c);
        }
    }
}

fn render_frame(buf: &mut [u8], w: i32, h: i32, title: &str) {
    let stride = (w * 4) as usize;
    // background: near-black poster
    fill_rect(buf, stride, w, h, 0, 0, w, h, [0x10, 0x10, 0x14, 0xff]);
    // thin top rule
    fill_rect(buf, stride, w, h, 0, 0, w, 3, [0xe8, 0xe8, 0xe8, 0xff]);
    // grid dots (wayfinding motif)
    for y in (24..h - 24).step_by(24) {
        for x in (24..w - 24).step_by(24) {
            put_px(buf, stride, w, h, x, y, [0x38, 0x38, 0x44, 0xff]);
        }
    }
    // wordmark ALR rendered with 5x7 glyphs, scaled
    let scale = ((h / 7) / 9).clamp(2, 14);
    let text = "ALR";
    let glyph_w = 5 * scale;
    let gap = scale * 2;
    let total_w = glyph_w * text.len() as i32 + gap * (text.len() as i32 - 1);
    let start_x = (w - total_w) / 2;
    let start_y = (h - 7 * scale) / 2 - scale;
    for (gi, ch) in text.chars().enumerate() {
        let g = glyph(ch);
        let gx = start_x + gi as i32 * (glyph_w + gap);
        for (row, bits) in g.iter().enumerate() {
            for col in 0..5 {
                if bits & (1 << (4 - col)) != 0 {
                    fill_rect(
                        buf,
                        stride,
                        w,
                        h,
                        gx + col * scale,
                        start_y + row as i32 * scale,
                        gx + (col + 1) * scale,
                        start_y + (row as i32 + 1) * scale,
                        [0xf2, 0xf2, 0xf2, 0xff],
                    );
                }
            }
        }
    }
    // accent bar under the wordmark (transit line motif)
    let bar_y = start_y + 7 * scale + scale * 2;
    let bar_h = scale.max(2);
    fill_rect(buf, stride, w, h, start_x, bar_y, start_x + total_w, bar_y + bar_h, [0xff, 0x4d, 0x00, 0xff]);
    // footer text: title (drawn as small dot-matrix? keep a simple status strip)
    for i in 0..title.chars().count().min(64) as i32 {
        fill_rect(buf, stride, w, h, start_x + i * (scale + 2), bar_y + bar_h + scale, start_x + i * (scale + 2) + scale / 2, bar_y + bar_h + scale + 2, [0x9a, 0x9a, 0xa6, 0xff]);
    }
}

fn create_shm_file(size: usize) -> Result<File, String> {
    let path = format!("/dev/shm/alr-wayland-{}-{}", std::process::id(), size);
    let f = File::options()
        .create(true)
        .truncate(true)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|e| format!("create shm file {path}: {e}"))?;
    let _ = std::fs::remove_file(&path);
    f.set_len(size as u64).map_err(|e| format!("ftruncate shm: {e}"))?;
    Ok(f)
}

/// Open an xdg-shell toplevel titled `opts.title`, present a rendered frame for
/// `opts.seconds`, then close. Returns what happened for logs/tests.
pub fn show_window(opts: &WindowOptions) -> Result<WindowReport, String> {
    let t0 = Instant::now();
    let conn = Connection::connect_to_env().map_err(|e| {
        format!("Wayland connect failed ({e}); is WAYLAND_DISPLAY set and a compositor running?")
    })?;
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
    let (globals, mut event_queue) = registry_queue_init::<State>(&conn).map_err(|e| format!("registry init: {e}"))?;
    let qh = event_queue.handle();
    let state = State::default();
    let mut state = {
        // bind globals using a temporary event queue roundtrip through the queue handle
        let mut state = state;
        // Use a closure-less approach: bind after assigning registry state.
        // Bind from globals (globals are read-only).
        let compositor: WlCompositor = globals
            .bind(&qh, 1..=4, ())
            .map_err(|e| format!("no wl_compositor: {e}"))?;
        let shm: WlShm = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("no wl_shm: {e}"))?;
        let wm_base: XdgWmBase = globals
            .bind(&qh, 1..=6, ())
            .map_err(|e| format!("no xdg_wm_base: {e}"))?;
        state.compositor = Some(compositor);
        state.shm = Some(shm);
        state.wm_base = Some(wm_base);
        state.seat = globals.bind::<WlSeat, _, _>(&qh, 1..=7, ()).ok();
        state
    };

    let compositor = state.compositor.clone().unwrap();
    let shm = state.shm.clone().unwrap();
    let surface: WlSurface = compositor.create_surface(&qh, ());
    let xdg_surface: XdgSurface = state
        .wm_base
        .clone()
        .unwrap()
        .get_xdg_surface(&surface, &qh, ());
    let toplevel: XdgToplevel = xdg_surface.get_toplevel(&qh, ());
    toplevel.set_title(opts.title.clone());
    toplevel.set_app_id("alr".into());
    surface.commit();

    // wait for the first configure event
    event_queue
        .roundtrip(&mut state)
        .map_err(|e| format!("initial roundtrip: {e}"))?;

    let mut w = opts.width.max(160);
    let mut h = opts.height.max(120);
    let mut resize_configured: Option<[i32; 2]> = None;

    // Build a shm file + pool + buffer + rendered frame for the current size.
    let make_frame = |w: i32, h: i32, title: &str| -> Result<(File, WlShmPool, WlBuffer), String> {
        let stride = w * 4;
        let size = (stride * h) as usize;
        let mut buf = vec![0u8; size];
        render_frame(&mut buf, w, h, title);
        let mut file = create_shm_file(size)?;
        file.write_all(&buf).map_err(|e| format!("write shm: {e}"))?;
        let fd: OwnedFd = file.try_clone().map_err(|e| format!("dup shm fd: {e}"))?.into();
        let pool: WlShmPool = shm.create_pool(fd.as_fd(), size as i32, &qh, ());
        let buffer: WlBuffer = pool.create_buffer(
            0,
            w,
            h,
            stride,
            wayland_client::protocol::wl_shm::Format::Argb8888,
            &qh,
            (),
        );
        Ok((file, pool, buffer))
    };

    let (mut file, mut pool, mut wl_buffer) = make_frame(w, h, &opts.title)?;
    let mut shown_size: Option<(i32, i32)> = None;
    let mut frames = 0u32;
    let deadline = Instant::now() + Duration::from_secs_f32(opts.seconds.max(0.2));
    while Instant::now() < deadline && !state.close_requested {
        event_queue
            .dispatch_pending(&mut state)
            .map_err(|e| format!("dispatch: {e}"))?;
        if let Some((nw, nh)) = state.pending_size.take() {
            if (nw, nh) != (w, h) {
                wl_buffer.destroy();
                pool.destroy();
                w = nw.max(160);
                h = nh.max(120);
                let new = make_frame(w, h, &opts.title)?;
                file = new.0;
                pool = new.1;
                wl_buffer = new.2;
                resize_configured = Some([w, h]);
            }
        }
        if state.configured && shown_size != Some((w, h)) {
            surface.attach(Some(&wl_buffer), 0, 0);
            surface.damage(0, 0, w, h);
            surface.commit();
            frames += 1;
            shown_size = Some((w, h));
        }
        std::thread::sleep(Duration::from_millis(16));
        event_queue.flush().map_err(|e| format!("flush: {e}"))?;
    }

    let configured = state.configured;
    let stride = w * 4;
    toplevel.destroy();
    xdg_surface.destroy();
    surface.destroy();
    wl_buffer.destroy();
    pool.destroy();
    drop(file);
    let _ = event_queue.roundtrip(&mut state);
    let _ = event_queue.flush();

    Ok(WindowReport {
        ok: configured && frames > 0,
        display,
        title: opts.title.clone(),
        width: w,
        height: h,
        stride,
        configured,
        frames_committed: frames,
        duration_ms: t0.elapsed().as_millis() as u64,
        mode: "xdg-shell toplevel with wl_shm ARGB8888 buffer (rendered locally)".into(),
        compositor: state.compositor.is_some(),
        shm: state.shm.is_some(),
        xdg_wm_base: state.wm_base.is_some(),
        seat: state.seat.is_some(),
        keyboard_bound: state.keyboard.is_some(),
        keys_received: state.keys_received,
        last_key: state.last_key,
        resize_configured,
    })
}
