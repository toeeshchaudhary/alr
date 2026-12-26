//! Keyboard, mouse and gamepad controls for touch apps, with an on-screen editor.
//!
//! A profile (one JSON file per app) places items on the app's picture: a stick driven by four keys,
//! taps driven by one key, and a look area driven by the mouse. The engine turns held inputs into
//! touches, one finger per item. It knows nothing about Wayland or files, so it is tested directly.

pub mod gamepad;
pub mod gestures;
pub mod log;
pub mod keys;
mod raster;
pub mod ui;

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Stick, Tap, Look }

/// Positions are fractions of the picture; the radius is a fraction of its shorter side, so a
/// profile survives a different window or frame size.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Item {
    pub kind: Kind,
    pub x: f32,
    pub y: f32,
    pub r: f32,
    /// Stick: up, left, down, right. Tap: its key. Look: the key that captures the mouse.
    #[serde(with = "keys::names")]
    pub keys: Vec<u32>,
    #[serde(with = "keys::name", default)]
    pub pad: u32,
    #[serde(default = "one")]
    pub speed: f32,
}

fn one() -> f32 { 1.0 }
fn yes() -> bool { true }
fn hint_level() -> f32 { 0.7 }

impl Item {
    pub fn new(kind: Kind, x: f32, y: f32) -> Item {
        let (r, keys, pad) = match kind {
            Kind::Stick => (0.13, vec![17, 30, 31, 32], keys::LEFT_STICK),
            Kind::Tap => (0.05, vec![0], 0),
            Kind::Look => (0.2, vec![41], keys::RIGHT_STICK),
        };
        Item { kind, x, y, r, keys, pad, speed: 1.0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PadMode {
    /// The app sees a real controller.
    Controller,
    /// Buttons and sticks press the items on screen.
    Touch,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Profile {
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Opacity of the key hints during play; 0 hides them.
    #[serde(default = "hint_level")]
    pub hints: f32,
    pub pad: PadMode,
    pub items: Vec<Item>,
}

impl Default for Profile {
    fn default() -> Self {
        Profile { enabled: true, hints: hint_level(), pad: PadMode::Controller, items: vec![] }
    }
}

impl Profile {
    /// A starting point for third-person games: stick left, buttons in an arc on the right.
    pub fn action_items() -> Vec<Item> {
        let tap = |x, y, r, key, pad| Item { r, keys: vec![key], pad, ..Item::new(Kind::Tap, x, y) };
        vec![
            Item::new(Kind::Stick, 0.15, 0.74),
            Item { r: 0.22, ..Item::new(Kind::Look, 0.55, 0.4) },
            tap(0.88, 0.80, 0.075, keys::MOUSE_LEFT, 0x133),
            tap(0.78, 0.87, 0.05, 57, 0x130),
            tap(0.77, 0.71, 0.05, 18, 0x134),
            tap(0.85, 0.60, 0.05, 16, 0x139),
            tap(0.94, 0.62, 0.045, 42, 0x131),
        ]
    }

    /// Hand-edited files may hold anything: keep positions on the picture and key lists complete.
    fn repair(&mut self) {
        self.hints = if self.hints.is_finite() { self.hints.clamp(0.0, 1.0) } else { hint_level() };
        self.items.retain(|i| i.x.is_finite() && i.y.is_finite() && i.r.is_finite() && i.speed.is_finite());
        self.items.truncate(MAX_ITEMS);
        for i in &mut self.items {
            i.x = i.x.clamp(0.0, 1.0);
            i.y = i.y.clamp(0.0, 1.0);
            i.r = i.r.clamp(MIN_R, MAX_R);
            i.speed = i.speed.clamp(MIN_SPEED, MAX_SPEED);
            i.keys.resize(if i.kind == Kind::Stick { 4 } else { 1 }, 0);
        }
    }
}

pub const MIN_R: f32 = 0.025;
pub const MAX_R: f32 = 0.35;
pub const MIN_SPEED: f32 = 0.2;
pub const MAX_SPEED: f32 = 4.0;
pub const MAX_ITEMS: usize = 48;

/// One six-byte record for the guest: kind, action, a, b.
pub type Record = (u8, u8, u16, u16);
pub const REC_TOUCH: u8 = 2;
pub const REC_PAD_KEY: u8 = 3;
pub const REC_PAD_AXIS: u8 = 4;
pub const REC_PAD_PRESENT: u8 = 5;

/// Finger 0 is the plain mouse; items use the others. Android tracks at most 16.
const MAX_FINGERS: u8 = 15;
/// A look drag ends when the mouse has been still for this long.
const LOOK_IDLE: Duration = Duration::from_millis(90);
const DEAD_ZONE: f32 = 0.18;

#[derive(Clone, Copy, Debug)]
struct Finger { id: u8, x: f32, y: f32, moved: Instant }

pub struct Controls {
    pub profile: Profile,
    path: Option<PathBuf>,
    /// Size of the app's picture in pixels.
    size: (f32, f32),
    fingers: Vec<Option<Finger>>,
    held: BTreeSet<u32>,
    axes: [f32; 8],
    /// The mouse is captured and turns the camera.
    pub locked: bool,
    pub pad_name: Option<String>,
    last_tick: Instant,
    pub out: Vec<Record>,
    pub ui: ui::Ui,
    pub gestures: gestures::Gestures,
}

impl Controls {
    pub fn new(profile: Profile, path: Option<PathBuf>, w: i32, h: i32) -> Controls {
        let mut c = Controls {
            profile, path, size: (w.max(1) as f32, h.max(1) as f32), fingers: vec![], held: BTreeSet::new(),
            axes: [0.0; 8], locked: false, pad_name: None, last_tick: Instant::now(), out: vec![],
            ui: ui::Ui::default(), gestures: Default::default(),
        };
        c.profile.repair();
        c.reset();
        c
    }

    /// `$XDG_CONFIG_HOME/alr/controls/<package>.json`; a missing file is an empty profile.
    pub fn load(package: &str, w: i32, h: i32) -> Controls {
        let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
        let safe = !package.is_empty() && !package.starts_with('.')
            && package.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_');
        let mut path = base.filter(|_| safe).map(|b| b.join("alr/controls").join(format!("{package}.json")));
        let mut profile = Profile::default();
        if let Some(p) = &path {
            match std::fs::read(p) {
                Ok(bytes) => match serde_json::from_slice(&bytes) {
                    // F2 frees the keys for typing now, not for the next run too.
                    Ok(v) => profile = Profile { enabled: true, ..v },
                    Err(e) => {
                        // Never overwrite a file someone edited by hand and got wrong.
                        eprintln!("alr: controls: {}: {e}; changes will not be saved", p.display());
                        path = None;
                    }
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => { eprintln!("alr: controls: {}: {e}; changes will not be saved", p.display()); path = None; }
            }
        }
        Controls::new(profile, path, w, h)
    }

    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, serde_json::to_vec_pretty(&self.profile)?)?;
            std::fs::rename(&tmp, path)
        };
        if let Err(e) = write() { eprintln!("alr: controls: save {}: {e}", path.display()); }
    }

    /// On exit: keep edits made with the editor still open, without creating empty files.
    pub fn save_if_used(&self) {
        if self.ui.open { self.save(); }
    }

    /// The app's frame turned or changed size; items are placed relative to it.
    pub fn set_frame(&mut self, w: i32, h: i32) {
        self.reset();
        self.size = (w.max(1) as f32, h.max(1) as f32);
    }

    /// Lift every finger. Items may have changed since they were put down.
    pub fn reset(&mut self) {
        for i in 0..self.fingers.len() { self.lift(i); }
        self.fingers = vec![None; self.profile.items.len()];
        self.held.clear();
        self.ui.dirty = true;
    }

    /// Everything a lost focus must undo.
    pub fn release(&mut self) {
        self.reset();
        self.locked = false;
        if self.profile.pad == PadMode::Controller && self.pad_name.is_some() { self.neutral_pad(); }
        self.axes = [0.0; 8];
    }

    /// A touch of the plain mouse, before the app gets it.
    pub fn gesture(&mut self, action: u8, at: (f32, f32), rules: impl FnOnce() -> gestures::Rules) -> gestures::Step {
        let before = self.gestures.hint;
        let step = self.gestures.step(action, at, self.size, Instant::now(), rules);
        self.ui.dirty |= before != self.gestures.hint;
        step
    }

    pub fn playing(&self) -> bool { self.profile.enabled && !self.ui.modal() }

    pub fn set_enabled(&mut self, on: bool) {
        self.release();
        self.profile.enabled = on;
        self.save();
    }

    fn emit(&mut self, id: u8, action: u8, x: f32, y: f32) {
        let clamp = |v: f32, max: f32| v.clamp(0.0, (max - 1.0).min(65535.0)) as u16;
        self.out.push((REC_TOUCH, id << 4 | action, clamp(x, self.size.0), clamp(y, self.size.1)));
    }

    fn put(&mut self, i: usize, x: f32, y: f32) -> bool {
        let used = self.fingers.iter().flatten().fold(1u16, |m, f| m | 1 << f.id);
        let Some(id) = (1..=MAX_FINGERS).find(|id| used & 1 << id == 0) else { return false };
        self.fingers[i] = Some(Finger { id, x, y, moved: Instant::now() });
        self.emit(id, 0, x, y);
        true
    }

    fn slide(&mut self, i: usize, x: f32, y: f32) {
        let Some(f) = &mut self.fingers[i] else { return };
        if (f.x - x).abs() < 0.5 && (f.y - y).abs() < 0.5 { return; }
        (f.x, f.y, f.moved) = (x, y, Instant::now());
        let id = f.id;
        self.emit(id, 2, x, y);
    }

    fn lift(&mut self, i: usize) {
        if let Some(f) = self.fingers[i].take() { self.emit(f.id, 1, f.x, f.y); }
    }

    /// Centre and radius of an item in picture pixels.
    fn place(&self, i: usize) -> (f32, f32, f32) {
        let it = &self.profile.items[i];
        (it.x * self.size.0, it.y * self.size.1, it.r * self.size.0.min(self.size.1))
    }

    fn pad_stick(&self, code: u32) -> (f32, f32) {
        if self.profile.pad != PadMode::Touch { return (0.0, 0.0); }
        let (x, y) = match code {
            keys::LEFT_STICK => (self.axes[0], self.axes[1]),
            keys::RIGHT_STICK => (self.axes[2], self.axes[3]),
            _ => return (0.0, 0.0),
        };
        let len = x.hypot(y);
        if len < DEAD_ZONE { return (0.0, 0.0); }
        // Start from zero at the edge of the dead zone, and never leave the circle.
        let k = ((len - DEAD_ZONE) / (1.0 - DEAD_ZONE)).min(1.0) / len;
        (x * k, y * k)
    }

    fn stick_vector(&self, i: usize) -> (f32, f32) {
        let it = &self.profile.items[i];
        let on = |k: usize| (it.keys[k] != 0 && self.held.contains(&it.keys[k])) as i32 as f32;
        let (x, y) = (on(3) - on(1), on(2) - on(0));
        if x != 0.0 || y != 0.0 {
            let len = x.hypot(y);
            return (x / len, y / len);
        }
        self.pad_stick(it.pad)
    }

    pub fn pressed(&self, i: usize) -> bool { self.fingers.get(i).is_some_and(|f| f.is_some()) }

    /// Put fingers where the held inputs want them.
    fn settle(&mut self) {
        for i in 0..self.profile.items.len() {
            let (cx, cy, r) = self.place(i);
            match self.profile.items[i].kind {
                Kind::Stick => {
                    let (x, y) = self.stick_vector(i);
                    if x == 0.0 && y == 0.0 { self.lift(i); continue; }
                    // Touch the centre first: a floating stick takes its origin from there.
                    if self.fingers[i].is_none() && !self.put(i, cx, cy) { continue; }
                    self.slide(i, cx + x * r, cy + y * r);
                }
                Kind::Tap => {
                    let it = &self.profile.items[i];
                    let down = it.keys[0] != 0 && self.held.contains(&it.keys[0])
                        || it.pad != 0 && self.profile.pad == PadMode::Touch && self.held.contains(&it.pad);
                    if !down { self.lift(i); } else if self.fingers[i].is_none() { self.put(i, cx, cy); }
                }
                Kind::Look => {}
            }
        }
        self.ui.dirty = true;
    }

    /// A key or mouse button. True when a control took it; the app must not see it then.
    pub fn key(&mut self, code: u32, down: bool) -> bool {
        if !self.playing() { return false; }
        // Unless the mouse is captured, it points at things and its buttons are touches.
        if keys::is_mouse(code) && !self.locked && !self.held.contains(&code) { return false; }
        let mut used = false;
        let mut toggle = false;
        for it in &self.profile.items {
            if !it.keys.contains(&code) { continue; }
            used = true;
            toggle |= it.kind == Kind::Look;
        }
        if !used { return false; }
        let fresh = if down { self.held.insert(code) } else { self.held.remove(&code) };
        if fresh && down && toggle {
            self.locked = !self.locked;
            if !self.locked {
                self.held.retain(|c| !keys::is_mouse(*c));
                self.lift_looks();
            }
        }
        if fresh { self.settle(); }
        true
    }

    fn lift_looks(&mut self) {
        for i in 0..self.profile.items.len() {
            if self.profile.items[i].kind == Kind::Look { self.lift(i); }
        }
    }

    /// Captured mouse movement, in window pixels.
    pub fn look(&mut self, dx: f32, dy: f32) {
        if !self.playing() || !self.locked { return; }
        for i in 0..self.profile.items.len() {
            if self.profile.items[i].kind == Kind::Look { self.drag(i, dx, dy); break; }
        }
    }

    fn drag(&mut self, i: usize, dx: f32, dy: f32) {
        let (cx, cy, r) = self.place(i);
        let speed = self.profile.items[i].speed;
        let (x, y) = match self.fingers[i] { Some(f) => (f.x, f.y), None => (cx, cy) };
        let (nx, ny) = (x + dx * speed, y + dy * speed);
        // At the edge the finger lifts and lands on the other side of the centre, like a thumb does.
        if self.fingers[i].is_some() && (nx - cx).hypot(ny - cy) > r { self.lift(i); }
        if self.fingers[i].is_none() {
            let len = dx.hypot(dy).max(0.001);
            let (sx, sy) = (cx - dx / len * r * 0.6, cy - dy / len * r * 0.6);
            if self.put(i, sx, sy) { self.slide(i, sx + dx * speed, sy + dy * speed); }
        } else {
            self.slide(i, nx, ny);
        }
    }

    pub fn pad_event(&mut self, event: gamepad::Event) {
        use gamepad::Event::*;
        match event {
            Connected(name) => {
                self.ui.say(&format!("{name} connected"));
                self.pad_name = Some(name);
                self.announce_pad();
            }
            Disconnected => {
                if self.pad_name.take().is_some() { self.ui.say("Controller disconnected"); }
                self.axes = [0.0; 8];
                self.held.retain(|c| !keys::is_pad(*c));
                self.settle();
                self.out.push((REC_PAD_PRESENT, 0, 0, 0));
            }
            Button(code, down) => {
                if self.ui.open { if down { self.ui_key(code); } return; }
                match self.profile.pad {
                    PadMode::Controller => if let Some(android) = keys::android_pad(code) {
                        self.out.push((REC_PAD_KEY, !down as u8, code as u16, android));
                    },
                    PadMode::Touch => if self.playing() {
                        if down { self.held.insert(code); } else { self.held.remove(&code); }
                        self.settle();
                    },
                }
            }
            Axis(n, v) => {
                self.axes[n] = v;
                if self.ui.open { return; }
                match self.profile.pad {
                    PadMode::Controller => self.out.push((REC_PAD_AXIS, n as u8, (v * 32767.0) as i16 as u16, 0)),
                    PadMode::Touch => if self.playing() { self.settle(); },
                }
            }
        }
    }

    /// Tell the app whether it has a controller. In touch mode it must not see one: many games
    /// hide their touch buttons as soon as a controller is there.
    fn announce_pad(&mut self) {
        let shown = self.pad_name.is_some() && self.profile.pad == PadMode::Controller;
        self.out.push((REC_PAD_PRESENT, shown as u8, 0, 0));
    }

    fn neutral_pad(&mut self) {
        for n in 0..8 { self.out.push((REC_PAD_AXIS, n, 0, 0)); }
        for code in keys::PAD_BUTTONS {
            if let Some(a) = keys::android_pad(*code) { self.out.push((REC_PAD_KEY, 1, *code as u16, a)); }
        }
    }

    pub fn set_pad_mode(&mut self, mode: PadMode) {
        if self.profile.pad == mode { return; }
        self.release();
        self.profile.pad = mode;
        self.announce_pad();
    }

    /// F3 shows the log over the app, unless the user gave that key to a control.
    pub fn toggle_log(&mut self) {
        self.ui.log.on = !self.ui.log.on;
        self.ui.dirty = true;
    }

    pub fn uses(&self, code: u32) -> bool { self.profile.enabled && self.profile.items.iter().any(|i| i.keys.contains(&code)) }

    /// True while something moves on its own, so the caller must keep calling `tick`.
    pub fn busy(&self) -> bool {
        self.profile.items.iter().enumerate().any(|(i, it)| it.kind == Kind::Look && (self.pressed(i)
            || self.pad_stick(it.pad) != (0.0, 0.0)))
    }

    pub fn tick(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().min(0.05);
        self.last_tick = now;
        self.ui.tick(now);
        if !self.playing() { return; }
        for i in 0..self.profile.items.len() {
            if self.profile.items[i].kind != Kind::Look { continue; }
            let (x, y) = self.pad_stick(self.profile.items[i].pad);
            if x != 0.0 || y != 0.0 {
                // Full tilt crosses about one picture height a second.
                let v = self.size.0.min(self.size.1) * dt;
                self.drag(i, x * v, y * v);
            } else if self.fingers[i].is_some_and(|f| now.duration_since(f.moved) > LOOK_IDLE) {
                self.lift(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn controls(items: Vec<Item>) -> Controls {
        Controls::new(Profile { items, ..Profile::default() }, None, 1000, 500)
    }

    fn touches(c: &mut Controls) -> Vec<(u8, u8, u16, u16)> {
        c.out.drain(..).filter(|r| r.0 == REC_TOUCH).map(|r| (r.1 >> 4, r.1 & 15, r.2, r.3)).collect()
    }

    #[test]
    fn stick_and_tap_use_separate_fingers() {
        let mut c = controls(vec![
            Item { r: 0.2, ..Item::new(Kind::Stick, 0.2, 0.5) },
            Item { keys: vec![36], ..Item::new(Kind::Tap, 0.9, 0.8) },
        ]);
        assert!(c.key(17, true)); // W
        assert_eq!(touches(&mut c), [(1, 0, 200, 250), (1, 2, 200, 150)]);
        assert!(c.key(36, true)); // J while moving
        assert_eq!(touches(&mut c), [(2, 0, 900, 400)]);
        assert!(c.key(32, true)); // W+D: diagonal, same radius
        assert_eq!(touches(&mut c), [(1, 2, 270, 179)]);
        c.key(17, false);
        c.key(32, false);
        assert_eq!(touches(&mut c), [(1, 2, 300, 250), (1, 1, 300, 250)]);
        c.key(36, false);
        assert_eq!(touches(&mut c), [(2, 1, 900, 400)]);
    }

    #[test]
    fn repeats_do_nothing_and_unknown_keys_pass() {
        let mut c = controls(vec![Item { keys: vec![36], ..Item::new(Kind::Tap, 0.5, 0.5) }]);
        assert!(!c.key(20, true));
        c.key(36, true);
        assert!(c.key(36, true));
        assert_eq!(touches(&mut c).len(), 1);
        c.set_enabled(false);
        assert_eq!(touches(&mut c), [(1, 1, 500, 250)], "turning controls off lifts the finger");
        assert!(!c.key(36, true), "keys type again when controls are off");
    }

    #[test]
    fn mouse_buttons_are_controls_only_while_captured() {
        let mut c = controls(vec![Item::new(Kind::Look, 0.5, 0.5),
            Item { keys: vec![keys::MOUSE_LEFT], ..Item::new(Kind::Tap, 0.9, 0.9) }]);
        assert!(!c.key(keys::MOUSE_LEFT, true));
        c.key(41, true);
        c.key(41, false);
        assert!(c.locked);
        assert!(c.key(keys::MOUSE_LEFT, true));
        assert_eq!(touches(&mut c), [(1, 0, 900, 450)]);
        c.key(41, true); // release the mouse with the button still held
        assert!(!c.locked);
        assert_eq!(touches(&mut c), [(1, 1, 900, 450)]);
    }

    #[test]
    fn look_stays_in_its_area_and_ends_when_idle() {
        let mut c = controls(vec![Item { r: 0.2, ..Item::new(Kind::Look, 0.5, 0.5) }]);
        c.look(5.0, 0.0);
        assert!(touches(&mut c).is_empty(), "not captured");
        c.key(41, true);
        for _ in 0..200 { c.look(7.0, 0.0); }
        let t = touches(&mut c);
        assert!(t.iter().all(|t| (399..=601).contains(&t.2)), "{t:?}");
        assert!(t.iter().filter(|t| t.1 == 0).count() > 3, "re-grips");
        assert_eq!(t.iter().filter(|t| t.1 == 0).count(), t.iter().filter(|t| t.1 == 1).count() + 1);
        // All travel is seen by the app: every slide carries the full mouse distance.
        std::thread::sleep(LOOK_IDLE + Duration::from_millis(20));
        c.tick();
        assert_eq!(touches(&mut c).last().unwrap().1, 1);
        assert!(!c.busy());
    }

    #[test]
    fn pad_modes() {
        use gamepad::Event::*;
        let tap = Item { pad: 0x130, ..Item::new(Kind::Tap, 0.5, 0.5) };
        let mut c = controls(vec![Item::new(Kind::Stick, 0.2, 0.5), tap]);
        c.pad_event(Connected("Pad".into()));
        c.pad_event(Button(0x130, true));
        assert_eq!(c.out, [(REC_PAD_PRESENT, 1, 0, 0), (REC_PAD_KEY, 0, 0x130, 96)]);
        c.set_pad_mode(PadMode::Touch);
        assert_eq!(c.out.last(), Some(&(REC_PAD_PRESENT, 0, 0, 0)));
        c.out.clear();
        c.pad_event(Button(0x130, true));
        c.pad_event(Axis(0, 0.1)); // inside the dead zone
        c.pad_event(Axis(0, 1.0));
        assert_eq!(touches(&mut c), [(1, 0, 500, 250), (2, 0, 200, 250), (2, 2, 265, 250)]);
        c.pad_event(Disconnected);
        assert_eq!(touches(&mut c).iter().filter(|t| t.1 == 1).count(), 2);
    }

    #[test]
    fn profile_round_trips_and_repairs() {
        let p = Profile { items: Profile::action_items(), ..Profile::default() };
        let text = serde_json::to_string(&p).unwrap();
        assert!(text.contains(r#"["W","A","S","D"]"#) && text.contains(r#""Mouse left""#), "{text}");
        assert_eq!(serde_json::from_str::<Profile>(&text).unwrap(), p);
        let odd = r#"{"pad":"touch","items":[{"kind":"stick","x":7,"y":-1,"r":9,"keys":["W"]}]}"#;
        let c = Controls::new(serde_json::from_str(odd).unwrap(), None, 100, 100);
        let i = &c.profile.items[0];
        assert_eq!((i.x, i.y, i.r, i.keys.len()), (1.0, 0.0, MAX_R, 4));
        assert!(serde_json::from_str::<Profile>(r#"{"pad":"touch","items":[{"kind":"tap","x":0,"y":0,"r":1,"keys":["Nope"]}]}"#).is_err());
    }
}
