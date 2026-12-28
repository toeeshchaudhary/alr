//! The configurator in a terminal: a phone in ALR's colours on the left, its settings on the right. `scene.rs` paints the
//! phone, a few dots to a character; the rest is text. What moves is over in a third of a second, and then nothing runs.

use crate::configurator::{readable, shown, Configurator, From, Key, Mode, GROUPS};
use crate::config::{Kind, Setting};
use crate::scene::{logo_height, Card, Scene, HOT, INK};
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::time::Instant;

type Rgb = [u8; 3];
const WHITE: Rgb = [255, 255, 255];
const TEXT: Rgb = [0xcd, 0xc3, 0xbf];
const DIM: Rgb = [0x8a, 0x78, 0x71];
const SOFT: Rgb = [0xad, 0x9c, 0x95];
const TRACK: Rgb = [0x5b, 0x47, 0x40];
const RAISED: Rgb = [0x2b, 0x1a, 0x15];
const DARK_HOT: Rgb = [0xa3, 0x2a, 0x0d];

/// Where an app's icon is to be found.
pub struct Source { pub package: String, pub stamp: String, pub dir: PathBuf, pub apks: Vec<PathBuf> }

/// Columns a character takes. Close enough for app names: East Asian and emoji two, joining marks none.
fn columns(c: char) -> usize {
    match c as u32 {
        0..=0x1f | 0x7f..=0x9f | 0x300..=0x36f | 0x200b..=0x200f | 0x2028..=0x202e | 0x2060..=0x206f | 0xfe00..=0xfe0f | 0xfeff => 0,
        0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe6f | 0xff00..=0xff60
            | 0xffe0..=0xffe6 | 0x1f300..=0x1faff | 0x20000..=0x3fffd => 2,
        _ => 1,
    }
}

/// `text` in exactly `width` columns. What takes no column is dropped, control characters of an app's name with it.
fn fit(text: &str, width: usize) -> String {
    let chars: Vec<char> = text.chars().filter(|c| columns(*c) > 0).collect();
    let total: usize = chars.iter().map(|c| columns(*c)).sum();
    let room = if total > width { width.saturating_sub(1) } else { width };
    let (mut out, mut used) = (String::new(), 0);
    for c in chars {
        if used + columns(c) > room { break; }
        used += columns(c);
        out.push(c);
    }
    if total > width && width > 0 { out.push('…'); used += 1; }
    out + &" ".repeat(width.saturating_sub(used))
}

fn wrap(text: &str, width: usize, lines: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    for word in text.split_whitespace() {
        let last = out.last_mut().unwrap();
        if last.is_empty() { last.push_str(word); }
        else if last.chars().count() + 1 + word.chars().count() <= width { last.push(' '); last.push_str(word); }
        else { out.push(word.into()); }
    }
    if out.len() > lines {
        let rest = out.split_off(lines - 1).join(" ");
        out.push(rest);
    }
    out.resize(lines, String::new());
    out.iter().map(|l| fit(l, width)).collect()
}


/// One character of the screen. The second half of a wide one is `'\0'`.
#[derive(Clone, Copy, PartialEq)]
struct Cell { c: char, fg: Rgb, bg: Rgb, bold: bool }

struct Screen { w: usize, h: usize, cells: Vec<Cell> }

impl Screen {
    fn new(w: usize, h: usize) -> Self { Screen { w, h, cells: vec![Cell { c: ' ', fg: TEXT, bg: INK, bold: false }; w * h] } }

    fn fill(&mut self, x: usize, y: usize, w: usize, bg: Rgb) {
        for x in x..(x + w).min(self.w) { if y < self.h { self.cells[y * self.w + x] = Cell { c: ' ', fg: TEXT, bg, bold: false }; } }
    }

    /// Text from column `x`, which may lie before `from`, where it starts to be seen; it ends before `to`.
    fn slice(&mut self, x: i32, y: usize, (from, to): (usize, usize), text: &str, fg: Rgb, bold: bool) {
        if y >= self.h { return; }
        let mut x = x;
        for c in text.chars() {
            let n = columns(c) as i32;
            if n == 0 { continue; }
            if x >= from as i32 && x + n <= to.min(self.w) as i32 {
                for i in 0..n {
                    let cell = &mut self.cells[y * self.w + (x + i) as usize];
                    *cell = Cell { c: if i == 0 { c } else { '\0' }, fg, bg: cell.bg, bold };
                }
            }
            x += n;
        }
    }

    /// Text in at most `room` columns. How many it took.
    fn text(&mut self, x: usize, y: usize, room: usize, text: &str, fg: Rgb, bold: bool) -> usize {
        let text = fit(text, wide(text).min(room));
        self.slice(x as i32, y, (x, x + room), &text, fg, bold);
        wide(&text)
    }
}

fn wide(text: &str) -> usize { text.chars().map(columns).sum() }

/// What is moving, and where it is now.
struct Look {
    place: f32,
    turn: f32,
    shape: f32,
    rise: f32,
    gestures: f32,
    fps: f32,
    log: f32,
    bar: f32,
    tall: f32,
    scroll: f32,
    /// How far each switch is on, and each number along its way.
    levels: Vec<f32>,
}

fn level(c: &Configurator, s: &Setting) -> f32 {
    let value = c.value(s).0;
    match s.kind {
        Kind::Bool => (value == "true") as u8 as f32,
        Kind::Number(low, high) => value.parse::<f32>().map_or(0.0, |v| ((v - low as f32) / (high - low) as f32).clamp(0.02, 1.0)),
        _ => 0.0,
    }
}

impl Look {
    /// Where everything comes to rest.
    fn settled(c: &Configurator, l: &Layout) -> Look {
        let is = |name: &str| shown().find(|s| s.name == name).map_or(0.0, |s| level(c, s));
        let size = shown().find(|s| s.name == "size").map(|s| c.value(s).0).unwrap_or_default();
        let (w, h) = size.split_once('x').and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))).unwrap_or((9.0, 20.0));
        Look {
            place: c.seen() as f32, turn: (w > h) as u8 as f32, shape: (w.max(h) / w.min(h)).clamp(1.15, 2.6), rise: 1.0,
            gestures: is("gestures"), fps: is("mangohud"), log: is("log_hud"),
            bar: l.bar as f32, tall: l.tall as f32, scroll: l.scroll as f32,
            levels: shown().map(|s| level(c, s)).collect(),
        }
    }

    /// Move on by `dt` seconds. False when everything has arrived.
    fn step(&mut self, to: &Look, dt: f32) -> bool {
        // Far away places are not all passed by.
        self.place = self.place.clamp(to.place - 2.5, to.place + 2.5);
        let mut moving = false;
        let mut go = |now: &mut f32, to: f32, time: f32, near: f32| {
            *now += (to - *now) * (1.0 - (-dt / time).exp());
            if (to - *now).abs() < near { *now = to; } else { moving = true; }
        };
        go(&mut self.place, to.place, 0.075, 0.004);
        for (a, b) in [(&mut self.turn, to.turn), (&mut self.shape, to.shape), (&mut self.rise, to.rise)] { go(a, b, 0.09, 0.004); }
        for (a, b) in [(&mut self.gestures, to.gestures), (&mut self.fps, to.fps), (&mut self.log, to.log)] { go(a, b, 0.06, 0.02); }
        for (a, b) in [(&mut self.bar, to.bar), (&mut self.tall, to.tall), (&mut self.scroll, to.scroll)] { go(a, b, 0.035, 0.3); }
        for (a, b) in self.levels.iter_mut().zip(&to.levels) { go(a, *b, 0.05, 0.02); }
        moving
    }
}

enum Row { Gap, Head(&'static str), Setting(usize) }

/// The list of settings: where the selected one is, how tall with its explanation, and what is scrolled away.
struct Layout { rows: Vec<(usize, Row)>, bar: usize, tall: usize, scroll: usize, total: usize, body: usize, about: Vec<String> }

const FIELD: usize = 16;

/// Columns of the phone's side; 0 without one.
fn left(w: usize, h: usize, dots: usize) -> usize { if w < 88 || h < 22 || dots == 0 { 0 } else { (w * 2 / 5).clamp(36, (h * 3 / 2).max(36)) } }

/// First row and number of rows of the list.
fn body(h: usize, left: usize) -> (usize, usize) {
    let first = if left > 0 { 3 } else if h >= 20 { 3 } else { 2 };
    (first, h - first - if h >= 20 { 4 } else { 2 })
}

impl Layout {
    fn new(c: &Configurator, w: usize, h: usize, dots: usize) -> Layout {
        let left = left(w, h, dots);
        let body = body(h.max(12), left).1;
        let s = c.setting();
        let mut help = s.help.to_string();
        if let Some(first) = help.get(..1).map(str::to_uppercase) { help.replace_range(..1, &first); }
        let mut about = wrap(&format!("{help}."), (w - left).saturating_sub(8).max(10), 3);
        about.retain(|l| !l.trim().is_empty());
        if let Mode::Edit(..) = c.mode { about = vec![String::new(), String::new(), String::new()]; }
        else if std::env::var_os(s.var).is_some_and(|v| !v.is_empty()) { about.push(format!("{} is set in this terminal and wins.", s.var)); }
        let (mut rows, mut y, mut n, mut bar) = (vec![], 0, 0, 0);
        for (title, names) in GROUPS {
            if y > 0 { rows.push((y, Row::Gap)); y += 1; }
            rows.push((y, Row::Head(title)));
            y += 1;
            for _ in *names {
                rows.push((y, Row::Setting(n)));
                if n == c.at { bar = y; y += about.len(); }
                y += 1;
                n += 1;
            }
        }
        let tall = about.len() + 1;
        let scroll = (bar + tall / 2).saturating_sub(body / 2).min(y.saturating_sub(body)).min(bar);
        Layout { rows, bar, tall, scroll, total: y, body, about }
    }
}

fn blend(a: Rgb, b: Rgb, t: f32) -> Rgb { std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t.clamp(0.0, 1.0)) as u8) }

/// `rog-phone-9-pro` as people write it.
fn phone_name(value: &str) -> String {
    if value == "alr" { return "ALR Phone".into(); }
    if let Some(model) = value.split('/').nth(1) { return model.into(); }
    value.split('-').map(|w| if w == "rog" { "ROG".into() } else if w == "oneplus" { "OnePlus".into() } else { let mut c = w.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect::<String>()) }).collect::<Vec<_>>().join(" ")
}

fn field(name: &str) -> String {
    match name {
        "gpu" => "Host GPU".into(), "gpu_ui" => "GPU for app UI".into(), "mangohud" => "Frame rate".into(), "log_hud" => "App log".into(), "compile" => "Compile apps".into(),
        "translate" => "ARM64 apps".into(), "google" => "Google services".into(), "microg" => "microG APK".into(), "microg_sha256" => "microG SHA-256".into(),
        "rotate" => "Auto-rotate".into(), "refresh" => "Refresh rate".into(), "audio" => "Sound".into(), "size" => "Screen size".into(),
        n => phone_name(n),
    }
}

/// A line with a knob on it `at` of the way along, in `lit` up to there.
fn rail(s: &mut Screen, x: usize, y: usize, w: usize, at: f32, lit: Rgb, knob: Rgb) {
    let k = (at.clamp(0.0, 1.0) * (w - 1) as f32).round() as usize;
    for i in 0..w {
        let (c, color) = match i.cmp(&k) { std::cmp::Ordering::Less => ("━", lit), std::cmp::Ordering::Equal => ("●", knob), _ => ("━", TRACK) };
        s.text(x + i, y, 1, c, color, false);
    }
}

/// The character and two colours that come closest to these dots, two to a row.
fn block(dots: &[Rgb]) -> Cell {
    let mut best = (i32::MAX, 0, [0; 3], [0; 3]);
    let first = dots[0];
    if dots.iter().all(|d| *d == first) { return Cell { c: ' ', fg: first, bg: first, bold: false }; }
    // The last dot is always of the ground: the other half of the ways are these with the colours swapped.
    for mask in 1..1u32 << (dots.len() - 1) {
        let mean = |on: bool| {
            let (mut sum, mut n) = ([0i32; 3], 0);
            for (i, d) in dots.iter().enumerate() { if (mask >> i & 1 == 1) == on { for (s, v) in sum.iter_mut().zip(d) { *s += *v as i32; } n += 1; } }
            sum.map(|s| s / n)
        };
        let (fg, bg) = (mean(true), mean(false));
        let off = dots.iter().enumerate().map(|(i, d)| d.iter().zip(if mask >> i & 1 == 1 { fg } else { bg }).map(|(a, b)| (*a as i32 - b).pow(2)).sum::<i32>()).sum();
        if off < best.0 { best = (off, mask, fg, bg); }
    }
    let (_, mask, fg, bg) = best;
    let c = if dots.len() == 4 { [' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛'][mask as usize] } else {
        match mask { 21 => '▌', m => char::from_u32(0x1fb00 + m - 1 - (m > 21) as u32).expect("a sextant") }
    };
    Cell { c, fg: fg.map(|v| v as u8), bg: bg.map(|v| v as u8), bold: false }
}

fn phone_side(s: &mut Screen, c: &Configurator, look: &Look, cards: &[Option<Card>], w: usize, dots: usize) {
    let h = s.h;
    let logo = (w - 4).min(h * 3 / 4).min(40);
    let scene = Scene { cards, place: look.place, turn: look.turn, shape: look.shape, rise: look.rise, gestures: look.gestures, fps: look.fps, log: look.log };
    let picture = scene.draw(w, h, dots, logo, logo_height(logo) + 5.0, 12.0);
    if picture.len() == w * h * dots * 2 {
        for y in 0..h { for x in 0..w {
            let mut part = [[0; 3]; 6];
            for (i, p) in part.iter_mut().enumerate().take(dots * 2) { *p = picture[(y * dots + i / 2) * 2 * w + x * 2 + i % 2]; }
            s.cells[y * s.w + x] = block(&part[..dots * 2]);
        } }
    }
    let value = |name: &str| shown().find(|s| s.name == name).map(|s| (c.value(s).0, s)).expect("a setting");
    let mut phone = phone_name(&value("phone").0);
    if let Mode::Choose(at) = c.mode { if let Some(v) = c.choices().get(at).filter(|v| !matches!(v.0.as_str(), "" | "/")) { phone = phone_name(&v.0); } }
    let mut facts = vec![];
    let size = value("size").0;
    if !size.is_empty() { facts.push(size.replace('x', " × ")); }
    for name in ["refresh", "density"] { let (v, s) = value(name); if !v.is_empty() { facts.push(readable(s, &v)); } }
    let place = c.seen();
    let mut lines = vec![(c.places[place].label.clone(), INK, true), (phone, INK, false)];
    lines.push((facts.join(" · "), INK, false));
    for (i, (text, fg, bold)) in lines.iter().enumerate() {
        let text = fit(text, wide(text).min(w - 4));
        let x = (w - wide(&text)) / 2;
        let y = h - 4 + i;
        s.fill(0, y, w, HOT);
        s.text(x, y, w, &text, *fg, *bold);
    }
    s.fill(0, h - 1, w, HOT);
}

/// The apps in a row, the chosen one marked, gliding along with the phone's.
fn tabs(s: &mut Screen, c: &Configurator, look: &Look, x: usize, y: usize) {
    let (from, to) = (x + 2, s.w.saturating_sub(2));
    let mut starts = vec![0];
    for p in &c.places { starts.push(starts.last().unwrap() + wide(&p.label) as i32 + 3); }
    let at = look.place.clamp(0.0, (c.places.len() - 1) as f32);
    let i = at as usize;
    let here = starts[i] as f32 + (starts[i + 1] - starts[i]) as f32 * at.fract();
    let most = (starts[c.places.len()] - (to - from) as i32 + 1).max(0);
    let off = (here as i32 - (to - from) as i32 / 3).clamp(0, most);
    let seen = c.seen();
    for (i, p) in c.places.iter().enumerate() {
        let x = from as i32 + starts[i] - off;
        if i == seen { for x in x.max(from as i32)..(x + wide(&p.label) as i32 + 2).min(to as i32) { s.fill(x as usize, y, 1, HOT); } }
        s.slice(x + 1, y, (from, to), &p.label, if i == seen { INK } else if i > 0 && c.has_own(p) { WHITE } else { DIM }, i == seen);
    }
}

fn control(s: &mut Screen, c: &Configurator, look: &Look, n: usize, setting: &Setting, x: usize, y: usize, end: usize) {
    let (value, from) = c.value(setting);
    let here = c.is_here(setting);
    let strong = if here { WHITE } else { TEXT };
    let text = readable(setting, &value);
    let note = if here { "" } else if from == From::EveryApp { "every app" } else { "" };
    let mut room = end.saturating_sub(x);
    if !note.is_empty() && room >= 30 { s.text(end - 9, y, 9, note, DIM, false); room -= 11; }
    match setting.kind {
        Kind::Bool => {
            let on = look.levels[n];
            rail(s, x, y, 5, on, HOT, blend(DIM, WHITE, on));
            s.text(x + 7, y, room.saturating_sub(7), &text, if value == "true" { strong } else { DIM }, here);
        }
        Kind::Number(..) => {
            let w = room.saturating_sub(10).min(16);
            if w >= 6 && !value.is_empty() { rail(s, x, y, w, look.levels[n], HOT, WHITE); s.text(x + w + 1, y, room - w - 1, &text, strong, here); }
            else { s.text(x, y, room, &text, if value.is_empty() { DIM } else { strong }, here); }
        }
        _ => {
            let shown = match setting.kind { Kind::Phone => phone_name(&value), Kind::Size if !value.is_empty() => value.replace('x', " × "), _ => text };
            s.text(x, y, room, &shown, if value.is_empty() { DIM } else { strong }, here);
        }
    }
}

fn settings(s: &mut Screen, c: &Configurator, look: &Look, l: &Layout, x: usize, top: usize) {
    let w = s.w - x;
    let scroll = look.scroll.round() as i32;
    let line = |y: usize| { let y = y as i32 - scroll; (0..l.body as i32).contains(&y).then(|| top + y as usize) };
    let (bar, tall) = (look.bar.round() as usize, look.tall.round() as usize);
    for y in bar..bar + tall {
        if let Some(y) = line(y) {
            s.fill(x + 1, y, w - 3, RAISED);
            s.text(x + 1, y, 1, "▌", HOT, false);
        }
    }
    for (y, row) in &l.rows {
        let Some(y) = line(*y) else { continue };
        match row {
            Row::Gap => {}
            Row::Head(title) => { s.text(x + 3, y, w - 4, title, HOT, true); }
            Row::Setting(n) => {
                let setting = shown().nth(*n).expect("inside the list");
                let (selected, here) = (*n == c.at, c.is_here(setting));
                if here { s.text(x + 3, y, 1, "●", HOT, false); }
                s.text(x + 5, y, FIELD - 1, &field(setting.name), if selected { WHITE } else { TEXT }, selected);
                control(s, c, look, *n, setting, x + 5 + FIELD, y, s.w - 4);
            }
        }
    }
    // The explanation comes with the bar, not before it.
    for (i, text) in l.about.iter().enumerate().filter(|(i, _)| bar == l.bar && i + 1 < tall) {
        let Some(y) = line(l.bar + 1 + i) else { continue };
        let Mode::Edit(typed, at) = &c.mode else {
            s.text(x + 5, y, w - 8, text, if text.starts_with("ALR_") { HOT } else { SOFT }, false);
            continue;
        };
        match i {
            0 => {
                let room = w - 9;
                s.fill(x + 5, y, room, INK);
                // Keep the cursor in sight in a long value.
                let before: usize = typed[..*at].iter().map(|c| columns(*c)).sum();
                let start = x as i32 + 6 - before.saturating_sub(room - 4) as i32;
                let all: String = typed.iter().collect();
                s.slice(start, y, (x + 6, x + 4 + room), &all, WHITE, false);
                let cursor = (start + before as i32) as usize;
                let under = typed.get(*at).copied().filter(|c| columns(*c) == 1).unwrap_or(' ');
                s.fill(cursor, y, 1, HOT);
                s.text(cursor, y, 1, &under.to_string(), INK, true);
            }
            1 => match &c.message {
                Some((m, true)) => { s.text(x + 5, y, w - 8, m, HOT, true); }
                _ => { s.text(x + 5, y, w - 8, &format!("Type {}.", c.setting().kind.expects()), DIM, false); }
            },
            _ => { s.text(x + 5, y, w - 8, "Leave it empty for back to normal.", DIM, false); }
        }
    }
    thumb(s, top, l.body, l.total, look.scroll);
}

fn thumb(s: &mut Screen, top: usize, body: usize, total: usize, scroll: f32) {
    if total <= body { return; }
    let tall = (body * body / total).max(1);
    let at = (scroll / (total - body) as f32 * (body - tall) as f32).round() as usize;
    for y in 0..tall { s.text(s.w - 1, top + (at + y).min(body - 1), 1, "▐", TRACK, false); }
}

/// A list to choose from, `at` in sight.
fn list(s: &mut Screen, title: &str, rows: &[(String, String)], at: usize, x: usize, top: usize, body: usize) {
    let w = s.w - x;
    s.text(x + 3, top, w - 4, title, HOT, true);
    let (top, body) = (top + 2, body - 2);
    let first = at.saturating_sub(body / 2).min(rows.len().saturating_sub(body));
    let names = rows.iter().map(|r| wide(&r.0)).max().unwrap_or(0).min(w / 2);
    for (i, (name, about)) in rows.iter().enumerate().skip(first).take(body) {
        let y = top + i - first;
        if i == at { s.fill(x + 1, y, w - 3, RAISED); s.text(x + 1, y, 1, "▌", HOT, false); }
        s.text(x + 5, y, if about.is_empty() { w - 9 } else { names }, name, if i == at { WHITE } else { TEXT }, i == at);
        s.text(x + 7 + names, y, (w - 9).saturating_sub(names + 2), about, DIM, false);
    }
    thumb(s, top, body, rows.len(), first as f32);
}

/// `dots`: rows of them in a character, 2 or 3; 0 for a terminal without colours, and then no phone.
fn draw(c: &Configurator, look: &Look, l: &Layout, cards: &[Option<Card>], w: usize, h: usize, dots: usize) -> Screen {
    let mut s = Screen::new(w, h);
    if w < 44 || h < 12 {
        s.text(0, 0, w, "Make this terminal larger, please.", TEXT, false);
        return s;
    }
    let x = left(w, h, dots);
    if x > 0 { phone_side(&mut s, c, look, cards, x, dots); }
    else { s.fill(0, 0, w, HOT); s.text(2, 0, w - 4, "ALR settings", INK, true); }
    let (top, body) = body(h, x);
    tabs(&mut s, c, look, x, 1);
    let room = w - x;
    match &c.mode {
        Mode::Choose(at) => {
            let rows: Vec<_> = c.choices().into_iter().map(|(value, about)| match value.as_str() {
                "" => { let v = about.trim_start_matches("back to normal (").trim_end_matches(')'); ("Back to normal".into(), phone_name(v)) }
                "/" => ("A phone of your own…".into(), String::new()),
                "alr" => (phone_name("alr"), "what it really is".into()),
                v => (phone_name(v), about),
            }).collect();
            list(&mut s, "Which phone should apps see?", &rows, *at, x, top, body);
        }
        Mode::Find(text, at) => {
            let rows: Vec<_> = c.matches(text).into_iter().map(|i| { let p = &c.places[i]; (p.label.clone(), if i == 0 || p.section == p.label { String::new() } else { p.section.clone() }) }).collect();
            list(&mut s, &if text.is_empty() { "Which app? Type a part of its name".into() } else { format!("{} “{text}”", if rows.is_empty() { "No app with" } else { "Apps with" }) }, &rows, *at, x, top, body);
        }
        _ => settings(&mut s, c, look, l, x, top),
    }

    let below = h - if h >= 20 { 3 } else { 2 };
    let message = match (&c.broken, &c.message, &c.mode) { (Some(e), ..) => Some((e, true)), (_, _, Mode::Edit(..)) => None, (_, Some((m, bad)), _) => Some((m, *bad)), _ => None };
    if let Some((m, bad)) = message {
        let mut lines = wrap(m, room - 8, 2);
        lines.retain(|l| !l.trim().is_empty());
        for (i, text) in lines.iter().enumerate() {
            let y = below + i + 1 - lines.len();
            s.fill(x + 1, y, room - 3, if bad { DARK_HOT } else { INK });
            if !bad && i == 0 { s.text(x + 3, y, 1, "✓", HOT, true); }
            s.text(x + if bad { 3 } else { 5 }, y, room - 7, text, WHITE, bad);
        }
    }
    let number = matches!(c.setting().kind, Kind::Number(..));
    let keys: &[(&str, &str)] = match &c.mode {
        Mode::Edit(..) => &[("Enter", "save"), ("Esc", "cancel"), ("Ctrl+U", "clear")],
        Mode::Choose(_) | Mode::Find(..) => &[("↑↓", "move"), ("Enter", "choose"), ("Esc", "cancel")],
        _ if number => &[("←→", "app"), ("Enter", "type"), ("- +", "step"), ("Bksp", "normal"), ("/", "find"), ("q", "quit")],
        _ => &[("←→", "app"), ("Enter", "change"), ("Bksp", "normal"), ("/", "find"), ("q", "quit")],
    };
    let (mut at, y) = (x + 2, below + 1);
    for (key, what) in keys {
        let n = wide(key) + 2;
        if at + n + 1 + wide(what) + 1 > w { break; }
        s.fill(at, y, n, RAISED);
        s.text(at + 1, y, n, key, WHITE, true);
        s.text(at + n + 1, y, 20, what, DIM, false);
        at += n + wide(what) + 3;
    }
    s
}

#[derive(Clone, Copy, PartialEq)]
enum Colors { None, Few, All }

impl Colors {
    fn of_terminal() -> Colors {
        let var = |n: &str| std::env::var(n).unwrap_or_default();
        if !var("NO_COLOR").is_empty() { return Colors::None; }
        let term = var("TERM");
        if matches!(var("COLORTERM").as_str(), "truecolor" | "24bit") || term.ends_with("-direct") || ["foot", "xterm-kitty", "xterm-ghostty", "alacritty"].iter().any(|t| term.starts_with(t)) { Colors::All } else { Colors::Few }
    }

    fn style(self, c: &Cell) -> String {
        let bold = if c.bold { ";1" } else { "" };
        match self {
            // The page and what lies on it are told apart by swapping, the terminal's own colours otherwise.
            Colors::None => format!("\x1b[0{bold}{}m", if c.bg == INK { "" } else { ";7" }),
            Colors::Few => format!("\x1b[0{bold};38;5;{};48;5;{}m", few(c.fg), few(c.bg)),
            Colors::All => { let ([r, g, b], [x, y, z]) = (c.fg, c.bg); format!("\x1b[0{bold};38;2;{r};{g};{b};48;2;{x};{y};{z}m") }
        }
    }
}

/// The nearest of the 240 fixed colours that terminals with 256 have.
fn few(c: Rgb) -> u8 {
    let step = |v: u8| match v { 0..=47 => 0, 48..=114 => 1, v => (v - 35) / 40 };
    let size = |i: u8| if i == 0 { 0 } else { 55 + 40 * i as i32 };
    let off = |to: [i32; 3]| c.iter().zip(to).map(|(a, b)| (*a as i32 - b).pow(2)).sum::<i32>();
    let [r, g, b] = c.map(step);
    let grey = ((c.iter().map(|v| *v as i32).sum::<i32>() / 3 - 3) / 10).clamp(0, 23);
    if off([8 + 10 * grey; 3]) < off([r, g, b].map(size)) { 232 + grey as u8 } else { 16 + 36 * r + 6 * g + b }
}

/// The codes that turn what is on the terminal into `new`.
fn changes(old: Option<&Screen>, new: &Screen, colors: Colors) -> String {
    let old = old.filter(|o| (o.w, o.h) == (new.w, new.h));
    let mut out = String::new();
    if old.is_none() { out += "\x1b[0m\x1b[2J"; }
    let mut style = String::new();
    let mut next = usize::MAX;
    for (i, cell) in new.cells.iter().enumerate() {
        // Half of a wide character is drawn with the other half.
        if cell.c == '\0' { continue; }
        let n = columns(cell.c).max(1);
        if old.is_some_and(|o| o.cells[i..(i + n).min(o.cells.len())] == new.cells[i..(i + n).min(new.cells.len())]) { continue; }
        if next != i || i % new.w == 0 { out += &format!("\x1b[{};{}H", i / new.w + 1, i % new.w + 1); }
        let s = colors.style(cell);
        if s != style { out += &s; style = s; }
        out.push(cell.c);
        next = i + n;
    }
    out
}

/// The first key in `bytes` and its length. None: the rest of it has yet to arrive.
fn decode(bytes: &[u8]) -> Option<(Option<Key>, usize)> {
    let key = |k| Some((Some(k), 1));
    match bytes[0] {
        b'\r' | b'\n' => key(Key::Enter),
        b'\t' => key(Key::Tab),
        3 | 4 => key(Key::Quit),
        8 | 127 => key(Key::Erase),
        21 => key(Key::Clear),
        27 => match bytes.get(1) {
            Some(b'[' | b'O') => {
                let end = 2 + bytes[2..].iter().position(|b| (0x40..=0x7e).contains(b))?;
                let k = match (bytes[end], &bytes[2..end]) {
                    (b'A', _) => Key::Up,
                    (b'B', _) => Key::Down,
                    (b'C', _) => Key::Right,
                    (b'D', _) => Key::Left,
                    (b'H', _) | (b'~', b"1" | b"7") => Key::Home,
                    (b'F', _) | (b'~', b"4" | b"8") => Key::End,
                    (b'~', b"3") => Key::Delete,
                    (b'~', b"5") => Key::PageUp,
                    (b'~', b"6") => Key::PageDown,
                    (b'Z', _) => Key::BackTab,
                    (b'M', _) if bytes[1] == b'O' => Key::Enter,
                    _ => return Some((None, end + 1)),
                };
                Some((Some(k), end + 1))
            }
            Some(27) => key(Key::Escape),
            Some(_) => Some((None, 2)), // Alt and a key
            None => None,
        },
        0..=31 => Some((None, 1)),
        first => {
            let n = match first { 0..=0x7f => 1, 0xc0..=0xdf => 2, 0xe0..=0xef => 3, 0xf0..=0xf7 => 4, _ => return Some((None, 1)) };
            if bytes.len() < n { return None; }
            let c = std::str::from_utf8(&bytes[..n]).ok().and_then(|s| s.chars().next()).filter(|c| !c.is_control());
            Some((c.map(Key::Char), n))
        }
    }
}

/// The terminal as it was, again, however this ends.
struct Raw(libc::termios);

impl Raw {
    fn start() -> Result<Self, String> {
        // SAFETY: tcgetattr fills the struct, which is only used when it succeeds.
        unsafe {
            let mut old: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(0, &mut old) != 0 { return Err(format!("terminal: {}", std::io::Error::last_os_error())); }
            let mut raw = old;
            libc::cfmakeraw(&mut raw);
            if libc::tcsetattr(0, libc::TCSAFLUSH, &raw) != 0 { return Err(format!("terminal: {}", std::io::Error::last_os_error())); }
            let raw = Raw(old);
            print!("\x1b[?1049h\x1b[?25l");
            Ok(raw)
        }
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        let mut out = std::io::stdout();
        let _ = out.write_all(b"\x1b[0m\x1b[?25h\x1b[?1049l").and_then(|_| out.flush());
        // SAFETY: the attributes come from tcgetattr.
        unsafe { libc::tcsetattr(0, libc::TCSAFLUSH, &self.0); }
    }
}

fn size() -> (usize, usize) {
    // SAFETY: TIOCGWINSZ fills the struct it is given.
    let s = unsafe { let mut s: libc::winsize = std::mem::zeroed(); libc::ioctl(1, libc::TIOCGWINSZ, &mut s); s };
    if s.ws_col == 0 || s.ws_row == 0 { (80, 24) } else { (s.ws_col.into(), s.ws_row.into()) }
}

/// Whether there is something to read within `ms`.
fn ready(ms: i32) -> bool {
    let mut fd = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
    // SAFETY: one valid pollfd.
    unsafe { libc::poll(&mut fd, 1, ms) > 0 }
}


pub fn run(mut c: Configurator, icons: Vec<Source>) -> Result<(), String> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() || std::env::var("TERM").as_deref() == Ok("dumb") {
        return Err("this needs a terminal; `alr config` works everywhere".into());
    }
    let colors = Colors::of_terminal();
    // Fonts often lack the characters with six dots; these terminals draw them themselves.
    let six = std::env::var("TERM").is_ok_and(|t| ["foot", "xterm-kitty", "xterm-ghostty", "alacritty"].iter().any(|n| t.starts_with(n)));
    let dots = if colors == Colors::None { 0 } else if six { 3 } else { 2 };
    let mut cards: Vec<Option<Card>> = c.places.iter().map(|_| None).collect();
    let (tell, news) = std::sync::mpsc::channel();
    // Reading them takes a moment the first time; nothing waits for it.
    std::thread::spawn(move || for s in icons {
        let (icon, label) = crate::icon::cached(&s.dir, &s.stamp, &s.apks);
        if tell.send((s.package, icon.as_ref().and_then(Card::new), label)).is_err() { return; }
    });
    let raw = Raw::start()?;
    let (mut before, mut bytes): (Option<Screen>, _) = (None, Vec::new());
    let mut look: Option<Look> = None;
    let (mut last, mut moving, mut fresh, mut loading) = (Instant::now(), false, true, true);
    loop {
        fresh |= c.reload();
        while loading {
            match news.try_recv() {
                Ok((package, card, label)) => {
                    if let Some(i) = c.places.iter().position(|p| p.section == package) {
                        cards[i] = card;
                        if let Some(label) = label.filter(|_| c.places[i].label == package) { c.places[i].label = label; }
                        fresh = true;
                    }
                }
                Err(e) => { loading = e == std::sync::mpsc::TryRecvError::Empty; break; }
            }
        }
        let (w, h) = size();
        if fresh || moving || before.as_ref().is_none_or(|b| (b.w, b.h) != (w, h)) {
            let l = Layout::new(&c, w, h, dots);
            let to = Look::settled(&c, &l);
            // After a rest, start with a short step.
            let dt = if moving { last.elapsed().as_secs_f32().min(0.05) } else { 0.016 };
            last = Instant::now();
            let look = look.get_or_insert_with(|| Look { rise: 0.0, ..Look::settled(&c, &l) });
            moving = look.step(&to, dt);
            let screen = draw(&c, look, &l, &cards, w, h, dots);
            let new = changes(before.as_ref(), &screen, colors);
            if !new.is_empty() {
                let mut out = std::io::stdout().lock();
                out.write_all(format!("\x1b[?2026h{new}\x1b[?2026l").as_bytes()).and_then(|_| out.flush()).map_err(|e| e.to_string())?;
            }
            before = Some(screen);
            fresh = false;
        }
        // Come back now and then for a new window size or a file changed elsewhere.
        let wait = if moving { 16u64.saturating_sub(last.elapsed().as_millis() as u64) as i32 } else if loading { 40 } else { 300 };
        if !ready(wait) { continue; }
        let mut chunk = [0; 256];
        // Not through std's stdin: `ready` cannot see what that keeps in its buffer.
        // SAFETY: reads at most what `chunk` holds.
        match unsafe { libc::read(0, chunk.as_mut_ptr().cast(), chunk.len()) } {
            n @ 1.. => bytes.extend_from_slice(&chunk[..n as usize]),
            0 => return Ok(()),
            _ => match std::io::Error::last_os_error() {
                e if e.kind() == std::io::ErrorKind::Interrupted => continue,
                e => { drop(raw); return Err(format!("terminal: {e}")); }
            },
        }
        while !bytes.is_empty() {
            let (key, used) = match decode(&bytes) {
                Some(k) => k,
                None if ready(50) => break,
                None if bytes == [27] => (Some(Key::Escape), 1),
                None => (None, bytes.len()),
            };
            bytes.drain(..used);
            if key.is_some_and(|k| !c.key(k)) { return Ok(()); }
        }
        fresh = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configurator::tests::{finish, sample, select};

    fn at_rest(c: &Configurator, w: usize, h: usize, dots: usize) -> Screen {
        let l = Layout::new(c, w, h, dots);
        let cards: Vec<_> = c.places.iter().map(|_| None).collect();
        draw(c, &Look::settled(c, &l), &l, &cards, w, h, dots)
    }
    fn line(s: &Screen, y: usize) -> String { s.cells[y * s.w..(y + 1) * s.w].iter().map(|c| c.c).filter(|c| *c != '\0').collect() }

    #[test]
    fn every_line_fills_the_screen_exactly() {
        let mut c = sample("draw", "memory = 2048\n[\"z.b\"]\naudio = false\nsize = \"1280x720\"\n");
        c.places[1].label = "日本\x1b[31m\u{202e}e\u{301} app with a rather long name".into();
        for (w, h) in [(1, 1), (20, 5), (44, 12), (79, 24), (88, 22), (200, 60), (300, 22)] {
            for name in ["size", "phone", "microg_sha256"] {
                select(&mut c, name);
                for step in 0..6 {
                    c.place = step % 3;
                    c.message = (step == 1).then(|| ("wrong ".repeat(60), true));
                    c.mode = match step { 2 => Mode::Choose(3), 3 => Mode::Edit("/a/very/long/日本".repeat(12).chars().collect(), 100), 4 => Mode::Edit(vec![], 0), 5 => Mode::Find("日".into(), 0), _ => Mode::Browse };
                    let s = at_rest(&c, w, h, [0, 2, 3][step % 3]);
                    assert_eq!(s.cells.len(), w * h);
                    for y in 0..h {
                        let l = line(&s, y);
                        assert!(!l.chars().any(|c| c.is_control()));
                        assert_eq!(wide(&l), w, "{w}x{h} {name} {step}: {l:?}");
                    }
                }
            }
        }
        finish(c);
    }

    #[test]
    fn the_selected_setting_is_in_sight() {
        let mut c = sample("sight", "");
        for s in shown() {
            select(&mut c, s.name);
            for (w, h) in [(80, 12), (100, 30), (60, 20)] {
                let screen = at_rest(&c, w, h, 2);
                assert!((0..h).any(|y| { let l = line(&screen, y); l.contains('▌') && l.contains(&field(s.name)) }), "{} {w}x{h}", s.name);
            }
        }
        finish(c);
    }

    #[test]
    fn only_what_changed_is_sent_and_it_comes_to_rest() {
        let mut c = sample("rest", "");
        let first = at_rest(&c, 100, 30, 2);
        assert!(changes(Some(&first), &at_rest(&c, 100, 30, 2), Colors::All).is_empty());
        let l = Layout::new(&c, 100, 30, 2);
        let mut look = Look { rise: 0.0, ..Look::settled(&c, &l) };
        (c.place, c.at) = (2, 9);
        let l = Layout::new(&c, 100, 30, 2);
        let to = Look::settled(&c, &l);
        let frames = (1..500).find(|_| !look.step(&to, 0.016)).unwrap();
        assert!((5..50).contains(&frames), "{frames}");
        assert!(changes(None, &first, Colors::Few).contains("48;5;") && !changes(None, &first, Colors::None).contains("48;"));
        finish(c);
    }

    #[test]
    fn dots_become_characters() {
        let (a, b) = ([255, 0, 0], [0, 0, 255]);
        for (dots, c) in [(vec![a, a, b, b], '▀'), (vec![a, b, a, b], '▌'), (vec![b, a, b, b], '▝'), (vec![a, b, b, b, b, b], '\u{1fb00}'), (vec![a, b, a, b, a, b], '▌'),
            (vec![a, a, a, a, b, b], '\u{1fb0e}'), (vec![a, a, a, a, a, b], '\u{1fb1d}'), (vec![a; 4], ' ')] {
            let cell = block(&dots);
            assert_eq!((cell.c, cell.fg), (c, a));
        }
    }

    #[test]
    fn colors_of_a_poorer_terminal() { assert_eq!([few([0, 0, 0]), few([255, 255, 255]), few([255, 95, 0]), few([128, 128, 128])], [16, 231, 202, 244]); }

    #[test]
    fn keys() {
        assert!(matches!(decode(b"\x1b[A"), Some((Some(Key::Up), 3))));
        assert!(matches!(decode(b"\x1bOBx"), Some((Some(Key::Down), 3))));
        assert!(matches!(decode(b"\x1b[3~"), Some((Some(Key::Delete), 4))));
        assert!(matches!(decode(b"\x1b[200~"), Some((None, 6))));
        assert!(matches!(decode("é".as_bytes()), Some((Some(Key::Char('é')), 2))));
        assert!(decode(b"\x1b").is_none() && decode(b"\x1b[").is_none() && decode(&"é".as_bytes()[..1]).is_none());
    }
}
