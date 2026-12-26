//! What the overlay looks like and how the editor behaves. Station signs: white rings on the
//! picture, and a line that runs from the chosen control to the sign describing it.
//!
//! Drawing records where every clickable thing ended up; the mouse is resolved against that list.

use super::gestures::Edge;
use super::raster::{text_width, Canvas, Ink, Rect, Weight, BLACK, WHITE};
use crate::packages::Prompt;
use super::{keys, Controls, Item, Kind, PadMode, Profile, MAX_ITEMS, MAX_R, MAX_SPEED, MIN_R, MIN_SPEED};
use std::time::{Duration, Instant};
use Weight::{Bold, Medium};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    /// Swallows clicks on a panel's empty parts.
    Nothing,
    Done,
    Add(Kind),
    Pick(usize),
    Listen(usize),
    ListenPad,
    Size,
    Speed,
    Hints,
    Fps,
    Gestures,
    Remove,
    Pad(PadMode),
    Layout,
    Answer(bool),
}

#[derive(Clone, Copy, Debug)]
enum Drag { Item { i: usize, dx: f32, dy: f32 }, Slider { act: Act, track: Rect } }

#[derive(Clone, Copy, Debug, PartialEq)]
enum Listen { Key(usize), Pad }

pub struct Ui {
    pub open: bool,
    pub dirty: bool,
    chosen: Option<usize>,
    listen: Option<Listen>,
    drag: Option<Drag>,
    mouse: (f32, f32),
    zones: Vec<(Rect, Act)>,
    toast: Option<(String, Instant)>,
    /// A question that must be answered before anything else happens, and since when it is there.
    ask: Option<(u64, std::sync::Arc<Prompt>, Instant)>,
    pub answer: Option<(u64, bool)>,
    pub log: super::log::LogView,
    /// Whether the frame rate overlay is wanted; None when there is none to turn on.
    pub fps: Option<bool>,
}

impl Default for Ui {
    fn default() -> Ui {
        Ui { open: false, dirty: true, chosen: None, listen: None, drag: None, mouse: (-1.0, -1.0), zones: vec![], toast: None, ask: None, answer: None, log: Default::default(), fps: None }
    }
}

const TOAST: Duration = Duration::from_millis(2200);
/// Typing or clicking on in the app must not answer a question that just appeared.
const READ: Duration = Duration::from_millis(700);

impl Ui {
    /// The mouse and keyboard belong to the overlay, not to the app.
    pub fn modal(&self) -> bool { self.open || self.ask.is_some() }

    pub fn say(&mut self, text: &str) {
        self.toast = Some((text.into(), Instant::now()));
        self.dirty = true;
    }

    pub fn tick(&mut self, now: Instant) {
        if !self.modal() && self.log.stale(now) { self.dirty = true; }
        if self.toast.as_ref().is_some_and(|t| now.duration_since(t.1) > TOAST) {
            self.toast = None;
            self.dirty = true;
        }
    }
}

fn title(kind: Kind) -> &'static str {
    match kind { Kind::Stick => "Stick", Kind::Tap => "Button", Kind::Look => "Camera" }
}

/// Sizes grow with the window; a phone-shaped window is narrow, so width counts too.
/// An arrow that comes in from the side, or the bar that goes up from the bottom. Solid: letting go does it.
fn draw_swipe(c: &mut Canvas, edge: Edge, along: f32, far: f32, w: f32, h: f32, s: f32) {
    let ready = far >= 1.0;
    let (back, ink) = if ready { (WHITE.alpha(0.95), BLACK) } else { (BLACK.alpha(0.3 + 0.4 * far), WHITE.alpha(0.4 + 0.6 * far)) };
    if edge == Edge::Bottom {
        let (bw, bh) = (120.0 * s, 6.0 * s);
        let b = Rect::new((w - bw) / 2.0, h - (12.0 + 44.0 * far) * s, bw, bh);
        c.fill(b.grow(2.0 * s), bh, BLACK.alpha(0.5));
        c.fill(b, bh / 2.0, WHITE.alpha(0.5 + 0.5 * far));
        return;
    }
    let r = 20.0 * s;
    let inset = -r + far * (2.0 * r + 8.0 * s);
    let x = if edge == Edge::Left { inset } else { w - inset };
    let y = (along * h).clamp(r + 4.0, (h - r - 4.0).max(r + 4.0));
    c.disc(x, y, r, back);
    let (a, t) = (6.0 * s, 2.4 * s); // the arrow points out of the screen on either side
    let d = if edge == Edge::Left { -1.0 } else { 1.0 };
    c.line((x - d * a * 0.5, y - a), (x + d * a * 0.5, y), t, ink);
    c.line((x + d * a * 0.5, y), (x - d * a * 0.5, y + a), t, ink);
}

fn scale(w: f32, h: f32) -> f32 { (h / 900.0).min(w / 700.0).clamp(0.85, 1.6) }

impl Controls {
    /// Is there anything to show? When not, the caller can drop the overlay entirely.
    pub fn visible(&self) -> bool {
        self.ui.modal() || self.gestures.hint.is_some() || self.ui.toast.is_some() || self.ui.log.on
            || self.profile.enabled && self.profile.hints > 0.01 && !self.profile.items.is_empty()
    }

    /// Show a question, or take it away. The answer appears in `ui.answer`.
    pub fn ask(&mut self, question: Option<(u64, std::sync::Arc<Prompt>)>) {
        if question.as_ref().map(|q| q.0) == self.ui.ask.as_ref().map(|q| q.0) { return; }
        self.release();
        self.ui.drag = None;
        self.ui.ask = question.map(|(id, p)| (id, p, Instant::now()));
        self.ui.zones.clear();
        self.ui.dirty = true;
    }

    fn answer(&mut self, yes: bool) {
        if let Some((id, _, since)) = &self.ui.ask {
            if since.elapsed() >= READ { self.ui.answer = Some((*id, yes)); }
        }
    }

    pub fn open_editor(&mut self, open: bool) {
        self.release();
        self.ui.open = open;
        self.ui.listen = None;
        self.ui.drag = None;
        self.ui.chosen = None;
        self.ui.zones.clear();
        if !open {
            if !self.profile.items.is_empty() {
                self.profile.enabled = true; // whoever just placed controls wants to use them
                self.ui.say("Controls saved and on. F2 turns them off");
            }
            self.save();
        }
    }

    /// Keys while the editor is open.
    pub fn ui_key(&mut self, code: u32) {
        self.ui.dirty = true;
        if self.ui.ask.is_some() {
            return match code { 28 | 96 => self.answer(true), 1 => self.answer(false), _ => {} };
        }
        if let (Some(listen), Some(i)) = (self.ui.listen, self.ui.chosen) {
            if code == 1 { self.ui.listen = None; return; }
            let pad = keys::is_pad(code);
            // Either kind of input is accepted, whichever sign was clicked.
            if !keys::known(code) || pad && self.profile.items[i].kind != Kind::Tap { return; }
            // One input works one control: take it from wherever it was.
            for it in &mut self.profile.items {
                if pad { if it.pad == code { it.pad = 0; } }
                else { for k in &mut it.keys { if *k == code { *k = 0; } } }
            }
            let it = &mut self.profile.items[i];
            self.ui.listen = None;
            if pad { it.pad = code; } else if let Listen::Key(n) = listen {
                it.keys[n] = code;
                if n + 1 < it.keys.len() { self.ui.listen = Some(Listen::Key(n + 1)); }
            } else { it.keys[0] = code; }
            self.save();
            return;
        }
        match code {
            1 => self.open_editor(false),
            14 | 111 => self.act(Act::Remove, 0.0, Rect::default()),
            _ => {}
        }
    }

    pub fn ui_mouse_move(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let before = self.hovered();
        self.ui.mouse = (x, y);
        match self.ui.drag {
            Some(Drag::Item { i, dx, dy }) => if let Some(it) = self.profile.items.get_mut(i) {
                it.x = ((x - dx) / w).clamp(0.0, 1.0);
                it.y = ((y - dy) / h).clamp(0.0, 1.0);
                self.ui.dirty = true;
            },
            Some(Drag::Slider { act, track }) => self.act(act, x, track),
            None => if self.hovered() != before { self.ui.dirty = true; },
        }
    }

    fn hovered(&self) -> Option<(Rect, Act)> {
        self.ui.zones.iter().rev().find(|z| z.0.has(self.ui.mouse.0, self.ui.mouse.1)).copied()
    }

    /// The wheel resizes the control under the mouse, or the chosen one.
    pub fn ui_wheel(&mut self, up: bool) {
        if self.ui.ask.is_some() { return; }
        let i = match self.hovered() { Some((_, Act::Pick(i))) => Some(i), _ => self.ui.chosen };
        if let Some(it) = i.and_then(|i| self.profile.items.get_mut(i)) {
            it.r = (it.r * if up { 1.08 } else { 1.0 / 1.08 }).clamp(MIN_R, MAX_R);
            self.ui.dirty = true;
        }
    }

    pub fn ui_button(&mut self, code: u32, down: bool, w: f32, h: f32) {
        self.ui.dirty = true;
        if !down {
            if code == keys::MOUSE_LEFT && self.ui.drag.take().is_some() { self.save(); }
            return;
        }
        // While listening, a click away from any sign binds that mouse button.
        let hit = self.hovered();
        if self.ui.ask.is_some() {
            if let (keys::MOUSE_LEFT, Some((_, Act::Answer(yes)))) = (code, hit) { self.answer(yes); }
            return;
        }
        if self.ui.listen.is_some() && (code != keys::MOUSE_LEFT || matches!(hit, None | Some((_, Act::Listen(_) | Act::ListenPad)))) {
            return self.ui_key(code);
        }
        if code != keys::MOUSE_LEFT { return; }
        self.ui.listen = None;
        match hit {
            Some((_, Act::Pick(i))) => {
                self.ui.chosen = Some(i);
                let it = &self.profile.items[i];
                self.ui.drag = Some(Drag::Item { i, dx: self.ui.mouse.0 - it.x * w, dy: self.ui.mouse.1 - it.y * h });
            }
            Some((track, act @ (Act::Size | Act::Speed | Act::Hints))) => {
                self.ui.drag = Some(Drag::Slider { act, track });
                self.act(act, self.ui.mouse.0, track);
            }
            Some((track, act)) => { self.act(act, 0.0, track); self.save(); }
            None => self.ui.chosen = None,
        }
    }

    fn act(&mut self, act: Act, x: f32, track: Rect) {
        self.ui.dirty = true;
        let t = ((x - track.x) / track.w.max(1.0)).clamp(0.0, 1.0);
        let chosen = self.ui.chosen;
        match act {
            Act::Nothing | Act::Pick(_) | Act::Answer(_) => {}
            Act::Done => self.open_editor(false),
            Act::Add(kind) => {
                if self.profile.items.len() >= MAX_ITEMS { return self.ui.say("No room for more controls"); }
                // New ones step aside from each other instead of piling up in the middle.
                let n = self.profile.items.len() as f32;
                let it = Item::new(kind, 0.42 + (n * 0.07) % 0.2, 0.4 + (n * 0.11) % 0.2);
                let taken = |k: &u32| self.profile.items.iter().any(|o| o.keys.contains(k));
                let keys = it.keys.iter().map(|k| if taken(k) { 0 } else { *k }).collect();
                self.profile.items.push(Item { keys, ..it });
                self.fingers.push(None);
                self.ui.chosen = Some(self.profile.items.len() - 1);
                if kind == Kind::Tap { self.ui.listen = Some(Listen::Key(0)); }
            }
            Act::Listen(n) => self.ui.listen = Some(Listen::Key(n)),
            Act::ListenPad => self.ui.listen = Some(Listen::Pad),
            Act::Size => if let Some(i) = chosen { self.profile.items[i].r = MIN_R + t * (MAX_R - MIN_R); },
            Act::Speed => if let Some(i) = chosen { self.profile.items[i].speed = MIN_SPEED + t * (MAX_SPEED - MIN_SPEED); },
            Act::Hints => self.profile.hints = t,
            Act::Gestures => self.gestures.on = !self.gestures.on,
            Act::Fps => self.ui.fps = self.ui.fps.map(|on| !on),
            Act::Remove => if let Some(i) = self.ui.chosen.take() {
                self.profile.items.remove(i);
                self.reset();
                self.ui.listen = None;
                self.ui.drag = None;
                self.save();
            },
            Act::Pad(mode) => self.set_pad_mode(mode),
            Act::Layout => { self.profile.items = Profile::action_items(); self.reset(); }
        }
    }

    /// Paint the whole overlay for a window of this size.
    pub fn draw(&mut self, px: &mut [u8], w: i32, h: i32) {
        self.ui.dirty = false;
        let mut c = Canvas { w, h, px };
        let (fw, fh) = (w as f32, h as f32);
        let s = scale(fw, fh);
        if let Some((_, p, _)) = self.ui.ask.clone() {
            self.ui.zones.clear();
            c.clear(BLACK.alpha(0.58));
            return self.draw_question(&mut c, &p, fw, fh, s);
        }
        let open = self.ui.open;
        c.clear(if open { BLACK.alpha(0.58) } else { BLACK.alpha(0.0) });
        self.ui.zones.clear();
        if self.ui.log.on && !open { self.ui.log.draw(&mut c, fw, fh, s); }
        let level = if open { 1.0 } else if self.profile.enabled { self.profile.hints } else { 0.0 };
        if level > 0.01 {
            if let (true, Some(i)) = (open, self.ui.chosen) { self.draw_route(&mut c, i, fw, fh, s); }
            for i in 0..self.profile.items.len() { self.draw_item(&mut c, i, fw, fh, s, level); }
        }
        if open {
            self.draw_header(&mut c, fw, s);
            self.draw_dock(&mut c, fw, fh, s);
            self.draw_sign(&mut c, fw, fh, s);
            return;
        }
        if let Some((edge, along, far)) = self.gestures.hint { draw_swipe(&mut c, edge, along, far, fw, fh, s); }
        if let Some((text, _)) = &self.ui.toast {
            let tw = text_width(text, 15.0 * s, Medium);
            let b = Rect::new((fw - tw) / 2.0 - 18.0 * s, 20.0 * s, tw + 36.0 * s, 38.0 * s);
            c.fill(b, 19.0 * s, BLACK.alpha(0.82));
            c.label(text, fw / 2.0, b.mid().1, 15.0 * s, tw, Medium, WHITE);
        }
    }

    fn draw_question(&mut self, c: &mut Canvas, p: &Prompt, w: f32, h: f32, s: f32) {
        let m = 24.0 * s;
        let b = {
            let bw = (w - 2.0 * m).min(460.0 * s);
            let bh = (150.0 + 24.0 * p.lines.len() as f32) * s;
            Rect::new((w - bw) / 2.0, (h - bh) / 2.0, bw, bh)
        };
        let fit = |text: &str, size: f32, weight| size * ((b.w - 2.0 * m) / text_width(text, size, weight).max(1.0)).min(1.0);
        c.fill(b, 6.0 * s, WHITE);
        c.text(&p.title, b.x + m, b.y + m + 22.0 * s, fit(&p.title, 26.0 * s, Bold), Bold, BLACK);
        for (i, line) in p.lines.iter().enumerate() {
            c.text(line, b.x + m, b.y + m + (52.0 + 24.0 * i as f32) * s, fit(line, 15.0 * s, Medium), Medium, Ink(0.25, 1.0));
        }
        let (bw, bh, y) = ((b.w - 2.0 * m - 12.0 * s) / 2.0, 44.0 * s, b.y + b.h - m - 44.0 * s);
        for (i, (text, yes)) in [("Cancel", false), (p.yes, true)].into_iter().enumerate() {
            let r = Rect::new(b.x + m + i as f32 * (bw + 12.0 * s), y, bw, bh);
            let hot = r.has(self.ui.mouse.0, self.ui.mouse.1);
            c.fill(r, 4.0 * s, if yes { Ink(if hot { 0.3 } else { 0.0 }, 1.0) } else { Ink(if hot { 0.76 } else { 0.88 }, 1.0) });
            c.label(text, r.mid().0, r.mid().1, 16.0 * s, bw - 12.0 * s, Bold, if yes { WHITE } else { BLACK });
            self.ui.zones.push((r, Act::Answer(yes)));
        }
    }

    fn draw_item(&mut self, c: &mut Canvas, i: usize, w: f32, h: f32, s: f32, level: f32) {
        let it = &self.profile.items[i];
        let (x, y, r) = (it.x * w, it.y * h, it.r * w.min(h));
        let chosen = self.ui.open && self.ui.chosen == Some(i);
        let touch = self.profile.pad == PadMode::Touch && self.pad_name.is_some();
        let (white, black) = (WHITE.alpha(level), BLACK.alpha(level));
        match it.kind {
            Kind::Tap => {
                // Hints stay small during play so they do not cover the game's own button.
                let r = if self.ui.open { r } else { r.min(20.0 * s) };
                let on = self.pressed(i) || chosen;
                c.disc(x, y, r, if on { white } else { black.alpha(0.55) });
                c.ring(x, y, r, 2.5 * s, white);
                let code = if touch && it.pad != 0 { it.pad } else { it.keys[0] };
                let name = if code == 0 { "?" } else { keys::label(code) };
                c.label(name, x, y, (r * 0.95).min(20.0 * s), r * 1.45, Bold, if on { black } else { white });
            }
            Kind::Stick => {
                // A circle line with four stations; the middle dot follows the stick.
                let node = (r * 0.24).clamp(11.0 * s, 19.0 * s);
                if chosen { c.disc(x, y, r, white.alpha(0.12)); }
                c.ring(x, y, r + 1.5 * s, 3.0 * s, white.alpha(if chosen { 1.0 } else { 0.8 }));
                let live = self.fingers.get(i).copied().flatten().map(|f| (f.x / self.size.0 * w, f.y / self.size.1 * h));
                if let Some(p) = live { c.line((x, y), p, 3.0 * s, white); }
                let (kx, ky) = live.unwrap_or((x, y));
                if touch && it.pad != 0 {
                    c.disc(x, y, node, black);
                    c.label(keys::label(it.pad), x, y, node, node * 1.5, Bold, white);
                }
                if !touch || live.is_some() { c.disc(kx, ky, node * 0.5, white); }
                if !touch || self.ui.open {
                    for (n, (dx, dy)) in [(0.0, -1.0), (-1.0, 0.0), (0.0, 1.0), (1.0, 0.0)].into_iter().enumerate() {
                        let (nx, ny) = (x + dx * r, y + dy * r);
                        let on = it.keys[n] != 0 && self.held.contains(&it.keys[n]);
                        c.disc(nx, ny, node, if on { white } else { BLACK.alpha(level) });
                        c.ring(nx, ny, node, 2.5 * s, white);
                        let name = if it.keys[n] == 0 { "?" } else { keys::label(it.keys[n]) };
                        c.label(name, nx, ny, node, node * 1.45, Bold, if on { black } else { white });
                    }
                }
            }
            Kind::Look => {
                // Corner marks around the area; during play only the key to press stays visible.
                if self.ui.open {
                    let (a, t) = (r * 0.7, 3.0 * s);
                    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                        let p = (x + sx * a, y + sy * a);
                        c.line(p, (p.0 - sx * a * 0.35, p.1), t, white);
                        c.line(p, (p.0, p.1 - sy * a * 0.35), t, white);
                    }
                    if chosen { c.fill(Rect::new(x - a, y - a, 2.0 * a, 2.0 * a), 0.0, white.alpha(0.1)); }
                }
                if self.ui.open || !self.locked {
                    let code = if touch && it.pad != 0 { it.pad } else { it.keys[0] };
                    let text = format!("Camera  {}", if code == 0 { "?" } else { keys::label(code) });
                    let size = 13.0 * s;
                    let tw = text_width(&text, size, Bold);
                    let b = Rect::new(x - tw / 2.0 - 11.0 * s, y - 13.0 * s, tw + 22.0 * s, 26.0 * s);
                    c.fill(b, 13.0 * s, if chosen { white } else { black.alpha(0.7) });
                    c.label(&text, x, y, size, tw, Bold, if chosen { black } else { white });
                }
            }
        }
        if self.ui.open {
            let reach = match it.kind { Kind::Stick => r + 14.0 * s, Kind::Tap => r.max(14.0 * s), Kind::Look => r * 0.7 };
            self.ui.zones.push((Rect::new(x - reach, y - reach, 2.0 * reach, 2.0 * reach), Act::Pick(i)));
        }
    }

    /// Where the sign for the chosen control goes: on the side that does not hide it, and high up,
    /// because thumbs and so most controls are low.
    fn sign_rect(&self, w: f32, h: f32, s: f32) -> Rect {
        let rows = match self.ui.chosen.and_then(|i| self.profile.items.get(i)) {
            Some(it) => match it.kind { Kind::Stick => 236.0, Kind::Tap => 224.0, Kind::Look => 278.0 },
            None => (if self.profile.items.is_empty() { 390.0 } else { 324.0 }) + if self.ui.fps.is_some() { 54.0 } else { 0.0 },
        } * s;
        let m = 24.0 * s;
        let at = self.ui.chosen.map(|i| (self.profile.items[i].x, self.profile.items[i].y));
        if w < 720.0 * s { // phone-shaped
            let top = at.is_some_and(|p| p.1 > 0.5);
            return Rect::new(m, if top { 92.0 * s } else { h - rows - 128.0 * s }, w - 2.0 * m, rows);
        }
        let left = at.is_some_and(|p| p.0 > 0.55);
        Rect::new(if left { m } else { w - m - 288.0 * s }, 92.0 * s, 288.0 * s, rows)
    }

    /// The line from a control to its sign: straight, one 45 degree bend, straight.
    fn draw_route(&self, c: &mut Canvas, i: usize, w: f32, h: f32, s: f32) {
        let b = self.sign_rect(w, h, s);
        let it = &self.profile.items[i];
        let from = (it.x * w, it.y * h);
        let t = 6.0 * s;
        if w < 720.0 * s {
            let y = if from.1 > b.y { b.y + b.h } else { b.y };
            let to = (from.0.clamp(b.x + 20.0 * s, b.x + b.w - 20.0 * s), y);
            return c.line(from, to, t, WHITE);
        }
        let to = (if from.0 > b.x { b.x + b.w } else { b.x }, b.y + 32.0 * s);
        let dir = (to.0 - from.0).signum();
        let dy = to.1 - from.1;
        let run = dy.abs().min((to.0 - from.0).abs());
        // Leave the sign level, bend, then arrive level.
        let level = to.0 - dir * (((to.0 - from.0).abs() - run) * 0.35);
        let p1 = (level - dir * run, from.1);
        let p2 = (level, from.1 + dy.signum() * run);
        c.line(from, p1, t, WHITE);
        c.line(p1, p2, t, WHITE);
        c.line(p2, (to.0, p2.1), t, WHITE);
        if (p2.1 - to.1).abs() > 0.5 { c.line((to.0 - dir * t, p2.1), (to.0 - dir * t, to.1), t, WHITE); }
    }

    fn draw_header(&mut self, c: &mut Canvas, w: f32, s: f32) {
        let m = 24.0 * s;
        c.text("Controls", m, m + 27.0 * s, 34.0 * s, Bold, WHITE);
        let state = match (&self.pad_name, w > 720.0 * s) {
            (Some(n), true) => n.as_str(),
            (None, true) => "Keyboard and mouse",
            _ => "",
        };
        c.text(state, m + 1.0, m + 50.0 * s, 14.0 * s, Medium, Ink(0.72, 1.0));
        let b = Rect::new(w - m - 92.0 * s, m, 92.0 * s, 38.0 * s);
        self.pill(c, b, "Done", true, Act::Done, s);
    }

    /// The add bar: a short line with a stop for each kind of control.
    fn draw_dock(&mut self, c: &mut Canvas, w: f32, h: f32, s: f32) {
        let (step, y) = (104.0 * s, h - 72.0 * s);
        let x0 = w / 2.0 - step;
        let back = Rect::new(x0 - 62.0 * s, y - 34.0 * s, step * 2.0 + 124.0 * s, 88.0 * s);
        c.fill(back, 6.0 * s, BLACK.alpha(0.86));
        self.ui.zones.push((back, Act::Nothing));
        c.line((x0, y), (x0 + step * 2.0, y), 6.0 * s, WHITE);
        for (n, kind) in [Kind::Stick, Kind::Tap, Kind::Look].into_iter().enumerate() {
            let x = x0 + step * n as f32;
            let zone = Rect::new(x - step / 2.0, y - 34.0 * s, step, 88.0 * s);
            let hot = zone.has(self.ui.mouse.0, self.ui.mouse.1);
            let r = 17.0 * s;
            c.disc(x, y, r, if hot { WHITE } else { BLACK });
            c.ring(x, y, r, 4.0 * s, WHITE);
            let ink = if hot { BLACK } else { WHITE };
            c.line((x - 5.0 * s, y), (x + 5.0 * s, y), 2.4 * s, ink);
            c.line((x, y - 5.0 * s), (x, y + 5.0 * s), 2.4 * s, ink);
            c.label(title(kind), x, y + 34.0 * s, 14.0 * s, step, Medium, WHITE);
            self.ui.zones.push((zone, Act::Add(kind)));
        }
    }

    fn pill(&mut self, c: &mut Canvas, b: Rect, text: &str, solid: bool, act: Act, s: f32) {
        let hot = b.has(self.ui.mouse.0, self.ui.mouse.1);
        if solid {
            c.fill(b, 4.0 * s, if hot { Ink(0.82, 1.0) } else { WHITE });
        } else {
            c.fill(b, 4.0 * s, if hot { Ink(0.32, 1.0) } else { Ink(0.2, 1.0) });
        }
        let (x, y) = b.mid();
        c.label(text, x, y, 14.0 * s, b.w - 12.0 * s, if solid { Bold } else { Medium }, if solid { BLACK } else { WHITE });
        self.ui.zones.push((b, act));
    }

    fn slider(&mut self, c: &mut Canvas, x: f32, y: f32, w: f32, name: &str, value: &str, t: f32, act: Act, s: f32) {
        c.text(name, x, y, 14.0 * s, Medium, Ink(0.72, 1.0));
        c.text(value, x + w - text_width(value, 14.0 * s, Bold), y, 14.0 * s, Bold, WHITE);
        let track = Rect::new(x, y + 18.0 * s, w, 4.0 * s);
        c.fill(track, 2.0 * s, Ink(0.32, 1.0));
        c.fill(Rect { w: track.w * t, ..track }, 2.0 * s, WHITE);
        c.disc(x + w * t, track.mid().1, 8.0 * s, WHITE);
        self.ui.zones.push((Rect::new(x, y + 6.0 * s, w, 28.0 * s), act));
    }

    fn draw_sign(&mut self, c: &mut Canvas, w: f32, h: f32, s: f32) {
        let b = self.sign_rect(w, h, s);
        c.fill(b, 6.0 * s, Ink(0.07, 0.97));
        self.ui.zones.push((b, Act::Nothing));
        let (x, iw) = (b.x + 20.0 * s, b.w - 40.0 * s);
        let mut y = b.y + 39.0 * s;
        let grey = Ink(0.72, 1.0);
        let key_text = |code: u32, live: bool| if live { "Press a key".into() }
            else if code == 0 { "Not set".to_string() } else if keys::name(code).len() == 1 { keys::label(code).to_string() }
            else { keys::name(code).trim_start_matches("Pad ").to_string() };

        let Some(i) = self.ui.chosen else {
            c.text(if self.profile.items.is_empty() { "No controls yet" } else { "This app" }, x, y, 20.0 * s, Bold, WHITE);
            if self.profile.items.is_empty() {
                y += 26.0 * s;
                c.text("Add one from the bar below, or", x, y, 14.0 * s, Medium, grey);
                y += 14.0 * s;
                self.pill(c, Rect::new(x, y, iw, 36.0 * s), "Start with an action layout", true, Act::Layout, s);
                y += 26.0 * s;
            }
            y += 38.0 * s;
            c.text("Gamepad acts as", x, y, 14.0 * s, Medium, grey);
            y += 12.0 * s;
            let half = (iw - 8.0 * s) / 2.0;
            for (n, (mode, text)) in [(PadMode::Controller, "Controller"), (PadMode::Touch, "Touch")].into_iter().enumerate() {
                let r = Rect::new(x + n as f32 * (half + 8.0 * s), y, half, 36.0 * s);
                self.pill(c, r, text, self.profile.pad == mode, Act::Pad(mode), s);
            }
            y += 70.0 * s;
            let hints = self.profile.hints;
            self.slider(c, x, y, iw, "Key hints while playing", &format!("{:.0}%", hints * 100.0), hints, Act::Hints, s);
            y += 54.0 * s;
            c.text("Swipe from the edges", x, y + 5.0 * s, 14.0 * s, Medium, grey);
            let on = self.gestures.on;
            self.pill(c, Rect::new(x + iw - 72.0 * s, y - 18.0 * s, 72.0 * s, 36.0 * s), if on { "On" } else { "Off" }, on, Act::Gestures, s);
            y += 54.0 * s;
            if let Some(on) = self.ui.fps {
                c.text("Frame rate overlay", x, y + 5.0 * s, 14.0 * s, Medium, grey);
                self.pill(c, Rect::new(x + iw - 72.0 * s, y - 18.0 * s, 72.0 * s, 36.0 * s), if on { "On" } else { "Off" }, on, Act::Fps, s);
                y += 54.0 * s;
            }
            c.text("F1 opens and closes this screen.", x, y, 13.0 * s, Medium, grey);
            c.text("F2 turns controls off so you can type.", x, y + 18.0 * s, 13.0 * s, Medium, grey);
            return;
        };

        let it = self.profile.items[i].clone();
        c.text(title(it.kind), x, y, 20.0 * s, Bold, WHITE);
        self.pill(c, Rect::new(b.x + b.w - 20.0 * s - 76.0 * s, b.y + 18.0 * s, 76.0 * s, 30.0 * s), "Remove", false, Act::Remove, s);
        y += 24.0 * s;
        if it.kind == Kind::Stick {
            // The four keys as they sit on a keyboard.
            let (cell, gap) = (52.0 * s, 6.0 * s);
            let x0 = b.mid().0 - cell * 1.5 - gap;
            for (n, (col, row)) in [(1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (2.0, 1.0)].into_iter().enumerate() {
                let r = Rect::new(x0 + col * (cell + gap), y + row * (40.0 * s + gap), cell, 40.0 * s);
                let live = self.ui.listen == Some(Listen::Key(n));
                let text = if live { "..." } else if it.keys[n] == 0 { "?" } else { keys::label(it.keys[n]) };
                self.pill(c, r, text, live, Act::Listen(n), s);
            }
            y += 118.0 * s;
        } else {
            let row = |ui: &mut Controls, c: &mut Canvas, y: f32, name: &str, code: u32, live: bool, act: Act| {
                c.text(name, x, y + 23.0 * s, 14.0 * s, Medium, grey);
                ui.pill(c, Rect::new(x + iw - 136.0 * s, y, 136.0 * s, 36.0 * s), &key_text(code, live), live, act, s);
            };
            let listen = self.ui.listen;
            let name = if it.kind == Kind::Look { "Capture mouse" } else { "Key" };
            row(self, c, y, name, it.keys[0], listen == Some(Listen::Key(0)), Act::Listen(0));
            y += 44.0 * s;
            if it.kind == Kind::Tap {
                row(self, c, y, "Gamepad", it.pad, listen == Some(Listen::Pad), Act::ListenPad);
            } else {
                c.text("Gamepad", x, y + 23.0 * s, 14.0 * s, Medium, grey);
                let name = keys::name(it.pad);
                c.text(name, x + iw - text_width(name, 14.0 * s, Bold), y + 23.0 * s, 14.0 * s, Bold, WHITE);
            }
            y += 68.0 * s;
        }
        let t = (it.r - MIN_R) / (MAX_R - MIN_R);
        self.slider(c, x, y, iw, "Size", &format!("{:.0}", it.r * 200.0), t, Act::Size, s);
        if it.kind == Kind::Look {
            y += 54.0 * s;
            let t = (it.speed - MIN_SPEED) / (MAX_SPEED - MIN_SPEED);
            self.slider(c, x, y, iw, "Speed", &format!("{:.1}x", it.speed), t, Act::Speed, s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: i32 = 1600;
    const H: i32 = 900;

    fn click(c: &mut Controls, act: Act) {
        let mut px = vec![0; (W * H * 4) as usize];
        c.draw(&mut px, W, H);
        let z = c.ui.zones.iter().rev().find(|z| z.1 == act).unwrap_or_else(|| panic!("no {act:?}")).0.mid();
        c.ui_mouse_move(z.0, z.1, W as f32, H as f32);
        assert_eq!(c.hovered().map(|z| z.1), Some(act), "covered by something else");
        c.ui_button(keys::MOUSE_LEFT, true, W as f32, H as f32);
        c.ui_button(keys::MOUSE_LEFT, false, W as f32, H as f32);
    }

    #[test]
    fn build_a_layout_by_hand() {
        let mut c = Controls::new(Profile::default(), None, 1920, 1080);
        assert!(!c.visible(), "an app without a profile gets no overlay");
        c.open_editor(true);
        click(&mut c, Act::Add(Kind::Tap));
        c.ui_key(36); // a new button waits for its key
        c.ui_key(0x130); // not listening any more: no effect
        assert_eq!((c.profile.items[0].keys[0], c.profile.items[0].pad), (36, 0));
        click(&mut c, Act::ListenPad);
        c.ui_key(0x130);
        assert_eq!(c.profile.items[0].pad, 0x130);
        // Drag it somewhere.
        let (x, y) = (c.profile.items[0].x * W as f32, c.profile.items[0].y * H as f32);
        c.ui_mouse_move(x, y, W as f32, H as f32);
        c.ui_button(keys::MOUSE_LEFT, true, W as f32, H as f32);
        c.ui_mouse_move(x + 160.0, y - 90.0, W as f32, H as f32);
        c.ui_button(keys::MOUSE_LEFT, false, W as f32, H as f32);
        assert!((c.profile.items[0].x * W as f32 - x - 160.0).abs() < 0.1);
        // The stick takes W from nobody, and rebinding J moves it.
        click(&mut c, Act::Add(Kind::Stick));
        click(&mut c, Act::Listen(0));
        for k in [36, 35, 37, 38] { c.ui_key(k); }
        assert_eq!(c.profile.items[1].keys, [36, 35, 37, 38]);
        assert_eq!(c.profile.items[0].keys[0], 0);
        c.profile.enabled = false; // F2 pressed at some point before
        c.ui_key(1);
        assert!(!c.ui.open);
        assert!(c.key(36, true), "a layout made in the editor works right after closing it");
        assert_eq!(c.out[0].0, super::super::REC_TOUCH);
    }

    #[test]
    fn remove_and_pad_mode() {
        let mut c = Controls::new(Profile::default(), None, 1920, 1080);
        c.open_editor(true);
        click(&mut c, Act::Layout);
        click(&mut c, Act::Pad(PadMode::Touch));
        assert_eq!(c.profile.pad, PadMode::Touch);
        c.ui.fps = Some(false);
        click(&mut c, Act::Fps);
        assert_eq!(c.ui.fps, Some(true));
        click(&mut c, Act::Fps);
        assert_eq!(c.ui.fps, Some(false));
        let n = c.profile.items.len();
        click(&mut c, Act::Pick(0));
        click(&mut c, Act::Remove);
        assert_eq!((c.profile.items.len(), c.fingers.len()), (n - 1, n - 1));
    }

    /// ALR_CONTROLS_SHOT=<dir>: write pictures of the overlay (PAM) to look at.
    #[test]
    fn pictures() {
        let shot = |c: &mut Controls, name: &str, w: i32, h: i32| {
            let mut px = vec![0u8; (w * h * 4) as usize];
            c.draw(&mut px, w, h);
            assert!(px.chunks_exact(4).all(|p| p[0] <= p[3]), "premultiplied");
            let Some(dir) = std::env::var_os("ALR_CONTROLS_SHOT") else { return };
            let mut out = format!("P7\nWIDTH {w}\nHEIGHT {h}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n").into_bytes();
            for p in px.chunks_exact(4) {
                let un = |v: u8| if p[3] == 0 { 0 } else { (v as u32 * 255 / p[3] as u32).min(255) as u8 };
                out.extend([un(p[2]), un(p[1]), un(p[0]), p[3]]);
            }
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.pam")), out).unwrap();
        };
        let mut c = Controls::new(Profile::default(), None, 1920, 1080);
        c.open_editor(true);
        c.ui.fps = Some(false);
        shot(&mut c, "empty", W, H);
        c.act(Act::Layout, 0.0, Rect::default());
        c.pad_name = Some("Microsoft X-Box 360 pad".into());
        shot(&mut c, "layout", W, H);
        for (i, name) in [(0, "stick"), (1, "camera"), (4, "button")] {
            c.ui.chosen = Some(i);
            c.ui.listen = (i == 4).then_some(Listen::Key(0));
            shot(&mut c, name, W, H);
        }
        shot(&mut c, "phone", 405, 900);
        c.ui.chosen = None;
        c.ui.fps = Some(true);
        shot(&mut c, "phone-app", 405, 900);
        c.open_editor(false);
        c.key(17, true);
        c.key(32, true);
        c.key(18, true);
        shot(&mut c, "play", W, H);
        c.ask(Some((1, std::sync::Arc::new(Prompt { title: "Install Some Long App Name?".into(), yes: "Install",
            lines: vec!["org.example.app".into(), "Version 1.2.3, 13.4 MB".into(), "Asked by F-Droid".into()] }))));
        shot(&mut c, "question", W, H);
        shot(&mut c, "question-phone", 405, 900);
    }

    #[test]
    fn a_question_takes_over_and_cannot_be_answered_by_accident() {
        let mut c = Controls::new(Profile { items: Profile::action_items(), enabled: true, ..Profile::default() }, None, 1920, 1080);
        c.ask(Some((7, std::sync::Arc::new(Prompt { title: "Install?".into(), lines: vec![], yes: "Install" }))));
        assert!(c.ui.modal() && c.visible() && !c.playing());
        c.ui_key(28);
        assert_eq!(c.ui.answer, None, "too soon to have been read");
        c.ui.ask.as_mut().unwrap().2 -= READ;
        c.ui_key(57);
        assert_eq!(c.ui.answer, None, "no other key answers");
        click(&mut c, Act::Answer(false));
        assert_eq!(c.ui.answer.take(), Some((7, false)));
        c.ui_key(28);
        assert_eq!(c.ui.answer.take(), Some((7, true)));
        c.ask(None);
        assert!(!c.ui.modal());
    }
}
