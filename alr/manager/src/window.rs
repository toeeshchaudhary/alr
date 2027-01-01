//! Phase 2 start: present an ALR application window as a Wayland toplevel on the host
//! compositor (`alr window`).
//!
//! This is a real xdg-shell client: wl_compositor + wl_shm + xdg_wm_base, a shared-memory
//! ARGB8888 buffer rendered locally (a minimal "ALR" poster frame), a resizable toplevel
//! with a title, and a configure/ack_configure handshake. It is the presentation seam that
//! an Android Surface will be bridged into in the next step.

use serde::Serialize;
use std::ffi::CString;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_pointer::{self, ButtonState, WlPointer};
use wayland_client::Proxy;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_shm::WlShm;
use wayland_client::protocol::wl_keyboard::{self, KeyState, WlKeyboard};
use wayland_client::protocol::wl_seat::{Capability, Event as SeatEvent, WlSeat};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::presentation_time::client::{
    wp_presentation::{self, WpPresentation},
    wp_presentation_feedback::{self, WpPresentationFeedback},
};
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{self, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::{self, WpCursorShapeManagerV1},
};
use wayland_protocols::wp::pointer_constraints::zv1::client::{
    zwp_locked_pointer_v1::{self, ZwpLockedPointerV1},
    zwp_pointer_constraints_v1::{self, Lifetime, ZwpPointerConstraintsV1},
};
use wayland_protocols::wp::relative_pointer::zv1::client::{
    zwp_relative_pointer_manager_v1::{self, ZwpRelativePointerManagerV1},
    zwp_relative_pointer_v1::{self, ZwpRelativePointerV1},
};
use wayland_client::protocol::{wl_region::{self, WlRegion}, wl_subcompositor::{self, WlSubcompositor}, wl_subsurface::{self, WlSubsurface}};
use crate::loader::{Loader, OPENING};
use crate::controls::{gamepad::Gamepad, Controls};
use wayland_protocols::xdg::shell::client::xdg_surface::XdgSurface;
use wayland_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};

#[derive(Debug, Clone)]
pub enum DrawOp {
    Fill(u32),
    Rect(i32, i32, i32, i32, u32),
    Text(String, i32, i32, u32),
}

pub struct WindowOptions {
    pub title: String,
    pub width: i32,
    pub height: i32,
    pub seconds: f32,
    pub draw_ops: Vec<DrawOp>,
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
    pub frames_presented: Option<u64>,
    pub frames_discarded: Option<u64>,
    pub presented_fps: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presented_interval_samples: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presented_p50_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presented_p95_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presented_p99_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presented_max_interval_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presented_hitches_over_20ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presented_hitches_over_33ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presented_pending_feedback: Option<u64>,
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
    pub draw_ops: usize,
}

#[derive(Default)]
struct State {
    /// What the app says about its edges (window.edges); read when a touch begins at one.
    edges: Option<std::path::PathBuf>,
    can_minimize: bool,
    go_home: bool,
    home_until: Option<Instant>,
    /// When a swipe minimised the window; until it has the keyboard again.
    away: Option<Instant>,
    compositor: Option<WlCompositor>,
    shm: Option<WlShm>,
    wm_base: Option<XdgWmBase>,
    viewporter: Option<WpViewporter>,
    seat: Option<WlSeat>,
    keyboard: Option<WlKeyboard>,
    input: Option<File>,
    /// An app's window, also while the app is not there yet.
    streamed: bool,
    pointer: Option<WlPointer>,
    /// Pointer position in image pixels, so a surface resize cannot re-scale a stale point.
    cursor: Option<(f64, f64)>,
    surface_size: (i32, i32),
    image_size: (i32, i32),
    touching: bool,
    /// Keyboard, mouse and gamepad controls; only for a streamed app window.
    controls: Option<Controls>,
    /// Pointer position in window pixels.
    pointer_at: (f32, f32),
    pointer_serial: u32,
    focused: bool,
    constraints: Option<ZwpPointerConstraintsV1>,
    relative: Option<ZwpRelativePointerManagerV1>,
    cursor_shapes: Option<WpCursorShapeManagerV1>,
    capture: Option<(ZwpLockedPointerV1, ZwpRelativePointerV1)>,
    held: std::collections::BTreeSet<u32>,
    configured: bool,
    close_requested: bool,
    /// The size being asked of the compositor, and until when.
    asking: Option<((i32, i32), Instant)>,
    keys_received: u32,
    last_key: Option<u32>,
    pending_size: Option<(i32, i32)>,
    /// The compositor's default size for a new floating window; re-sent configures with it are ignored.
    default_size: Option<(i32, i32)>,
    shm_formats: Vec<u32>,
    presentation: Option<WpPresentation>,
    timing: PresentationTiming,
    presentation_clock: Option<u32>,
    presentation_trace: Option<File>,
    trace_error: Option<String>,
}

/// Upper bound on retained presented-interval samples so stats stay O(1) memory.
const MAX_INTERVAL_SAMPLES: usize = 4096;
const HITCH_20_MS_NS: u64 = 20_000_000;
const HITCH_33_MS_NS: u64 = 33_000_000;

#[derive(Debug, Clone, Copy)]
struct IntervalStats {
    samples: u64,
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
    max_interval_ms: f64,
    hitches_over_20ms: u64,
    hitches_over_33ms: u64,
}

#[derive(Default)]
struct PresentationTiming {
    first: Option<u64>,
    last: u64,
    timed: u64,
    shown: u64,
    discarded: u64,
    pending: u64,
    intervals: std::collections::VecDeque<u64>,
    hitches_over_20ms: u64,
    hitches_over_33ms: u64,
    max_interval_ns: u64,
}

impl PresentationTiming {
    /// Called once for every wp_presentation_feedback request. The matching
    /// Presented or Discarded event settles it.
    fn feedback_created(&mut self) {
        self.pending = self.pending.saturating_add(1);
    }

    fn discarded_feedback(&mut self) {
        self.pending = self.pending.saturating_sub(1);
        self.discarded = self.discarded.saturating_add(1);
    }

    fn presented(&mut self, ns: u64) {
        self.pending = self.pending.saturating_sub(1);
        self.shown = self.shown.saturating_add(1);
        // A zero timestamp means the compositor had no usable clock value;
        // count the presentation but do not let it poison intervals or FPS.
        if ns == 0 {
            return;
        }
        match self.first {
            None => {
                self.first = Some(ns);
                self.last = ns;
                self.timed = 1;
            }
            Some(_) => {
                // Ignore duplicate or out-of-order timestamps: they must not
                // produce a zero, negative or huge interval after wrapping.
                if ns > self.last {
                    let delta = ns - self.last;
                    self.record_interval(delta);
                    self.last = ns;
                    self.timed = self.timed.saturating_add(1);
                }
            }
        }
    }

    fn record_interval(&mut self, delta_ns: u64) {
        if delta_ns == 0 {
            return;
        }
        if self.intervals.len() >= MAX_INTERVAL_SAMPLES {
            self.intervals.pop_front();
        }
        self.intervals.push_back(delta_ns);
        if delta_ns > HITCH_20_MS_NS {
            self.hitches_over_20ms = self.hitches_over_20ms.saturating_add(1);
        }
        if delta_ns > HITCH_33_MS_NS {
            self.hitches_over_33ms = self.hitches_over_33ms.saturating_add(1);
        }
        self.max_interval_ns = self.max_interval_ns.max(delta_ns);
    }

    fn fps(&self) -> Option<f64> {
        let elapsed = self.last.checked_sub(self.first?)?;
        (elapsed > 0 && self.timed > 1)
            .then(|| (self.timed - 1) as f64 * 1e9 / elapsed as f64)
    }

    /// Nearest-rank percentiles over retained intervals. Returns `None` until
    /// at least one valid forward interval exists.
    fn interval_stats(&self) -> Option<IntervalStats> {
        if self.intervals.is_empty() {
            return None;
        }
        let mut sorted: Vec<u64> = self.intervals.iter().copied().collect();
        sorted.sort_unstable();
        let percentile_ms = |pct: usize| -> f64 {
            let n = sorted.len();
            let rank = (n * pct + 99) / 100; // ceil(n * pct / 100)
            let idx = rank.saturating_sub(1).min(n - 1);
            sorted[idx] as f64 / 1_000_000.0
        };
        Some(IntervalStats {
            samples: sorted.len() as u64,
            p50_ms: percentile_ms(50),
            p95_ms: percentile_ms(95),
            p99_ms: percentile_ms(99),
            max_interval_ms: self.max_interval_ns as f64 / 1_000_000.0,
            hitches_over_20ms: self.hitches_over_20ms,
            hitches_over_33ms: self.hitches_over_33ms,
        })
    }
}

impl Dispatch<WpPresentation, ()> for State {
    fn event(state: &mut Self, _: &WpPresentation, event: wp_presentation::Event,
        _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wp_presentation::Event::ClockId { clk_id } = event {
            state.presentation_clock = Some(clk_id);
        }
    }
}

impl Dispatch<WpPresentationFeedback, ()> for State {
    fn event(state: &mut Self, _: &WpPresentationFeedback, event: wp_presentation_feedback::Event,
        _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wp_presentation_feedback::Event::Presented { tv_sec_hi, tv_sec_lo, tv_nsec, .. } => {
                let secs = ((tv_sec_hi as u64) << 32) | tv_sec_lo as u64;
                let ns = secs
                    .saturating_mul(1_000_000_000)
                    .saturating_add(tv_nsec as u64);
                state.timing.presented(ns);
                // Python time.monotonic() is CLOCK_MONOTONIC on Linux. Never
                // combine phase boundaries with a different compositor clock.
                if let Some(trace) = state.presentation_trace.as_mut() {
                    if state.presentation_clock != Some(libc::CLOCK_MONOTONIC as u32) {
                        state.trace_error = Some("presentation clock is not monotonic".into());
                    } else if ns != 0 {
                        if let Err(e) = trace.write_all(&ns.to_be_bytes()) {
                            state.trace_error = Some(format!("presentation trace: {e}"));
                        }
                    }
                }
            }
            wp_presentation_feedback::Event::Discarded => state.timing.discarded_feedback(),
            _ => {}
        }
    }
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
        state: &mut Self,
        _proxy: &WlShm,
        event: <WlShm as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wayland_client::protocol::wl_shm::Event::Format { format } = event {
            if let WEnum::Value(f) = format {
                state.shm_formats.push(f as u32);
            }
        }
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
impl Dispatch<WlBuffer, Arc<AtomicBool>> for State {
    fn event(
        _state: &mut Self,
        _proxy: &WlBuffer,
        event: <WlBuffer as wayland_client::Proxy>::Event,
        busy: &Arc<AtomicBool>,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wayland_client::protocol::wl_buffer::Event::Release = event {
            busy.store(false, Ordering::Release);
        }
    }
}
impl Dispatch<WpViewporter, ()> for State {
    fn event(
        _state: &mut Self,
        _proxy: &WpViewporter,
        _event: <WpViewporter as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpViewport, ()> for State {
    fn event(
        _state: &mut Self,
        _proxy: &WpViewport,
        _event: <WpViewport as wayland_client::Proxy>::Event,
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
                } else if !caps.contains(Capability::Keyboard) {
                    state.release_keys();
                    if let Some(k) = state.keyboard.take() {
                        if k.version() >= 3 { k.release(); }
                    }
                }
                if state.streamed && caps.contains(Capability::Pointer) {
                    state.pointer.get_or_insert_with(|| proxy.get_pointer(qh, ()));
                } else if let Some(p) = state.pointer.take() {
                    state.touch(3);
                    state.cursor = None;
                    if p.version() >= 3 { p.release(); }
                }
            }
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(state: &mut Self, pointer: &WlPointer, event: wl_pointer::Event,
             _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if state.pointer.as_ref() != Some(pointer) { return; }
        use wl_pointer::Event::*;
        let editing = state.controls.as_ref().is_some_and(|c| c.ui.modal());
        match event {
            Enter { serial, surface_x, surface_y, .. } => {
                state.pointer_serial = serial;
                state.show_cursor(true, qh);
                state.set_cursor(surface_x, surface_y);
            }
            Motion { surface_x, surface_y, .. } => {
                state.set_cursor(surface_x, surface_y);
                if editing { state.edit(|c, (x, y), w, h| c.ui_mouse_move(x, y, w, h)); } else { state.touch(2); }
            }
            Button { button, state: WEnum::Value(action), .. } => {
                let down = action == ButtonState::Pressed;
                if editing { return state.edit(|c, _, w, h| c.ui_button(button, down, w, h)); }
                let taken = state.controls.as_mut().is_some_and(|c| c.key(button, down));
                state.flush_controls();
                if !taken && button == 0x110 { state.touch(!down as u8); }
            }
            Axis { axis: WEnum::Value(wl_pointer::Axis::VerticalScroll), value, .. } if editing && value != 0.0 =>
                state.edit(|c, _, _, _| c.ui_wheel(value < 0.0)),
            Leave { .. } => {
                state.touch(3);
                state.cursor = None;
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpRelativePointerV1, ()> for State {
    fn event(state: &mut Self, _: &ZwpRelativePointerV1, event: zwp_relative_pointer_v1::Event,
             _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let zwp_relative_pointer_v1::Event::RelativeMotion { dx, dy, .. } = event else { return };
        if state.capture.is_none() { return; }
        if let Some(c) = state.controls.as_mut() { c.look(dx as f32, dy as f32); }
        state.flush_controls();
    }
}

/// Protocol objects whose events, if any, need no answer.
macro_rules! silent {
    ($($t:ty, $e:ty;)*) => { $(impl Dispatch<$t, ()> for State {
        fn event(_: &mut Self, _: &$t, _: $e, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    })* };
}
silent! {
    WlSubcompositor, wl_subcompositor::Event;
    WlSubsurface, wl_subsurface::Event;
    WlRegion, wl_region::Event;
    ZwpPointerConstraintsV1, zwp_pointer_constraints_v1::Event;
    ZwpLockedPointerV1, zwp_locked_pointer_v1::Event;
    ZwpRelativePointerManagerV1, zwp_relative_pointer_manager_v1::Event;
    WpCursorShapeManagerV1, wp_cursor_shape_manager_v1::Event;
    WpCursorShapeDeviceV1, wp_cursor_shape_device_v1::Event;
}

// Wayland reports Linux evdev codes. Android letter codes start at KEYCODE_A.
/// Record kind: back (0), the window went away (1), it is here again (2). Navigation.java.
const REC_NAVIGATE: u8 = 6;

fn android_key(scan: u32) -> Option<u32> {
    let letter = |c: u8| 29 + u32::from(c - b'a');
    Some(match scan {
        16..=25 => letter(b"qwertyuiop"[(scan - 16) as usize]),
        30..=38 => letter(b"asdfghjkl"[(scan - 30) as usize]),
        44..=50 => letter(b"zxcvbnm"[(scan - 44) as usize]),
        2..=10 => scan + 6,
        11 => 7,
        12 => 69, 13 => 70, 26 => 71, 27 => 72, 43 => 73,
        39 => 74, 40 => 75, 41 => 68, 51 => 55, 52 => 56, 53 => 76,
        59..=68 => scan + 72, 87..=88 => scan + 54,
        102 => 122, 107 => 123, 104 => 92, 109 => 93, 110 => 124, 111 => 112,
        103 => 19, 108 => 20, 105 => 21, 106 => 22,
        28 => 66, 1 => 111, 14 => 67, 57 => 62, 15 => 61,
        42 => 59, 54 => 60, 29 => 113, 97 => 114, 56 => 57, 100 => 58,
        _ => return None,
    })
}

impl State {
    /// A floating window's size is the client's to choose, but a compositor may have its own default
    /// (or a rule of the user's for every app) in mind. Size limits are the request it honours.
    fn ask_size(&mut self, toplevel: &XdgToplevel, (w, h): (i32, i32)) {
        toplevel.set_min_size(w, h);
        toplevel.set_max_size(w, h);
        self.asking = Some(((w, h), Instant::now() + Duration::from_millis(700)));
    }

    /// Another size than the one asked for only counts once the compositor had time to agree: it may tile the window,
    /// or show it full screen. Returns that size while it has to wait.
    fn settle(&mut self, toplevel: &XdgToplevel, surface: &WlSurface) -> Option<(i32, i32)> {
        let (size, until) = self.asking?;
        if self.pending_size != Some(size) && Instant::now() < until { return self.pending_size.take(); }
        self.asking = None;
        toplevel.set_min_size(0, 0); // resizable by hand again
        toplevel.set_max_size(0, 0);
        surface.commit();
        None
    }

    /// Hand the editor an event: pointer position and window size in window pixels.
    fn edit(&mut self, f: impl FnOnce(&mut Controls, (f32, f32), f32, f32)) {
        let (at, (w, h)) = (self.pointer_at, self.surface_size);
        if let Some(c) = self.controls.as_mut() { f(c, at, w as f32, h as f32); }
        self.flush_controls();
    }

    fn flush_controls(&mut self) {
        let Some(c) = self.controls.as_mut() else { return };
        for (kind, action, a, b) in std::mem::take(&mut c.out) { self.send_input(kind, action, a, b); }
    }

    /// F1 opens the controls editor, F2 turns controls off for typing, F3 shows the log. Everything else goes to the
    /// controls first and to the app if they have no use for it.
    fn input_key(&mut self, code: u32, down: bool) {
        let Some(c) = self.controls.as_mut() else { return self.forward_key(code, down) };
        let mut taken = true;
        if (code == 59 || code == 60) && (c.ui.open || !c.ui.modal()) {
            if down {
                self.touch(3);
                self.release_keys();
                let c = self.controls.as_mut().unwrap();
                if code == 59 {
                    c.open_editor(!c.ui.open);
                } else if !c.ui.open {
                    c.set_enabled(!c.profile.enabled);
                    c.ui.say(if c.profile.enabled { "Controls on" } else { "Controls off, keys type. F2 turns them on" });
                }
            }
        } else if code == 61 && !c.ui.modal() && !c.uses(code) {
            if down { c.toggle_log(); }
        } else if c.ui.modal() {
            if down { c.ui_key(code); }
        } else {
            taken = c.key(code, down);
        }
        self.flush_controls();
        // A key that went down in the app must also come up there.
        if !taken || !down && self.held.contains(&code) { self.forward_key(code, down); }
    }

    fn show_cursor(&mut self, on: bool, qh: &QueueHandle<Self>) {
        // Without the shape protocol there is no way to bring the cursor back, so never hide it.
        let (Some(p), Some(m)) = (&self.pointer, &self.cursor_shapes) else { return };
        if on {
            let d = m.get_pointer(p, qh, ());
            d.set_shape(self.pointer_serial, wp_cursor_shape_device_v1::Shape::Default);
            d.destroy();
        } else {
            p.set_cursor(self.pointer_serial, None, 0, 0);
        }
    }

    /// Capture or free the mouse to match the controls.
    fn sync_capture(&mut self, surface: &WlSurface, qh: &QueueHandle<Self>) {
        let want = self.controls.as_ref().is_some_and(|c| c.locked);
        if want == self.capture.is_some() { return; }
        if let Some((lock, motion)) = self.capture.take() {
            motion.destroy();
            lock.destroy();
            self.show_cursor(true, qh);
            return;
        }
        self.touch(3);
        match (&self.pointer, &self.constraints, &self.relative) {
            (Some(p), Some(c), Some(r)) => {
                self.capture = Some((c.lock_pointer(surface, p, None, Lifetime::Persistent, qh, ()),
                    r.get_relative_pointer(p, qh, ())));
                self.show_cursor(false, qh);
            }
            _ => if let Some(c) = self.controls.as_mut() {
                c.locked = false;
                c.ui.say("This desktop cannot capture the mouse");
            },
        }
    }

    // Six-byte records: kind, Android action, two big-endian unsigned shorts.
    fn send_input(&mut self, kind: u8, action: u8, a: u16, b: u16) {
        if let Some(file) = &mut self.input {
            let [ah, al] = a.to_be_bytes();
            let [bh, bl] = b.to_be_bytes();
            if let Err(e) = file.write_all(&[kind, action, ah, al, bh, bl]) {
                eprintln!("alr: input forwarding failed: {e}");
                self.input = None;
            }
        }
    }

    /// Convert surface-local pointer coordinates to image pixels when the event
    /// arrives, so later resizes do not reinterpret the stored position.
    fn set_cursor(&mut self, surface_x: f64, surface_y: f64) {
        self.pointer_at = (surface_x as f32, surface_y as f32);
        let (sw, sh) = self.surface_size;
        let (iw, ih) = self.image_size;
        if iw > 0 && ih > 0 {
            let map = |v: f64, surface: i32, image: i32| {
                (v * image as f64 / surface.max(1) as f64)
                    .clamp(0., (image - 1) as f64)
            };
            self.cursor = Some((map(surface_x, sw, iw), map(surface_y, sh, ih)));
        } else {
            self.cursor = Some((surface_x, surface_y));
        }
    }

    /// The mouse as a finger. A swipe from an edge is taken from the app and means back or home.
    fn touch(&mut self, action: u8) {
        if (action == 0) == self.touching { return; }
        use crate::controls::gestures::{Rules, Step};
        if let (Some((x, y)), Some(c)) = (self.cursor, self.controls.as_mut()) {
            let edges = self.edges.as_deref();
            let step = c.gesture(action, (x as f32, y as f32),
                || edges.and_then(|p| std::fs::read_to_string(p).ok()).map(|t| Rules::parse(&t)).unwrap_or_default());
            match step {
                Step::App => {}
                Step::Again => c.ui.say("Full screen: swipe once more"),
                Step::Take => { self.send_touch(3); self.touching = true; return; }
                Step::Ours | Step::Back | Step::Home => {
                    self.touching = action == 2;
                    if step == Step::Back { self.back(); }
                    if step == Step::Home { self.go_home = true; }
                    return;
                }
            }
        }
        self.send_touch(action);
    }

    /// The window is on screen again.
    fn here(&mut self) {
        if self.away.take().is_some() { self.send_input(REC_NAVIGATE, 2, 0, 0); }
    }

    fn back(&mut self) {
        self.send_input(REC_NAVIGATE, 0, 0, 0);
        self.watch_home();
    }

    /// Back on the app's first screen means home; the app says so in a file.
    fn watch_home(&mut self) { self.home_until = Some(Instant::now() + Duration::from_secs(2)); }

    /// Home: a desktop has the window list and the other programs, so the window makes way for them.
    fn home(&mut self, toplevel: &XdgToplevel) {
        if self.can_minimize {
            toplevel.set_minimized();
            self.send_input(REC_NAVIGATE, 1, 0, 0);
            self.away = Some(Instant::now());
        } else { self.cannot_minimize(); }
    }

    fn cannot_minimize(&mut self) {
        self.can_minimize = false;
        if let Some(c) = self.controls.as_mut() { c.ui.say("This desktop cannot minimise windows"); }
    }

    fn send_touch(&mut self, action: u8) {
        let Some((x, y)) = self.cursor else { return };
        let (iw, ih) = self.image_size;
        let (px, py) = if iw > 0 && ih > 0 {
            (
                x.clamp(0., (iw - 1) as f64) as u16,
                y.clamp(0., (ih - 1) as f64) as u16,
            )
        } else {
            // No image stream (standalone window): keep raw surface coordinates.
            (x.clamp(0., u16::MAX as f64) as u16, y.clamp(0., u16::MAX as f64) as u16)
        };
        self.send_input(2, action, px, py);
        self.touching = action == 0 || action == 2;
    }

    fn forward_key(&mut self, scan: u32, pressed: bool) {
        let Some(code) = android_key(scan) else { return };
        if pressed {
            // Forward every press, including compositor-generated key repeats.
            self.held.insert(scan);
            self.send_input(1, 0, scan as u16, code as u16);
        } else if self.held.remove(&scan) {
            self.send_input(1, 1, scan as u16, code as u16);
            if scan == 1 { self.watch_home(); }
        }
    }

    fn release_keys(&mut self) {
        while let Some(&scan) = self.held.first() {
            self.forward_key(scan, false);
        }
    }
}

impl Dispatch<WlKeyboard, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &WlKeyboard,
        event: <WlKeyboard as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        // Ignore events from a keyboard object that has since been replaced.
        if state.keyboard.as_ref() != Some(proxy) { return; }
        match event {
            wl_keyboard::Event::Key { key, state: ks, .. } => {
                if ks == WEnum::Value(KeyState::Pressed) {
                    state.keys_received += 1;
                    state.last_key = Some(key);
                    if !state.streamed && (key == 1 || key == 16) {
                        state.close_requested = true;
                    }
                }
                if let WEnum::Value(action) = ks {
                    state.input_key(key, action == KeyState::Pressed);
                }
            }
            wl_keyboard::Event::Leave { .. } => {
                state.focused = false;
                state.release_keys();
                if let Some(c) = state.controls.as_mut() { c.release(); }
                state.flush_controls();
            }
            wl_keyboard::Event::Keymap { .. } => {}
            // New focus: release anything still held from a previous focus.
            wl_keyboard::Event::Enter { .. } => {
                state.focused = true;
                state.here();
                state.release_keys();
            }
            wl_keyboard::Event::Modifiers { .. }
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
                if std::env::var_os("ALR_WINDOW_DEBUG").is_some() {
                    eprintln!("alr-window: configure {width}x{height}");
                }
                if width > 0 && height > 0 && state.default_size != Some((width, height)) {
                    state.pending_size = Some((width, height));
                }
            }
            // Sent before the first frame by desktops that know version 5.
            wayland_protocols::xdg::shell::client::xdg_toplevel::Event::WmCapabilities { capabilities } => {
                state.can_minimize = capabilities.chunks_exact(4).any(|c| u32::from_ne_bytes(c.try_into().unwrap())
                    == wayland_protocols::xdg::shell::client::xdg_toplevel::WmCapabilities::Minimize as u32);
            }
            _ => {}
        }
    }
}

// 5x7 bitmap glyphs for the ALR wordmark and canvas text.
fn glyph(c: char) -> [u8; 7] {
    match c.to_ascii_uppercase() {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        '-' => [0, 0, 0, 0b11111, 0, 0, 0],
        '.' => [0, 0, 0, 0, 0, 0b00110, 0b00110],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0, 0b00100],
        ':' => [0, 0b00110, 0b00110, 0, 0b00110, 0b00110, 0],
        '/' => [0b00001, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b10000],
        _ => [0; 7],
    }
}

fn argb(c: u32) -> [u8; 4] {
    [((c >> 16) & 0xff) as u8, ((c >> 8) & 0xff) as u8, (c & 0xff) as u8, ((c >> 24) & 0xff) as u8]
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
    let (x0, x1) = (x0.min(x1), x0.max(x1));
    let (y0, y1) = (y0.min(y1), y0.max(y1));
    for y in y0.max(0)..y1.min(h) {
        for x in x0.max(0)..x1.min(w) {
            put_px(buf, stride, w, h, x, y, c);
        }
    }
}

fn draw_text(buf: &mut [u8], stride: usize, w: i32, h: i32, text: &str, x: i32, y: i32, c: [u8; 4]) {
    let len = text.chars().count().max(1) as i32;
    let avail = (w - x - 8).max(6);
    let scale = (avail / (len * 6)).clamp(1, 5);
    for (i, ch) in text.chars().enumerate() {
        let g = glyph(ch);
        let gx = x + i as i32 * 6 * scale;
        for (row, bits) in g.iter().enumerate() {
            for col in 0..5 {
                if bits & (1 << (4 - col)) != 0 {
                    fill_rect(
                        buf,
                        stride,
                        w,
                        h,
                        gx + col * scale,
                        y + row as i32 * scale,
                        gx + (col + 1) * scale,
                        y + (row as i32 + 1) * scale,
                        c,
                    );
                }
            }
        }
    }
}

fn render_poster(buf: &mut [u8], w: i32, h: i32, title: &str) {
    let stride = (w * 4) as usize;
    fill_rect(buf, stride, w, h, 0, 0, w, h, [0x10, 0x10, 0x14, 0xff]);
    fill_rect(buf, stride, w, h, 0, 0, w, 3, [0xe8, 0xe8, 0xe8, 0xff]);
    for y in (24..h - 24).step_by(24) {
        for x in (24..w - 24).step_by(24) {
            put_px(buf, stride, w, h, x, y, [0x38, 0x38, 0x44, 0xff]);
        }
    }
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
    let bar_y = start_y + 7 * scale + scale * 2;
    let bar_h = scale.max(2);
    fill_rect(buf, stride, w, h, start_x, bar_y, start_x + total_w, bar_y + bar_h, [0xff, 0x4d, 0x00, 0xff]);
    // footer overview of title length
    let _ = title;
}

/// Nearest-neighbour scale a valid RGBA image to the full surface. Source x
/// offsets are computed once per frame and every pixel is written directly.
fn scale_image_full(buf: &mut [u8], w: i32, h: i32, iw: i32, ih: i32, rgba: &[u8]) {
    let w = w.max(0) as usize;
    let h = h.max(0) as usize;
    if w == 0 || h == 0 || iw <= 0 || ih <= 0 {
        return;
    }
    let src_stride = iw as usize * 4;
    // 1:1 surface: no resampling, just swap R/B into little-endian ARGB.
    if w == iw as usize && h == ih as usize && rgba.len() >= w * h * 4 {
        for (dst, src) in buf.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
        }
        return;
    }
    let xs: Vec<usize> = (0..w)
        .map(|x| {
            (((x as i64 * iw as i64) / w as i64).min(iw as i64 - 1) as usize) * 4
        })
        .collect();
    let stride = w * 4;
    for y in 0..h {
        let sy = ((y as i64 * ih as i64) / h as i64).min(ih as i64 - 1) as usize;
        let src = &rgba[sy * src_stride..sy * src_stride + src_stride];
        let dst = &mut buf[y * stride..y * stride + stride];
        for (px, &sx) in dst.chunks_exact_mut(4).zip(xs.iter()) {
            let s = &src[sx..sx + 4];
            px[0] = s[2];
            px[1] = s[1];
            px[2] = s[0];
            px[3] = s[3];
        }
    }
}

/// Render a frame: either the ALR poster (no app draw ops) or the app's own Canvas draw
/// commands recorded through the `alr.Canvas` stub (Surface bridge).
fn render_frame(buf: &mut [u8], w: i32, h: i32, title: &str, ops: &[DrawOp]) {
    let stride = (w * 4) as usize;
    if ops.is_empty() {
        render_poster(buf, w, h, title);
        return;
    }
    fill_rect(buf, stride, w, h, 0, 0, w, h, [0, 0, 0, 0xff]);
    for op in ops {
        match op {
            DrawOp::Fill(c) => fill_rect(buf, stride, w, h, 0, 0, w, h, argb(*c)),
            DrawOp::Rect(l, t, r, b, c) => fill_rect(buf, stride, w, h, *l, *t, *r, *b, argb(*c)),
            DrawOp::Text(s, x, y, c) => draw_text(buf, stride, w, h, s, *x, *y, argb(*c)),
        }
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

/// One host-side wl_shm buffer; kept alive (and reused) while the compositor
/// owns it, and only written again after `wl_buffer.release`.
struct ShmSlot {
    file: File,
    pool: WlShmPool,
    buffer: WlBuffer,
    busy: Arc<AtomicBool>,
    width: i32,
    height: i32,
    ptr: *mut u8,
    len: usize,
}

impl ShmSlot {
    fn pixels(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

fn create_shm_slot(
    shm: &WlShm,
    qh: &QueueHandle<State>,
    w: i32,
    h: i32,
) -> Result<ShmSlot, String> {
    let stride = w * 4;
    let size = (stride * h) as usize;
    let file = create_shm_file(size)?;
    let ptr = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            size,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            file.as_raw_fd(),
            0,
        )
    };
    if ptr == libc::MAP_FAILED {
        return Err("mmap shm buffer failed".into());
    }
    let fd: OwnedFd = file.try_clone().map_err(|e| format!("dup shm fd: {e}"))?.into();
    let pool: WlShmPool = shm.create_pool(fd.as_fd(), size as i32, qh, ());
    let busy = Arc::new(AtomicBool::new(false));
    let buffer: WlBuffer = pool.create_buffer(
        0,
        w,
        h,
        stride,
        wayland_client::protocol::wl_shm::Format::Argb8888,
        qh,
        busy.clone(),
    );
    Ok(ShmSlot {
        file,
        pool,
        buffer,
        busy,
        width: w,
        height: h,
        ptr: ptr as *mut u8,
        len: size,
    })
}

fn destroy_slot(slot: ShmSlot) {
    unsafe { libc::munmap(slot.ptr as *mut libc::c_void, slot.len); }
    slot.buffer.destroy();
    slot.pool.destroy();
    drop(slot.file);
}

/// A wl_shm buffer that references the guest's frame file directly. The
/// compositor mmaps the file; no pixel copy or scaling happens in this process.
struct FileSlot {
    file: File,
    pool: WlShmPool,
    buffer: WlBuffer,
    busy: Arc<AtomicBool>,
}

fn destroy_file_slot(slot: FileSlot) {
    // The compositor has copies of this descriptor, which would keep the lock.
    unsafe { libc::flock(slot.file.as_raw_fd(), libc::LOCK_UN); }
    slot.buffer.destroy();
    slot.pool.destroy();
    drop(slot.file);
}

/// The controls layer: a subsurface above the app's picture, so it works with every way of
/// presenting frames and is only redrawn when it changes.
struct Overlay { surface: WlSurface, sub: WlSubsurface, slots: Vec<ShmSlot>, shown: bool, size: (i32, i32) }

impl Overlay {
    fn new(subs: &WlSubcompositor, compositor: &WlCompositor, parent: &WlSurface, qh: &QueueHandle<State>) -> Overlay {
        let surface = compositor.create_surface(qh, ());
        let sub = subs.get_subsurface(&surface, parent, qh, ());
        sub.set_desync();
        // An empty input region: the pointer always belongs to the app's surface.
        let none = compositor.create_region(qh, ());
        surface.set_input_region(Some(&none));
        none.destroy();
        Overlay { surface, sub, slots: vec![], shown: false, size: (0, 0) }
    }

    fn update(&mut self, c: &mut Controls, shm: &WlShm, qh: &QueueHandle<State>, size: (i32, i32)) -> Result<(), String> {
        if !c.visible() {
            if std::mem::take(&mut self.shown) {
                self.surface.attach(None, 0, 0);
                self.surface.commit();
            }
            return Ok(());
        }
        if self.shown && !c.ui.dirty && self.size == size { return Ok(()); }
        let Some(slot) = spare(&mut self.slots, shm, qh, size)? else { return Ok(()) }; // still dirty: drawn once a buffer comes back
        c.draw(slot.pixels(), size.0, size.1);
        show_slot(&self.surface, slot);
        (self.shown, self.size) = (true, size);
        Ok(())
    }

    fn destroy(self) {
        self.sub.destroy();
        self.surface.destroy();
        for s in self.slots { destroy_slot(s); }
    }
}

/// A buffer of this size the compositor is done with, or a new one; None when all are in use.
fn spare<'a>(slots: &'a mut Vec<ShmSlot>, shm: &WlShm, qh: &QueueHandle<State>, size: (i32, i32)) -> Result<Option<&'a mut ShmSlot>, String> {
    while let Some(i) = slots.iter().position(|s| (s.width, s.height) != size && !s.busy.load(Ordering::Acquire)) {
        destroy_slot(slots.swap_remove(i));
    }
    let free = slots.iter().position(|s| (s.width, s.height) == size && !s.busy.load(Ordering::Acquire));
    let i = match free {
        Some(i) => i,
        None if slots.len() < 4 => {
            slots.push(create_shm_slot(shm, qh, size.0, size.1)?);
            slots.len() - 1
        }
        None => return Ok(None),
    };
    Ok(Some(&mut slots[i]))
}

fn show_slot(surface: &WlSurface, slot: &ShmSlot) {
    slot.busy.store(true, Ordering::Release);
    surface.attach(Some(&slot.buffer), 0, 0);
    surface.damage(0, 0, slot.width, slot.height);
    surface.commit();
}

/// Show the loader until the app has a picture. False when the window was closed first, or the app ended.
#[allow(clippy::too_many_arguments)]
fn load(loader: &mut Loader, up: std::sync::mpsc::Sender<()>, state: &mut State, queue: &mut wayland_client::EventQueue<State>,
    (surface, toplevel, shm): (&WlSurface, &XdgToplevel, &WlShm), frame: &std::cell::Cell<(i32, i32)>, asked: (i32, i32), (w, h): (&mut i32, &mut i32),
    path: &std::path::Path, guest_done: Option<&std::sync::mpsc::Receiver<()>>, slots: &mut Vec<ShmSlot>) -> Result<bool, String> {
    let qh = queue.handle();
    let mut up = Some(up);
    while !state.close_requested {
        if guest_done.is_some_and(|d| !matches!(d.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty))) { return Ok(false); }
        let until = Instant::now() + Duration::from_millis(16);
        let held = state.settle(toplevel, surface);
        let came = state.configured && loader.look(path);
        // The app starts the other way up than last time.
        if let Some(size) = Some(path).filter(|_| loader.staged()).and_then(|p| first_size(p, asked)).filter(|s| *s != frame.get()) {
            frame.set(size);
            (*w, *h) = window_size(size);
            state.pending_size = None;
            state.ask_size(toplevel, (*w, *h));
        }
        if let Some((nw, nh)) = state.pending_size.take() { (*w, *h) = (nw.max(160), nh.max(120)); }
        state.surface_size = (*w, *h);
        if state.pending_size.is_none() { state.pending_size = held; }
        if state.configured {
            if came {
                loader.note(frame.get());
                return Ok(true);
            }
            if let Some(slot) = spare(slots, shm, &qh, (*w, *h))? {
                loader.draw(slot.pixels(), (*w, *h), None);
                show_slot(surface, slot);
            }
        }
        queue.flush().map_err(|e| format!("Wayland flush failed: {e}"))?;
        if state.configured { if let Some(up) = up.take() { let _ = up.send(()); } }
        // Sleep through what the compositor says meanwhile, or its answers would set the pace.
        loop {
            let left = until.saturating_duration_since(Instant::now()).as_millis() as i32;
            if let Some(guard) = queue.prepare_read() {
                let mut fd = libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
                // SAFETY: one descriptor, open as long as the guard.
                if unsafe { libc::poll(&mut fd, 1, left) } > 0 {
                    use wayland_client::backend::WaylandError;
                    match guard.read() {
                        Err(WaylandError::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => {}
                        Err(e) => return Err(format!("Wayland read failed: {e}")),
                        Ok(_) => {}
                    }
                }
            }
            queue.dispatch_pending(state).map_err(|e| format!("Wayland dispatch failed: {e}"))?;
            if left <= 0 { break; }
        }
    }
    Ok(false)
}

/// The loader's last moment, above the app's first pictures: its card becomes the window.
struct Opening { loader: Loader, surface: WlSurface, sub: WlSubsurface, slots: Vec<ShmSlot>, size: (i32, i32), made: Instant, start: Option<Instant> }

impl Opening {
    fn new(mut loader: Loader, subs: &WlSubcompositor, compositor: &WlCompositor, parent: &WlSurface, shm: &WlShm,
        qh: &QueueHandle<State>, size: (i32, i32)) -> Option<Opening> {
        let mut slots = vec![];
        let slot = spare(&mut slots, shm, qh, size).ok()??;
        loader.draw(slot.pixels(), size, None);
        let surface = compositor.create_surface(qh, ());
        let sub = subs.get_subsurface(&surface, parent, qh, ());
        sub.set_desync();
        // The pointer belongs to the app already.
        let none = compositor.create_region(qh, ());
        surface.set_input_region(Some(&none));
        none.destroy();
        // Seen from the app's first picture on, which is the next commit below.
        show_slot(&surface, slot);
        Some(Opening { loader, surface, sub, slots, size, made: Instant::now(), start: None })
    }

    /// False when it is over.
    fn step(&mut self, shm: &WlShm, qh: &QueueHandle<State>, size: (i32, i32), shown: bool) -> bool {
        if size != self.size || self.made.elapsed() > OPENING * 4 { return false; }
        if shown { self.start.get_or_insert_with(Instant::now); }
        let Some(start) = self.start else { return true };
        let at = start.elapsed().as_secs_f32() / OPENING.as_secs_f32();
        if at >= 1.0 { return false; }
        match spare(&mut self.slots, shm, qh, size) {
            Ok(Some(slot)) => {
                self.loader.draw(slot.pixels(), size, Some(at));
                show_slot(&self.surface, slot);
                true
            }
            Ok(None) => true,
            Err(_) => false,
        }
    }

    fn destroy(self) {
        self.sub.destroy();
        self.surface.destroy();
        for s in self.slots { destroy_slot(s); }
    }
}

fn watch_frame_file(path: &std::path::Path) -> Option<(i32, Vec<u8>)> {
    let name = path.file_name()?.as_bytes().to_vec();
    let dir = path.parent()?;
    let dir_c = CString::new(dir.as_os_str().as_bytes()).ok()?;
    let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    let mask = libc::IN_MOVED_TO;
    if unsafe { libc::inotify_add_watch(fd, dir_c.as_ptr(), mask) } < 0 {
        unsafe { libc::close(fd); }
        return None;
    }
    Some((fd, name))
}

/// Drain pending inotify events. Returns `(frame_ready, watch_alive)`; when the
/// watch is gone (`IN_IGNORED` or a read error other than
/// `EAGAIN`) the caller must fall back to polling the frame file.
fn drain_frame_events(fd: i32, expected: &[u8]) -> (bool, bool) {
    let mut ready = false;
    let mut alive = true;
    let mut buf = [0u8; 4096];
    loop {
        let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        if n < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() != std::io::ErrorKind::WouldBlock
                && err.kind() != std::io::ErrorKind::Interrupted
            {
                alive = false;
            }
            break;
        }
        if n == 0 {
            break;
        }
        let n = n as usize;
        let mut off = 0usize;
        while off + 16 <= n {
            let mask = u32::from_ne_bytes(buf[off + 4..off + 8].try_into().unwrap());
            let len = u32::from_ne_bytes(buf[off + 12..off + 16].try_into().unwrap()) as usize;
            if mask & libc::IN_IGNORED != 0 {
                alive = false;
            }
            if mask & libc::IN_Q_OVERFLOW != 0 {
                ready = true;
            }
            let end = (off + 16 + len).min(n);
            let name_bytes = &buf[off + 16..end];
            let evname = name_bytes.split(|&b| b == 0).next().unwrap_or(&[]);
            if mask & libc::IN_MOVED_TO != 0 && evname == expected {
                ready = true;
            }
            off += 16 + len;
        }
    }
    (ready, alive)
}

fn wayland_disconnected(events: libc::c_short) -> bool {
    events & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
}

// Keep only the latest publication while waiting for feedback. Resume after
// 50 ms even if the compositor stops delivering presentation events.
fn pace_ready(pending: u64, elapsed: Duration) -> bool {
    pending == 0 || elapsed >= Duration::from_millis(50)
}

/// Metadata stamp used to poll the frame file when inotify is unavailable or lost.
pub fn frame_file_stamp(path: &std::path::Path) -> Option<(u64, std::time::SystemTime)> {
    frame_stamp(&std::fs::metadata(path).ok()?)
}

fn frame_stamp(meta: &std::fs::Metadata) -> Option<(u64, std::time::SystemTime)> {
    use std::os::unix::fs::MetadataExt;
    Some((meta.ino(), meta.modified().ok()?))
}

/// Upper bound on pooled buffers held for reuse between frames.
const MAX_FREE_BUFFERS: usize = 4;

/// Open an xdg-shell toplevel titled `opts.title`, present a rendered frame for
/// `opts.seconds`, then close. Returns what happened for logs/tests.
pub fn show_window(opts: &WindowOptions) -> Result<WindowReport, String> {
    present(opts, None, None, None, None, None)
}

/// The frame's size as the runtime last published it: it swaps the two when an app turns the screen.
fn published_size(frame: &std::path::Path) -> Option<(i32, i32)> {
    let text = std::fs::read_to_string(frame.with_file_name("frame.size")).ok()?;
    let (w, h) = text.trim().split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?)).filter(|(w, h)| (1..=4096).contains(w) && (1..=4096).contains(h))
}

/// The size of a starting app, once that is known. It says so only when it differs from the one it was `asked` to have,
/// and does that before its first picture.
fn first_size(frame: &std::path::Path, asked: (i32, i32)) -> Option<(i32, i32)> {
    let drawn = frame.is_file();
    published_size(frame).or(drawn.then_some(asked))
}

/// The largest size with the frame's proportions inside `(w, h)`.
fn fit(frame: (i32, i32), (w, h): (i32, i32)) -> (i32, i32) {
    let (fw, fh, w, h) = (frame.0.max(1) as i64, frame.1.max(1) as i64, w.max(1) as i64, h.max(1) as i64);
    if fw * h > w * fh { (w as i32, (fh * w / fw).max(1) as i32) } else { ((fw * h / fh).max(1) as i32, h as i32) }
}

/// On-screen size of a new or turned window: the frame's own, shrunk to fit a laptop screen (a
/// 720x1600 phone frame opens 405x900). ALR_WINDOW_MAX_HEIGHT overrides the 900 px cap.
fn window_size(frame: (i32, i32)) -> (i32, i32) {
    let cap: i32 = std::env::var("ALR_WINDOW_MAX_HEIGHT").ok().and_then(|v| v.parse().ok())
        .filter(|v| (120..=8192).contains(v)).unwrap_or(900);
    let (w, h) = (frame.0.max(160), frame.1.max(120));
    let (cw, ch) = fit((w, h), (cap * 16 / 9, cap));
    if cw < w { (cw, ch) } else { (w, h) }
}

/// Refresh rate of the fastest monitor in Hz, None without a compositor. A window can be on any of them.
pub fn monitor_refresh() -> Option<u32> {
    use wayland_client::protocol::wl_output::{self, WlOutput};
    struct Rates(i32);
    impl Dispatch<WlRegistry, GlobalListContents> for Rates {
        fn event(_: &mut Self, _: &WlRegistry, _: wayland_client::protocol::wl_registry::Event, _: &GlobalListContents,
            _: &Connection, _: &QueueHandle<Self>) {}
    }
    impl Dispatch<WlOutput, ()> for Rates {
        fn event(state: &mut Self, _: &WlOutput, event: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
            if let wl_output::Event::Mode { flags: WEnum::Value(flags), refresh, .. } = event {
                if flags.contains(wl_output::Mode::Current) { state.0 = state.0.max(refresh); }
            }
        }
    }
    let conn = Connection::connect_to_env().ok()?;
    let (globals, mut queue) = registry_queue_init::<Rates>(&conn).ok()?;
    let outputs: Vec<WlOutput> = globals.contents().clone_list().iter().filter(|g| g.interface == "wl_output")
        .map(|g| globals.registry().bind(g.name, g.version.min(2), &queue.handle(), ())).collect();
    let mut rates = Rates(0);
    if !outputs.is_empty() { queue.roundtrip(&mut rates).ok()?; }
    (rates.0 > 0).then(|| (rates.0 as u32 + 500) / 1000)
}

pub fn present(opts: &WindowOptions, stream: Option<&std::path::Path>, guest_done: Option<&std::sync::mpsc::Receiver<()>>, mangohud: Option<bool>, package: Option<&str>,
    loading: Option<crate::loader::Loading>) -> Result<WindowReport, String> {
    let mut t0 = Instant::now();
    let frame = std::cell::Cell::new(match &loading {
        Some(l) => crate::loader::turned(l.app.as_ref(), (opts.width, opts.height)),
        None => stream.and_then(published_size).unwrap_or((opts.width, opts.height)),
    });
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
        state.can_minimize = wm_base.version() < 5; // the others say so themselves
        state.wm_base = Some(wm_base);
        if let Some(path) = std::env::var_os("ALR_PRESENT_TRACE") {
            state.presentation_trace = Some(File::create_new(path)
                .map_err(|e| format!("create presentation trace: {e}"))?);
        }
        if state.presentation_trace.is_some() || std::env::var_os("ALR_PRESENT_STATS").is_some()
            || std::env::var("ALR_WINDOW_PACE").as_deref() == Ok("1") {
            state.presentation = globals.bind::<WpPresentation, _, _>(&qh, 1..=1, ()).ok();
        }
        state.viewporter = globals.bind::<WpViewporter, _, _>(&qh, 1..=1, ()).ok();
        state.streamed = stream.is_some();
        if state.streamed { state.cursor_shapes = globals.bind(&qh, 1..=1, ()).ok(); }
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

    // A floating window's first configure carries the compositor's default size (e.g. 1600x900),
    // which would override the phone-shaped size below. Later configures (user resizes, tiling) apply.
    state.default_size = state.pending_size.take();

    let (mut w, mut h) = window_size(frame.get());
    state.surface_size = (w, h); // pointer positions are scaled from this to the frame
    if stream.is_some() { state.ask_size(&toplevel, (w, h)); }
    let subs: Option<WlSubcompositor> = if stream.is_some() { globals.bind(&qh, 1..=1, ()).ok() } else { None };
    let mut opening: Option<Opening> = None;
    let mut gave_up = false;
    if let (Some(loading), Some(path)) = (loading, stream) {
        let up = loading.up.clone();
        let mut loader = Loader::new(loading);
        let mut slots = vec![];
        let came = load(&mut loader, up, &mut state, &mut event_queue, (&surface, &toplevel, &shm), &frame, (opts.width, opts.height), (&mut w, &mut h), path, guest_done, &mut slots)?;
        gave_up = !came;
        if let Some(subs) = subs.as_ref().filter(|_| came) { opening = Opening::new(loader, subs, &compositor, &surface, &shm, &qh, (w, h)); }
        for s in slots { destroy_slot(s); }
        t0 = Instant::now();
    }
    if let Some(path) = stream {
        state.image_size = frame.get();
        // What was pressed before the app was there is not for it.
        state.touching = false;
        state.held.clear();
        let (x, y) = state.pointer_at;
        if state.cursor.is_some() { state.set_cursor(x as f64, y as f64); }
        state.input = Some(File::options().append(true).open(path.with_file_name("input.events"))
            .map_err(|e| format!("open input stream: {e}"))?);
    }
    if let (true, Some(package)) = (stream.is_some(), package) {
        let mut c = Controls::load(package, frame.get().0, frame.get().1);
        if c.profile.items.is_empty() { c.ui.say("F1 sets up keyboard and controller"); }
        c.ui.log.on = crate::config::on("ALR_LOG_HUD");
        c.ui.fps = mangohud;
        c.gestures.on = crate::config::on("ALR_GESTURES");
        state.controls = Some(c);
        state.edges = stream.map(|p| p.with_file_name("window.edges"));
        state.constraints = globals.bind(&qh, 1..=1, ()).ok();
        state.relative = globals.bind(&qh, 1..=1, ()).ok();
    }
    // MangoHud needs a Vulkan swapchain; without the overlay (or if this fails) frames use wl_shm.
    let mut hud = mangohud == Some(true) && stream.is_some();
    let mut gpu = if hud {
        use crate::gpu_present::GpuPresenter;
        // SAFETY: `conn` and `surface` outlive the presenter, which is dropped before teardown.
        match unsafe { GpuPresenter::new(conn.backend().display_ptr().cast(), surface.id().as_ptr().cast(),
            frame.get(), (w, h), state.keyboard.is_some()) } {
            Ok(g) => Some(g),
            Err(e) => { eprintln!("alr: MangoHud overlay off: {e}"); None }
        }
    } else { None };
    // The Vulkan driver may create its own viewport, and a surface can only have one.
    let mut viewport: Option<WpViewport> = if gpu.is_some() { None } else {
        state.viewporter.as_ref().map(|vp| vp.get_viewport(&surface, &qh, ()))
    };
    let mut overlay = if state.controls.is_some() {
        subs.as_ref().map(|s| Overlay::new(s, &compositor, &surface, &qh))
    } else { None };
    let mut pad = Gamepad::default();
    let mut asking = false;
    let mut resize_configured: Option<[i32; 2]> = None;
    if std::env::var_os("ALR_WINDOW_DEBUG").is_some() {
        eprintln!("alr-window: shm formats {:?}", state.shm_formats);
    }

    // Reuse a released shm buffer of the same size, and render straight into
    // its mmap so no per-frame output allocation or write syscall is needed.
    let acquire_frame = |shm: &WlShm,
                         qh: &QueueHandle<State>,
                         free: &mut Vec<ShmSlot>,
                         w: i32,
                         h: i32,
                         image: Option<&[u8]>|
     -> Result<ShmSlot, String> {
        let mut slot = if let Some(idx) = free
            .iter()
            .position(|s| s.width == w && s.height == h && !s.busy.load(Ordering::Acquire))
        {
            free.swap_remove(idx)
        } else {
            create_shm_slot(shm, qh, w, h)?
        };
        if let Some(rgba) = image {
            scale_image_full(slot.pixels(), w, h, frame.get().0, frame.get().1, rgba);
        } else {
            render_frame(slot.pixels(), w, h, &opts.title, &opts.draw_ops);
        }
        Ok(slot)
    };

    fn recycle(free: &mut Vec<ShmSlot>, slot: ShmSlot, max: usize) {
        free.push(slot);
        while free.len() > max {
            let idx = free
                .iter()
                .position(|s| !s.busy.load(Ordering::Acquire))
                .unwrap_or(0);
            let old = free.swap_remove(idx);
            destroy_slot(old);
        }
    }

    let direct_format = if state.shm_formats.contains(&(wayland_client::protocol::wl_shm::Format::Xbgr8888 as u32)) {
        Some(wayland_client::protocol::wl_shm::Format::Xbgr8888)
    } else if state.shm_formats.contains(&(wayland_client::protocol::wl_shm::Format::Abgr8888 as u32)) {
        Some(wayland_client::protocol::wl_shm::Format::Abgr8888)
    } else {
        None
    };
    let direct_enabled = std::env::var("ALR_WINDOW_DIRECT").map(|v| v != "0").unwrap_or(true);
    let direct_capable = direct_enabled && stream.is_some() && direct_format.is_some() && state.viewporter.is_some();
    if std::env::var_os("ALR_WINDOW_DEBUG").is_some() {
        eprintln!("alr-window: direct={} format={:?} viewporter={}",
            direct_capable, direct_format, viewport.is_some());
    }
    let mut free: Vec<ShmSlot> = Vec::new();
    let mut file_slots: Vec<FileSlot> = Vec::new();
    let mut read_buf = vec![0u8; (frame.get().0.max(0) as usize * frame.get().1.max(0) as usize * 4).max(1)];
    let mut frame_watch = stream.and_then(watch_frame_file);
    let mut image_ready = stream.is_some();
    let mut have_image = false;
    let mut direct_active = direct_capable;
    let mut poll_stamp: Option<(u64, std::time::SystemTime)> = None;
    let mut gpu_shown = Instant::now();
    let mut gpu_retry = false;
    let mut current = if direct_active || gpu.is_some() {
        None
    } else {
        Some(acquire_frame(&shm, &qh, &mut free, w, h, None)?)
    };
    let mut shown_size: Option<(i32, i32)> = None;
    let paced = std::env::var("ALR_WINDOW_PACE").as_deref() == Ok("1");
    let mut last_commit = Instant::now();
    let mut frames = 0u32;
    // ALR_FPS_LOG=1: print the presented frame rate once a second (stderr, "alr-fps: N").
    // From a thread of its own: stderr may be a file, and a write to one can wait for the disk.
    let fps_log = (std::env::var("ALR_FPS_LOG").as_deref() == Ok("1")).then(|| {
        let (tx, rx) = std::sync::mpsc::channel::<f32>();
        std::thread::spawn(move || rx.iter().for_each(|fps| eprintln!("alr-fps: {fps:.1}")));
        tx
    });
    let (mut fps_t, mut fps_f) = (Instant::now(), 0u32);
    let mut teardown_error: Option<String> = None;
    let mut gestures = state.controls.as_ref().is_some_and(|c| c.gestures.on);
    let deadline = Instant::now() + Duration::from_secs_f32(opts.seconds.max(0.2));
    while Instant::now() < deadline && !state.close_requested && !gave_up {
        if let Some(log) = fps_log.as_ref().filter(|_| fps_t.elapsed() >= Duration::from_secs(1)) {
            let dt = fps_t.elapsed().as_secs_f32();
            let _ = log.send((frames - fps_f) as f32 / dt);
            fps_t = Instant::now();
            fps_f = frames;
        }
        if let Some(done) = guest_done {
            if !matches!(done.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)) { break; }
        }
        if let Some(err) = state.trace_error.take() {
            teardown_error = Some(err);
            break;
        }
        let mut dirty = false;
        // Reap buffers the compositor has released.
        {
            let mut i = 0;
            while i < file_slots.len() {
                if !file_slots[i].busy.load(Ordering::Acquire) {
                    let slot = file_slots.swap_remove(i);
                    destroy_file_slot(slot);
                } else {
                    i += 1;
                }
            }
        }
        // Without an inotify watch (unavailable or lost), poll the frame file.
        if frame_watch.is_none() && !image_ready {
            if let Some(path) = stream {
                let stamp = frame_file_stamp(path);
                if stamp.is_some() && stamp != poll_stamp {
                    image_ready = true;
                }
            }
        }
        let held = state.settle(&toplevel, &surface);
        // The app turned its screen: the window turns with it.
        if let Some(size) = stream.filter(|_| image_ready).and_then(published_size).filter(|s| *s != frame.get()) {
            frame.set(size);
            state.image_size = size;
            if let Some(c) = state.controls.as_mut() { c.set_frame(size.0, size.1); }
            state.flush_controls();
            read_buf.resize(size.0 as usize * size.1 as usize * 4, 0);
            (w, h) = window_size(size);
            state.surface_size = (w, h);
            state.pending_size = None;
            state.ask_size(&toplevel, (w, h));
            if gpu.take().is_some() {
                // SAFETY: as above; the old presenter is gone.
                match unsafe { crate::gpu_present::GpuPresenter::new(conn.backend().display_ptr().cast(),
                    surface.id().as_ptr().cast(), size, (w, h), state.keyboard.is_some()) } {
                    Ok(g) => gpu = Some(g),
                    Err(e) => { eprintln!("alr: MangoHud overlay off: {e}"); direct_active = false; }
                }
            }
        }
        if state.home_until.is_some() {
            let asked = stream.is_some_and(|p| std::fs::remove_file(p.with_file_name("window.home")).is_ok());
            state.go_home |= asked;
            if asked || state.home_until.is_some_and(|t| Instant::now() > t) { state.home_until = None; }
        }
        if std::mem::take(&mut state.go_home) { state.home(&toplevel); }
        // Some desktops take the request and do nothing. A minimised window has no keyboard.
        if state.focused && state.away.is_some_and(|t| t.elapsed() > Duration::from_millis(600)) {
            state.here();
            state.cannot_minimize();
        }
        if let (Some(on), Some(package)) = (state.controls.as_ref().map(|c| c.gestures.on).filter(|on| *on != gestures), package) {
            gestures = on;
            if let Err(e) = crate::config::set(package, &[("gestures", if on { "true" } else { "false" })]) {
                eprintln!("alr: gestures: {e}");
            }
        }
        // F1 turned the frame rate overlay on or off: the other way of showing frames takes over.
        if let Some(on) = state.controls.as_ref().and_then(|c| c.ui.fps).filter(|on| *on != hud && state.configured) {
            hud = on;
            if on {
                if let Some(vp) = viewport.take() { vp.destroy(); }
                // SAFETY: as above.
                match unsafe { crate::gpu_present::GpuPresenter::new(conn.backend().display_ptr().cast(),
                    surface.id().as_ptr().cast(), frame.get(), (w, h), state.keyboard.is_some()) } {
                    Ok(g) => gpu = Some(g),
                    Err(e) => {
                        eprintln!("alr: MangoHud overlay off: {e}");
                        hud = false;
                        if let Some(c) = state.controls.as_mut() {
                            c.ui.fps = Some(false);
                            c.ui.say("The frame rate overlay did not start");
                        }
                    }
                }
            } else { gpu = None; }
            if gpu.is_none() {
                viewport = state.viewporter.as_ref().map(|vp| vp.get_viewport(&surface, &qh, ()));
                direct_active = direct_capable;
                shown_size = None;
            }
            image_ready = true;
            if let Some(package) = package.filter(|_| hud == on) {
                if let Err(e) = crate::config::set(package, &[("mangohud", if on { "true" } else { "false" })]) {
                    eprintln!("alr: frame rate overlay: {e}");
                }
            }
        }
        if gpu.is_some() {
            if let Some((nw, nh)) = state.pending_size.take() {
                let size = (nw.max(160), nh.max(120));
                if size != (w, h) {
                    (w, h) = size;
                    state.surface_size = size;
                    resize_configured = Some([w, h]);
                    if let Some(g) = gpu.as_mut() { g.resize(w, h); }
                    gpu_retry = true;
                }
            }
        }
        if let (Some(g), Some(path), true) = (gpu.as_mut(), stream, state.configured) {
            let fresh = image_ready && (!paced || pace_ready(state.timing.pending, last_commit.elapsed()));
            // Redraw an idle app twice a second so the overlay's clock and sensors stay live.
            // These redraws are not counted as app frames.
            let idle = have_image && gpu_shown.elapsed() >= Duration::from_millis(500);
            let result = (|| {
                let mut new = false;
                if fresh {
                    let stamp = frame_file_stamp(path);
                    new = g.load(path)?;
                    image_ready = false;
                    have_image |= new;
                    if frame_watch.is_none() { poll_stamp = stamp; }
                }
                if !new && !gpu_retry && !idle { return Ok(()); }
                if new {
                    if let Some(p) = &state.presentation {
                        p.feedback(&surface, &qh, ());
                        state.timing.feedback_created();
                    }
                }
                gpu_retry = !g.present()?;
                gpu_shown = Instant::now();
                if new {
                    frames += 1;
                    last_commit = Instant::now();
                }
                Ok::<(), String>(())
            })();
            if let Err(e) = result {
                eprintln!("alr: MangoHud overlay off: {e}");
                gpu = None;
                direct_active = false;
                image_ready = true;
            }
        }
        if image_ready && !direct_active && gpu.is_none() {
            image_ready = false;
            if let Some(path) = stream {
                if let Ok(mut source) = File::open(path) {
                    if source.read_exact(&mut read_buf).is_ok() {
                        have_image = true;
                        dirty = true;
                        if frame_watch.is_none() {
                            poll_stamp = source.metadata().ok().as_ref().and_then(frame_stamp);
                        }
                    }
                }
            }
        }
        if let Some((nw, nh)) = state.pending_size.take() {
            let size = (nw.max(160), nh.max(120));
            if size != (w, h) {
                (w, h) = size;
                state.surface_size = size;
                resize_configured = Some([w, h]);
                if direct_active {
                    if let Some(vp) = &viewport {
                        vp.set_destination(w, h);
                    }
                    image_ready = true;
                } else {
                    dirty = true;
                }
            }
        }
        if gpu.is_none() && direct_active && image_ready && state.configured && file_slots.len() < 6
            && (!paced || pace_ready(state.timing.pending, last_commit.elapsed())) {
            if let (Some(path), Some(format)) = (stream, direct_format) {
                let mut opened = None;
                if let Ok(file) = File::options().read(true).write(true).open(path) {
                    let len = file.metadata().map(|m| m.len()).unwrap_or(0) as usize;
                    let expected = frame.get().0 as usize * frame.get().1 as usize * 4;
                    // A native buffer shown in place ends on a page boundary.
                    if len >= expected && len - expected < 4096 {
                        // FrameFile.java waits for this lock before the app draws into the buffer again.
                        unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB); }
                        if let Ok(fd) = file.try_clone() {
                            let fd: OwnedFd = fd.into();
                            let pool = shm.create_pool(fd.as_fd(), expected as i32, &qh, ());
                            let busy = Arc::new(AtomicBool::new(true));
                            let buffer = pool.create_buffer(
                                0,
                                frame.get().0,
                                frame.get().1,
                                frame.get().0 * 4,
                                format,
                                &qh,
                                busy.clone(),
                            );
                            opened = Some(FileSlot {
                                file,
                                pool,
                                buffer,
                                busy,
                            });
                        }
                    }
                }
                if let Some(slot) = opened {
                    if frame_watch.is_none() {
                        poll_stamp = slot.file.metadata().ok().as_ref().and_then(frame_stamp);
                    }
                    if let Some(vp) = &viewport {
                        vp.set_destination(w, h);
                    }
                    surface.attach(Some(&slot.buffer), 0, 0);
                    surface.damage(0, 0, w, h);
                    if let Some(p) = &state.presentation {
                        p.feedback(&surface, &qh, ());
                        state.timing.feedback_created();
                    }
                    surface.commit();
                    frames += 1;
                    if paced { last_commit = Instant::now(); }
                    file_slots.push(slot);
                    image_ready = false;
                } else {
                    // Direct buffer setup failed: fall back to the read/render path.
                    image_ready = true;
                    direct_active = false;
                    if let Some(vp) = &viewport {
                        vp.set_destination(-1, -1);
                    }
                    // Retry this publication through the CPU path before committing.
                    continue;
                }
            }
        }
        if !direct_active && gpu.is_none() {
            if dirty {
                if let Some(old) = current.take() {
                    recycle(&mut free, old, MAX_FREE_BUFFERS);
                }
                let image = if stream.is_some() && have_image { Some(&read_buf[..]) } else { None };
                current = Some(acquire_frame(&shm, &qh, &mut free, w, h, image)?);
                shown_size = None;
            }
            if state.configured && shown_size != Some((w, h)) {
                if let Some(slot) = current.as_ref() {
                    slot.busy.store(true, Ordering::Release);
                    surface.attach(Some(&slot.buffer), 0, 0);
                    surface.damage(0, 0, w, h);
                    if let Some(p) = &state.presentation {
                        p.feedback(&surface, &qh, ());
                        state.timing.feedback_created();
                    }
                    surface.commit();
                    frames += 1;
                    shown_size = Some((w, h));
                }
            }
        }
        if state.pending_size.is_none() { state.pending_size = held; }
        let focused = state.focused;
        if let Some(c) = state.controls.as_mut() {
            use crate::controls::gamepad::Event::{Connected, Disconnected};
            for e in pad.read() {
                // Another window's controller input is not ours.
                if focused || matches!(e, Connected(_) | Disconnected) { c.pad_event(e); }
            }
            if overlay.is_some() {
                crate::packages::window_open(state.configured);
                let question = crate::packages::asked();
                if question.is_some() != asking { asking = question.is_some(); state.touch(3); state.release_keys(); }
                let c = state.controls.as_mut().unwrap();
                c.ask(question);
                if let Some((id, yes)) = c.ui.answer.take() { crate::packages::answer(id, yes); }
            }
            let c = state.controls.as_mut().unwrap();
            c.tick();
            if let (true, Some(o)) = (state.configured, overlay.as_mut()) {
                if let Err(e) = o.update(c, &shm, &qh, (w, h)) {
                    eprintln!("alr: controls overlay off: {e}");
                    overlay.take().unwrap().destroy();
                }
            }
            state.flush_controls();
            state.sync_capture(&surface, &qh);
        }
        if opening.as_mut().is_some_and(|o| !o.step(&shm, &qh, (w, h), frames > 0)) { opening.take().unwrap().destroy(); }
        if let Err(e) = event_queue.flush() {
            teardown_error = Some(format!("Wayland flush failed: {e}"));
            break;
        }

        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let max_wait = if stream.is_some() && frame_watch.is_none() { 4 }
            else if opening.is_some() || state.controls.as_ref().is_some_and(|c| c.busy()) { 8 } else { 20 };
        let timeout_ms = remaining.as_millis().clamp(1, max_wait) as i32;
        let mut guard = event_queue.prepare_read();
        let wayland_fd = guard.as_ref().map(|g| g.connection_fd().as_raw_fd()).unwrap_or(-1);
        let inotify_fd = frame_watch.as_ref().map(|(fd, _)| *fd).unwrap_or(-1);
        if wayland_fd >= 0 || inotify_fd >= 0 {
            let mut fds = [
                libc::pollfd { fd: wayland_fd, events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: inotify_fd, events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: pad.fd(), events: libc::POLLIN, revents: 0 },
            ];
            let n = unsafe { libc::poll(fds.as_mut_ptr(), 3, timeout_ms) };
            if n < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() != std::io::ErrorKind::Interrupted {
                    teardown_error = Some(format!("Wayland poll failed: {err}"));
                    break;
                }
            } else if n > 0 {
                if wayland_disconnected(fds[0].revents) {
                    teardown_error = Some("Wayland connection lost".into());
                    break;
                }
                if fds[0].revents & libc::POLLIN != 0 {
                    if let Some(g) = guard.take() {
                        use wayland_client::backend::WaylandError;
                        match g.read() {
                            Ok(_) => {}
                            Err(WaylandError::Io(e)) if matches!(e.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => {}
                            Err(e) => {
                                teardown_error = Some(format!("Wayland read failed: {e}"));
                                break;
                            }
                        }
                    }
                }
                if inotify_fd >= 0 && fds[1].revents != 0 {
                    if let Some((_, name)) = frame_watch.as_ref() {
                        let (ready, alive) = drain_frame_events(inotify_fd, name);
                        if ready {
                            image_ready = true;
                        }
                        if !alive || (fds[1].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
                            if let Some((fd, _)) = frame_watch.take() {
                                unsafe { libc::close(fd); }
                            }
                        }
                    }
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(timeout_ms as u64));
        }
        if let Err(e) = event_queue.dispatch_pending(&mut state) {
            teardown_error = Some(format!("Wayland dispatch failed: {e}"));
            break;
        }
    }

    if let Some((fd, _)) = frame_watch.take() {
        unsafe { libc::close(fd); }
    }
    if std::env::var_os("ALR_WINDOW_DEBUG").is_some() {
        eprintln!("alr-window: exit elapsed={:?} deadline_passed={} close_requested={}",
            t0.elapsed(), Instant::now() >= deadline, state.close_requested);
    }
    state.touch(3);
    state.release_keys();
    if let Some(mut c) = state.controls.take() {
        c.release();
        c.save_if_used();
        state.controls = Some(c);
        state.flush_controls();
        state.controls = None;
    }
    state.sync_capture(&surface, &qh);
    crate::packages::window_open(false);
    if let Some(o) = overlay.take() { o.destroy(); }
    if let Some(o) = opening.take() { o.destroy(); }
    let configured = state.configured;
    let keyboard_bound = state.keyboard.is_some();
    let stride = w * 4;
    // Release input devices before tearing down the surface so the compositor
    // never sees them outlive the xdg toplevel.
    if let Some(k) = state.keyboard.take() {
        if k.version() >= 3 { k.release(); }
    }
    if let Some(p) = state.pointer.take() {
        if p.version() >= 3 { p.release(); }
    }
    state.input = None;
    let used_gpu = gpu.is_some();
    drop(gpu);
    if let Some(vp) = viewport {
        vp.destroy();
    }
    toplevel.destroy();
    xdg_surface.destroy();
    surface.destroy();
    if let Some(slot) = current.take() {
        destroy_slot(slot);
    }
    for slot in free.drain(..) {
        destroy_slot(slot);
    }
    for slot in file_slots.drain(..) {
        destroy_file_slot(slot);
    }
    // Clean up local resources first, then flush the destroys. If the loop
    // already failed, avoid waiting on another roundtrip against a dead socket;
    // otherwise a teardown disconnect is also a presenter failure.
    let teardown_result = if teardown_error.is_none() {
        event_queue
            .roundtrip(&mut state)
            .map_err(|e| format!("Wayland teardown roundtrip failed: {e}"))
            .and_then(|_| {
                event_queue
                    .flush()
                    .map_err(|e| format!("Wayland teardown flush failed: {e}"))
            })
    } else {
        let _ = event_queue.flush();
        Ok(())
    };
    if let Some(e) = teardown_error {
        return Err(e);
    }
    teardown_result?;

    let interval_stats = state.timing.interval_stats();
    let stats_present = state.presentation.is_some();
    Ok(WindowReport {
        ok: configured && frames > 0,
        display,
        title: opts.title.clone(),
        width: w,
        height: h,
        stride,
        configured,
        frames_committed: frames,
        frames_presented: state.presentation.as_ref().map(|_| state.timing.shown),
        frames_discarded: state.presentation.as_ref().map(|_| state.timing.discarded),
        presented_fps: state.timing.fps(),
        presented_interval_samples: stats_present
            .then(|| interval_stats.as_ref().map_or(0, |s| s.samples)),
        presented_p50_ms: interval_stats.as_ref().map(|s| s.p50_ms),
        presented_p95_ms: interval_stats.as_ref().map(|s| s.p95_ms),
        presented_p99_ms: interval_stats.as_ref().map(|s| s.p99_ms),
        presented_max_interval_ms: interval_stats.as_ref().map(|s| s.max_interval_ms),
        presented_hitches_over_20ms: stats_present.then(|| interval_stats.as_ref().map_or(0, |s| s.hitches_over_20ms)),
        presented_hitches_over_33ms: stats_present.then(|| interval_stats.as_ref().map_or(0, |s| s.hitches_over_33ms)),
        presented_pending_feedback: stats_present.then(|| state.timing.pending),
        duration_ms: t0.elapsed().as_millis() as u64,
        mode: if used_gpu { "xdg-shell toplevel with Vulkan swapchain (MangoHud)" }
            else if direct_active { "xdg-shell toplevel with direct wl_shm and viewporter" }
            else { "xdg-shell toplevel with wl_shm ARGB8888 buffer (rendered locally)" }.into(),
        compositor: state.compositor.is_some(),
        shm: state.shm.is_some(),
        xdg_wm_base: state.wm_base.is_some(),
        seat: state.seat.is_some(),
        keyboard_bound,
        keys_received: state.keys_received,
        last_key: state.last_key,
        resize_configured,
        draw_ops: opts.draw_ops.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrong_guess_of_the_size_is_corrected() {
        let dir = std::env::temp_dir().join(format!("alr-first-size-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let frame = dir.join("frame.rgba");
        assert_eq!(first_size(&frame, (720, 1600)), None, "nothing known yet");
        std::fs::write(&frame, [0]).unwrap();
        assert_eq!(first_size(&frame, (720, 1600)), Some((720, 1600)), "a picture, and no word of another size");
        std::fs::write(dir.join("frame.size"), "1600x720\n").unwrap();
        assert_eq!(first_size(&frame, (720, 1600)), Some((1600, 720)));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn feedback_counts_intervals_without_discarded_frames() {
        let mut t = PresentationTiming::default();
        assert_eq!(t.fps(), None);
        t.presented(20_000_000);
        t.discarded += 1;
        assert_eq!(t.fps(), None);
        t.presented(40_000_000);
        assert_eq!(t.fps(), Some(50.0));
    }

    #[test]
    fn presented_intervals_report_percentiles_and_hitches() {
        let mut t = PresentationTiming::default();
        t.feedback_created();
        let mut ts = 1_000_000_000u64;
        t.presented(ts);
        let intervals_ms = [10, 10, 10, 10, 10, 10, 10, 10, 10, 15, 20, 30, 40];
        for ms in intervals_ms {
            ts += ms * 1_000_000;
            t.feedback_created();
            t.presented(ts);
        }
        let s = t.interval_stats().expect("intervals recorded");
        assert_eq!(s.samples, intervals_ms.len() as u64);
        assert_eq!(s.p50_ms, 10.0);
        assert_eq!(s.p95_ms, 40.0);
        assert_eq!(s.p99_ms, 40.0);
        assert_eq!(s.max_interval_ms, 40.0);
        assert_eq!(s.hitches_over_20ms, 2, "30 ms and 40 ms intervals");
        assert_eq!(s.hitches_over_33ms, 1, "only 40 ms exceeds 33 ms");
        assert_eq!(t.pending, 0);
        assert_eq!(t.discarded, 0);
        assert_eq!(t.shown, intervals_ms.len() as u64 + 1);
    }

    #[test]
    fn interval_samples_are_bounded() {
        let mut t = PresentationTiming::default();
        let mut ts = 0u64;
        let total = MAX_INTERVAL_SAMPLES as u64 + 100;
        for _ in 0..=total {
            ts += 16_000_000;
            t.presented(ts);
        }
        assert_eq!(t.intervals.len(), MAX_INTERVAL_SAMPLES);
        assert_eq!(t.interval_stats().unwrap().samples, MAX_INTERVAL_SAMPLES as u64);
        assert_eq!(t.shown, total + 1);
        assert_eq!(t.timed, total + 1);
    }

    #[test]
    fn zero_and_out_of_order_timestamps_are_ignored_safely() {
        let mut t = PresentationTiming::default();
        t.feedback_created();
        t.presented(0);
        assert_eq!(t.shown, 1);
        assert_eq!(t.timed, 0);
        assert_eq!(t.first, None);
        assert_eq!(t.pending, 0);
        assert!(t.interval_stats().is_none());

        t.presented(2_000_000_000);
        t.presented(0);
        t.presented(1_000_000_000); // out of order earlier than last
        t.presented(2_000_000_000); // duplicate
        assert!(t.intervals.is_empty(), "no bogus zero or negative intervals");
        assert_eq!(t.first, Some(2_000_000_000));
        assert_eq!(t.last, 2_000_000_000);
        assert_eq!(t.timed, 1);

        t.presented(2_016_000_000);
        let s = t.interval_stats().expect("valid forward interval");
        assert_eq!(s.samples, 1);
        assert_eq!(s.p50_ms, 16.0);
        assert_eq!(s.p95_ms, 16.0);
        assert_eq!(s.p99_ms, 16.0);
        assert_eq!(t.timed, 2);
        assert_eq!(t.fps(), Some(62.5));
    }

    #[test]
    fn pending_and_discarded_feedback_are_tracked() {
        let mut t = PresentationTiming::default();
        t.feedback_created();
        t.feedback_created();
        assert_eq!(t.pending, 2);
        t.discarded_feedback();
        assert_eq!(t.discarded, 1);
        assert_eq!(t.pending, 1);
        t.presented(5_000_000);
        assert_eq!(t.pending, 0);
        assert_eq!(t.discarded, 1);
        assert!(t.intervals.is_empty());
        // Extra events without a pending request must not underflow.
        t.discarded_feedback();
        t.presented(6_000_000);
        assert_eq!(t.pending, 0);
        assert_eq!(t.discarded, 2);
        assert_eq!(t.shown, 2);
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "alr-window-test-{}-{}-{}",
            tag,
            std::process::id(),
            n
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn inotify_watch_reports_renamed_frame() {
        let dir = temp_dir("watch");
        let frame = dir.join("frame.rgba");
        let Some((fd, name)) = watch_frame_file(&frame) else {
            // inotify unavailable: caller falls back to polling.
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };
        let tmp = dir.join("frame.tmp");
        std::fs::write(&tmp, b"abcd").unwrap();
        std::fs::rename(&tmp, &frame).unwrap();
        let mut ready = false;
        for _ in 0..50 {
            let (r, alive) = drain_frame_events(fd, &name);
            assert!(alive);
            if r {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        unsafe { libc::close(fd); }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(ready, "expected IN_MOVED_TO for frame.rgba");
    }

    #[test]
    fn drain_reports_dead_watch_on_ignored_and_bad_fd() {
        // Synthetic inotify_event with IN_IGNORED through a pipe.
        let mut fds = [-1i32; 2];
        assert_eq!(unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK) }, 0);
        let mut ev = [0u8; 16];
        ev[0..4].copy_from_slice(&1u32.to_ne_bytes()); // wd
        ev[4..8].copy_from_slice(&libc::IN_IGNORED.to_ne_bytes());
        let written = unsafe { libc::write(fds[1], ev.as_ptr() as *const libc::c_void, ev.len()) };
        assert_eq!(written, 16);
        let (ready, alive) = drain_frame_events(fds[0], b"frame");
        assert!(!ready);
        assert!(!alive, "IN_IGNORED must mark the watch lost");
        unsafe {
            libc::close(fds[0]);
            libc::close(fds[1]);
        }
        let (ready, alive) = drain_frame_events(-1, b"frame");
        assert!(!ready);
        assert!(!alive, "read error other than EAGAIN must mark the watch lost");
    }

    #[test]
    fn wayland_poll_and_pacing() {
        assert!(!wayland_disconnected(libc::POLLIN));
        for flag in [libc::POLLHUP, libc::POLLERR, libc::POLLNVAL] {
            assert!(wayland_disconnected(flag | libc::POLLIN));
        }
        assert!(pace_ready(0, Duration::ZERO));
        assert!(!pace_ready(1, Duration::from_millis(20)));
        assert!(pace_ready(1, Duration::from_millis(50)));
    }

    #[test]
    fn watch_unavailable_when_dir_missing() {
        let dir = temp_dir("missing");
        let frame = dir.join("frame.rgba");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(watch_frame_file(&frame).is_none());
    }

    #[test]
    fn keys_go_to_the_editor_the_controls_or_the_app() {
        use crate::controls::{Item, Kind, Profile};
        let dir = temp_dir("controls");
        let path = dir.join("input.events");
        let items = vec![Item { keys: vec![36], ..Item::new(Kind::Tap, 0.5, 0.5) }];
        let mut state = State {
            input: Some(File::create(&path).unwrap()), surface_size: (100, 100), image_size: (200, 200),
            controls: Some(Controls::new(Profile { items, ..Profile::default() }, None, 200, 200)),
            ..State::default()
        };
        let mut sent = |state: &mut State, code, down| {
            let from = std::fs::read(&path).unwrap().len();
            state.input_key(code, down);
            std::fs::read(&path).unwrap()[from..].chunks(6).map(|r| (r[0], r[1])).collect::<Vec<_>>()
        };
        assert_eq!(sent(&mut state, 36, true), [(2, 0x10)], "J presses the button on screen");
        assert_eq!(sent(&mut state, 60, true), [(2, 0x11)], "F2 lifts it");
        assert_eq!(sent(&mut state, 36, false), []);
        assert_eq!(sent(&mut state, 36, true), [(1, 0)], "and J types");
        assert_eq!(sent(&mut state, 61, true), [], "F3 is not for the app");
        assert_eq!(sent(&mut state, 61, false), []);
        assert!(state.controls.as_ref().unwrap().ui.log.on, "it shows the log");
        assert_eq!(sent(&mut state, 59, true), [(1, 1)], "F1 opens the editor and releases J");
        assert_eq!(sent(&mut state, 30, true), [], "the app hears nothing meanwhile");
        assert_eq!(sent(&mut state, 59, true), []);
        assert_eq!(sent(&mut state, 30, true), [(1, 0)]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn frame_stamp_changes_after_rewrite() {
        let dir = temp_dir("stamp");
        let frame = dir.join("frame.rgba");
        assert!(frame_file_stamp(&frame).is_none());
        std::fs::write(&frame, b"abcd").unwrap();
        let first = frame_file_stamp(&frame).expect("stamp after write");
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&frame, b"efgh").unwrap();
        let second = frame_file_stamp(&frame).expect("stamp after rewrite");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(first.0, second.0);
        assert_ne!(first, second, "rewrite must change mtime stamp");
    }

    /// Needs a Wayland compositor and a GPU: streams synthetic frames through the MangoHud path.
    /// `cargo test -p alr mangohud_overlay -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn mangohud_overlay_presents_streamed_frames() {
        let dir = std::env::temp_dir().join(format!("alr-mangohud-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("frame.rgba");
        std::fs::write(dir.join("input.events"), b"").unwrap();
        let (w, h) = (1600usize, 900usize);
        let publish = move |n: usize, path: &std::path::Path| {
            let mut px = vec![255u8; w * h * 4];
            for (i, p) in px.chunks_exact_mut(4).enumerate() {
                // Red top half, blue bottom half, and a moving white bar.
                let y = i / w;
                let c = if y.abs_diff((n * 16) % h) < 8 { [255; 3] } else if y < h / 2 { [160, 0, 0] } else { [0, 0, 160] };
                p[..3].copy_from_slice(&c);
            }
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, px).unwrap();
            std::fs::rename(tmp, path).unwrap();
        };
        publish(0, &path);
        assert!(crate::gpu_present::prepare_mangohud().is_some(), "MangoHud is not installed");
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let feed = { let path = path.clone(); std::thread::spawn(move || {
            let (mut n, start) = (1, Instant::now());
            // Stop publishing after ~5 s so the idle redraw path runs too.
            while start.elapsed().as_secs() < 5 && matches!(stopped.recv_timeout(Duration::from_millis(33)), Err(std::sync::mpsc::RecvTimeoutError::Timeout)) {
                publish(n, &path);
                n += 1;
            }
        }) };
        let report = present(&WindowOptions { title: "ALR overlay test".into(), width: w as i32, height: h as i32,
            seconds: 8.0, draw_ops: vec![] }, Some(&path), None, Some(true), None, None);
        drop(stop);
        feed.join().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let report = report.unwrap();
        eprintln!("{report:?}");
        assert!(report.frames_committed > 30);
    }
}

#[cfg(test)]
mod refresh_tests {
    /// Needs a compositor, so it only runs when asked for: cargo test -- --ignored monitor
    #[test]
    #[ignore]
    fn monitor_refresh_is_plausible() {
        let hz = super::monitor_refresh().expect("a compositor with a monitor");
        assert!((24..=1000).contains(&hz), "{hz}");
        eprintln!("monitor: {hz} Hz");
    }
}
