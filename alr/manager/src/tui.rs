//! The configurator in a terminal. The settings are text; where the terminal can show pictures, `scene.rs` adds the name
//! of the app in large type, the icons, and a phone that shows what the settings do.

use crate::configurator::{readable, shown, Configurator, From, Key, Mode, GROUPS};
use crate::config::{Kind, Setting};
use crate::picture::{self, Picture, Way};
use crate::scene::{self, Card, Phone, HOT, INK};
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

type Rgb = [u8; 3];
const WHITE: Rgb = [255, 255, 255];
/// Less important, on the ground and on the selected line.
const FAINT: Rgb = [0x55, 0x12, 0x04];
const PALE: Rgb = [0xcd, 0xc3, 0xbf];

/// Where an app's icon is to be found.
pub struct Source { pub package: String, pub stamp: String, pub dir: PathBuf, pub apks: Vec<PathBuf> }

/// How this terminal shows pictures, and how many pixels a character has.
#[derive(Clone, Copy, PartialEq)]
struct Pictures { way: Way, cell: (usize, usize) }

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

/// A picture on empty ground, its corner at a character.
struct Tile { x: usize, y: usize, picture: Picture }

struct Screen { w: usize, h: usize, cells: Vec<Cell>, tiles: Vec<Tile> }

impl Screen {
    fn new(w: usize, h: usize) -> Self { Screen { w, h, cells: vec![Cell { c: ' ', fg: INK, bg: HOT, bold: false }; w * h], tiles: vec![] } }

    fn fill(&mut self, x: usize, y: usize, w: usize, bg: Rgb) {
        for x in x..(x + w).min(self.w) { if y < self.h { self.cells[y * self.w + x] = Cell { c: ' ', fg: INK, bg, bold: false }; } }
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

/// Lines without the empty ones `wrap` ends with.
fn lines(text: &str, width: usize, most: usize) -> Vec<String> {
    let mut out = wrap(text, width.max(10), most);
    out.retain(|l| !l.trim().is_empty());
    out
}

fn value(c: &Configurator, name: &str) -> String { shown().find(|s| s.name == name).map(|s| c.value(s).0).unwrap_or_default() }

/// How the phone stands; the one thing here that moves.
#[derive(Clone, Copy)]
struct Look { place: f32, turn: f32, shape: f32, scale: f32 }

impl Look {
    /// Where it comes to rest.
    fn settled(c: &Configurator) -> Look {
        let size = value(c, "size");
        let (w, h) = size.split_once('x').and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))).unwrap_or((1080.0, 2400.0));
        // Without a density of its own, a screen counts as 360 dp wide.
        let normal = w.min(h) / 360.0 * 160.0;
        Look {
            place: c.seen() as f32, turn: (w > h) as u8 as f32, shape: (w.max(h) / w.min(h)).clamp(1.0, 2.6),
            scale: value(c, "density").parse::<f32>().map_or(1.0, |d| (d / normal).clamp(0.5, 1.6)),
        }
    }

    /// Move on by `dt` seconds. False when everything has arrived.
    fn step(&mut self, to: Look, dt: f32) -> bool {
        // Far away pages are not all passed by.
        self.place = self.place.clamp(to.place - 1.0, to.place + 1.0);
        let mut moving = false;
        for (now, to) in [(&mut self.place, to.place), (&mut self.turn, to.turn), (&mut self.shape, to.shape), (&mut self.scale, to.scale)] {
            *now += (to - *now) * (1.0 - (-dt / 0.06).exp());
            if (to - *now).abs() < 0.003 { *now = to; } else { moving = true; }
        }
        moving
    }
}

/// Where things are, in characters. The phone starts at column `phone`, right of the list; 0 without pictures.
struct Layout { name: usize, icons: usize, phone: usize, list: usize, top: usize, body: usize, foot: usize }

impl Layout {
    fn new(w: usize, h: usize, pictures: bool) -> Layout {
        let tall = h >= 20;
        if !pictures || w < 90 || h < 26 {
            let top = if tall { 3 } else { 2 };
            return Layout { name: 0, icons: 0, phone: 0, list: (w - 2).min(84), top, body: h - top - if tall { 3 } else { 2 }, foot: h - if tall { 2 } else { 1 } };
        }
        let name = (h / 8).clamp(3, 7);
        let icons = if h >= 40 { 3 } else { 2 };
        let top = 1 + name + 1 + icons + if h >= 34 { 2 } else { 1 };
        // Names and values stay close enough to read across.
        let list = (w * 9 / 20).clamp(48, 84);
        Layout { name, icons, phone: list + 4, list, top, body: h - top - 3, foot: h - 2 }
    }
}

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

/// The names of the places in a row, for terminals without pictures.
fn names(s: &mut Screen, c: &Configurator, y: usize) {
    let (from, to) = (1, s.w - 1);
    let seen = c.seen();
    let mut starts = vec![0];
    for p in &c.places { starts.push(starts.last().unwrap() + wide(&p.label) + 3); }
    let off = starts[seen].saturating_sub((to - from) / 3).min((starts[c.places.len()]).saturating_sub(to - from));
    for (i, p) in c.places.iter().enumerate() {
        let x = (from + starts[i]) as i32 - off as i32;
        if i == seen { for x in x.max(from as i32)..(x + wide(&p.label) as i32 + 2).min(to as i32) { s.fill(x as usize, y, 1, INK); } }
        s.slice(x + 1, y, (from, to), &p.label, if i == seen { WHITE } else { INK }, i == seen);
    }
}

fn phone_side(s: &mut Screen, c: &Configurator, look: &Look, l: &Layout, cards: &[Option<Card>], (cw, ch): (usize, usize)) {
    let place = c.seen();
    let label = &c.places[place].label;
    let across = s.w - 4;
    match scene::headline(label, across * cw, l.name * ch) {
        Some(picture) => s.tiles.push(Tile { x: 2, y: 1, picture }),
        None => { s.text(2, l.name, across, label, INK, true); }
    }
    if let Some(picture) = scene::row(cards, place, across * cw, l.icons * ch) { s.tiles.push(Tile { x: 2, y: l.name + 2, picture }); }

    let mut phone = phone_name(&value(c, "phone"));
    if let Mode::Choose(at) = c.mode { if let Some(v) = c.choices().get(at).filter(|v| !matches!(v.0.as_str(), "" | "/")) { phone = phone_name(&v.0); } }
    let mut facts = vec![phone];
    for name in ["size", "density", "refresh"] {
        let v = value(c, name);
        if !v.is_empty() { facts.push(if name == "size" { v.replace('x', " × ") } else { shown().find(|s| s.name == name).map(|s| readable(s, &v)).unwrap_or(v) }); }
    }
    s.text(l.phone, l.foot, s.w - l.phone - 2, &facts.join(", "), INK, false);
    let on = |name| value(c, name) == "true";
    let picture = Phone { cards, place: look.place, turn: look.turn, shape: look.shape, scale: look.scale, gestures: on("gestures"), fps: on("mangohud"), log: on("log_hud") }
        .draw((s.w - l.phone - 2) * cw, (l.foot - 1 - l.top) * ch);
    if let Some(picture) = picture { s.tiles.push(Tile { x: l.phone, y: l.top, picture }); }
}

const NAME: usize = 18;

/// What stands behind the name of a setting, and whether it is just what is normal.
fn said(c: &Configurator, setting: &Setting) -> (String, bool) {
    let (value, from) = c.value(setting);
    let text = match setting.kind { Kind::Phone => phone_name(&value), Kind::Size if !value.is_empty() => value.replace('x', " × "), _ => readable(setting, &value) };
    (text, from == From::BuiltIn)
}

/// The lines that open under the selected setting.
fn about(c: &Configurator, width: usize) -> Vec<String> {
    let s = c.setting();
    if let Mode::Edit(..) = c.mode {
        let mut out = vec![String::new()];
        out.extend(match &c.message { Some((m, true)) => lines(m, width, 2), _ => lines(&format!("Type {}. Empty is back to normal.", s.kind.expects()), width, 2) });
        return out;
    }
    let mut help = s.help.to_string();
    if let Some(first) = help.get(..1).map(str::to_uppercase) { help.replace_range(..1, &first); }
    let mut out = lines(&format!("{help}."), width, 3);
    if std::env::var_os(s.var).is_some_and(|v| !v.is_empty()) { out.extend(lines(&format!("{} is set in this terminal and wins.", s.var), width, 2)); }
    out
}

fn settings(s: &mut Screen, c: &Configurator, x: usize, w: usize, top: usize, body: usize) {
    enum Row { Gap, Air, Head(&'static str), Setting(usize), About(usize) }
    let about = about(c, w - 4);
    // Air where there is room for it: between the groups, and around the selected line.
    let least = shown().count() + 2 * GROUPS.len() - 1 + about.len();
    let gap = if least + GROUPS.len() + 2 <= body { 2 } else { 1 };
    let air = gap == 2;
    let (mut rows, mut n, mut chosen) = (vec![], 0, 0);
    for (title, names) in GROUPS {
        if n > 0 { for _ in 0..gap { rows.push(Row::Gap); } }
        rows.push(Row::Head(title));
        for _ in *names {
            if n == c.at { chosen = rows.len(); if air { rows.push(Row::Air); } }
            rows.push(Row::Setting(n));
            if n == c.at { rows.extend((0..about.len()).map(Row::About)); if air { rows.push(Row::Air); } }
            n += 1;
        }
    }
    let scroll = (chosen + about.len() / 2 + 1).saturating_sub(body / 2).min(rows.len().saturating_sub(body)).min(chosen);
    for (y, row) in rows.iter().enumerate().skip(scroll).take(body).map(|(i, r)| (top + i - scroll, r)) {
        match row {
            Row::Gap => {}
            Row::Air => s.fill(x, y, w, INK),
            Row::Head(title) => { s.text(x + 2, y, w - 2, title, INK, true); }
            Row::Setting(n) => {
                let setting = shown().nth(*n).expect("inside the list");
                let (selected, here) = (*n == c.at, c.is_here(setting));
                if selected { s.fill(x, y, w, INK); }
                let (strong, faint) = if selected { (WHITE, PALE) } else { (INK, FAINT) };
                s.text(x + 2, y, NAME - 1, &field(setting.name), strong, selected);
                let (text, normal) = said(c, setting);
                let used = s.text(x + 2 + NAME, y, w - NAME - 4, &text, if normal { faint } else { strong }, here);
                let note = if here { if c.place == 0 { "changed" } else { "only here" } } else if !normal && c.place > 0 { "from every app" } else { "" };
                if NAME + used + note.len() + 6 <= w { s.text(x + w - 2 - note.len(), y, note.len(), note, faint, false); }
            }
            Row::About(i) => {
                s.fill(x, y, w, INK);
                let Mode::Edit(typed, at) = &c.mode else { s.text(x + 2, y, w - 4, &about[*i], PALE, false); continue };
                if *i > 0 { s.text(x + 2, y, w - 4, &about[*i], if matches!(c.message, Some((_, true))) { HOT } else { PALE }, false); continue; }
                let room = w - 4;
                s.fill(x + 2, y, room, WHITE);
                // Keep the cursor in sight in a long value.
                let before: usize = typed[..*at].iter().map(|c| columns(*c)).sum();
                let start = x as i32 + 2 - before.saturating_sub(room - 2) as i32;
                s.slice(start, y, (x + 2, x + 2 + room), &typed.iter().collect::<String>(), INK, false);
                let cursor = (start + before as i32) as usize;
                let under = typed.get(*at).copied().filter(|c| columns(*c) == 1).unwrap_or(' ');
                s.fill(cursor, y, 1, HOT);
                s.text(cursor, y, 1, &under.to_string(), INK, true);
            }
        }
    }
    thumb(s, x + w, top, body, rows.len(), scroll);
}

/// How much of a long list is in sight, and where.
fn thumb(s: &mut Screen, x: usize, top: usize, body: usize, total: usize, scroll: usize) {
    if total <= body { return; }
    let tall = (body * body / total).max(1);
    let at = (scroll * (body - tall)).div_ceil(total - body);
    for y in 0..tall { s.text(x, top + (at + y).min(body - 1), 1, "│", INK, true); }
}

/// A list to choose from, `at` in sight.
#[allow(clippy::too_many_arguments)]
fn list(s: &mut Screen, title: &str, rows: &[(String, String)], at: usize, x: usize, w: usize, top: usize, body: usize) {
    s.text(x + 2, top, w - 2, title, INK, true);
    let (top, body) = (top + 2, body - 2);
    let first = at.saturating_sub(body / 2).min(rows.len().saturating_sub(body));
    let names = rows.iter().map(|r| wide(&r.0)).max().unwrap_or(0).min(w / 2);
    for (i, (name, about)) in rows.iter().enumerate().skip(first).take(body) {
        let y = top + i - first;
        if i == at { s.fill(x, y, w, INK); }
        s.text(x + 2, y, if about.is_empty() { w - 4 } else { names }, name, if i == at { WHITE } else { INK }, i == at);
        s.text(x + 5 + names, y, (w - 6).saturating_sub(names), about, if i == at { PALE } else { FAINT }, false);
    }
    thumb(s, x + w, top, body, rows.len(), first);
}

fn draw(c: &Configurator, look: &Look, cards: &[Option<Card>], w: usize, h: usize, pictures: Option<Pictures>) -> Screen {
    let mut s = Screen::new(w, h);
    if w < 44 || h < 12 {
        s.text(0, 0, w, "Make this terminal larger, please.", INK, false);
        return s;
    }
    let l = Layout::new(w, h, pictures.is_some());
    match pictures { Some(p) if l.phone > 0 => phone_side(&mut s, c, look, &l, cards, p.cell), _ => names(&mut s, c, if h >= 20 { 1 } else { 0 }) }
    let (x, room) = (0, l.list);
    match &c.mode {
        Mode::Choose(at) => {
            let rows: Vec<_> = c.choices().into_iter().map(|(value, about)| match value.as_str() {
                "" => { let v = about.trim_start_matches("back to normal (").trim_end_matches(')'); ("Back to normal".into(), phone_name(v)) }
                "/" => ("A phone of your own…".into(), String::new()),
                "alr" => (phone_name("alr"), "what it really is".into()),
                v => (phone_name(v), about),
            }).collect();
            list(&mut s, "Which phone should apps see?", &rows, *at, x, room, l.top, l.body);
        }
        Mode::Find(text, at) => {
            let rows: Vec<_> = c.matches(text).into_iter().map(|i| { let p = &c.places[i]; (p.label.clone(), if i == 0 || p.section == p.label { String::new() } else { p.section.clone() }) }).collect();
            list(&mut s, &if text.is_empty() { "Type a part of an app's name".into() } else { format!("{} “{text}”", if rows.is_empty() { "No app with" } else { "Apps with" }) }, &rows, *at, x, room, l.top, l.body);
        }
        _ => settings(&mut s, c, x, room, l.top, l.body),
    }

    // The last line says what just happened, or else what the keys do.
    let message = match (&c.broken, &c.message, &c.mode) { (Some(e), ..) => Some((e, true)), (_, _, Mode::Edit(..)) => None, (_, Some((m, bad)), _) => Some((m, *bad)), _ => None };
    if let Some((m, bad)) = message {
        let lines = lines(m, room - 4, if bad { 2 } else { 1 });
        for (i, text) in lines.iter().enumerate() {
            let y = l.foot + i + 1 - lines.len();
            if bad { s.fill(x, y, room, INK); }
            s.text(x + 2, y, room - 4, text, if bad { WHITE } else { INK }, true);
        }
        return s;
    }
    let number = matches!(c.setting().kind, Kind::Number(..));
    let keys: &[(&str, &str)] = match &c.mode {
        Mode::Edit(..) => &[("Enter", "save"), ("Esc", "cancel"), ("Ctrl+U", "clear")],
        Mode::Choose(_) | Mode::Find(..) => &[("↑↓", "move"), ("Enter", "choose"), ("Esc", "cancel")],
        _ if number => &[("←→", "app"), ("Enter", "type"), ("- +", "step"), ("Backspace", "normal"), ("/", "find"), ("q", "quit")],
        _ => &[("←→", "app"), ("Enter", "change"), ("Backspace", "normal"), ("/", "find"), ("q", "quit")],
    };
    let mut at = x + 2;
    for (key, what) in keys {
        if at + wide(key) + 1 + wide(what) > room + 2 { break; }
        at += s.text(at, l.foot, 20, key, INK, true) + 1;
        at += s.text(at, l.foot, 20, what, INK, false) + 3;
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
            // The ground and what lies on it are told apart by swapping, the terminal's own colours otherwise.
            Colors::None => format!("\x1b[0{bold}{}m", if c.bg == HOT { "" } else { ";7" }),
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
fn changes(old: Option<&Screen>, new: &Screen, colors: Colors, pictures: Option<Pictures>) -> String {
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
    let Some(p) = pictures else { return out };
    for (i, t) in new.tiles.iter().enumerate() {
        let before = old.and_then(|o| o.tiles.iter().find(|o| (o.x, o.y) == (t.x, t.y)));
        let Some(area) = before.map_or(Some((0, 0, t.picture.w, t.picture.h)), |b| t.picture.differs(&b.picture, p.cell)) else { continue };
        // Kitty swaps whole pictures, sixels are painted over.
        let (x, y, part) = if p.way == Way::Kitty { (0, 0, None) } else { (area.0, area.1, Some(t.picture.part(area))) };
        out += &format!("\x1b[{};{}H", t.y + y / p.cell.1 + 1, t.x + x / p.cell.0 + 1);
        out += &part.as_ref().unwrap_or(&t.picture).codes(p.way, i + 1);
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



/// A picture of one app's name must not stay when the next one's name is written in text, so tiles that go are painted
/// over by starting afresh.
fn lost(old: &Screen, new: &Screen) -> bool { old.tiles.iter().any(|o| !new.tiles.iter().any(|n| (n.x, n.y) == (o.x, o.y))) }

/// Pixels of a character, if the terminal says.
fn cell() -> Option<(usize, usize)> {
    // SAFETY: TIOCGWINSZ fills the struct it is given.
    let s = unsafe { let mut s: libc::winsize = std::mem::zeroed(); libc::ioctl(1, libc::TIOCGWINSZ, &mut s); s };
    let cell = ((s.ws_xpixel as usize).checked_div(s.ws_col.into())?, (s.ws_ypixel as usize).checked_div(s.ws_row.into())?);
    (cell.0 >= 4 && cell.1 >= 8).then_some(cell)
}

/// What has come in on the keyboard's side. None at the end of it.
fn take(bytes: &mut Vec<u8>) -> Result<Option<()>, String> {
    let mut chunk = [0; 256];
    // Not through std's stdin: `ready` cannot see what that keeps in its buffer.
    // SAFETY: reads at most what `chunk` holds.
    match unsafe { libc::read(0, chunk.as_mut_ptr().cast(), chunk.len()) } {
        n @ 1.. => bytes.extend_from_slice(&chunk[..n as usize]),
        0 => return Ok(None),
        _ => match std::io::Error::last_os_error() {
            e if e.kind() == std::io::ErrorKind::Interrupted => {}
            e => return Err(format!("terminal: {e}")),
        },
    }
    Ok(Some(()))
}

/// Whether and how the terminal shows pictures. What was typed meanwhile ends up in `bytes`.
fn way(bytes: &mut Vec<u8>) -> Option<Way> {
    let mut out = std::io::stdout();
    out.write_all(picture::QUESTION.as_bytes()).and_then(|_| out.flush()).ok()?;
    let end = Instant::now() + Duration::from_millis(500);
    loop {
        if let Some((way, rest)) = picture::answer(bytes) { *bytes = rest; return way; }
        if !ready(end.checked_duration_since(Instant::now())?.as_millis() as i32) { return None; }
        take(bytes).ok()??;
    }
}

pub fn run(mut c: Configurator, icons: Vec<Source>) -> Result<(), String> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() || std::env::var("TERM").as_deref() == Ok("dumb") {
        return Err("this needs a terminal; `alr config` works everywhere".into());
    }
    let colors = Colors::of_terminal();
    let mut cards: Vec<Option<Card>> = c.places.iter().map(|_| None).collect();
    let (tell, news) = std::sync::mpsc::channel();
    // Reading them takes a moment the first time; nothing waits for it.
    std::thread::spawn(move || for s in icons {
        let (icon, label) = crate::icon::cached(&s.dir, &s.stamp, &s.apks);
        if tell.send((s.package, icon.as_ref().and_then(Card::new), label)).is_err() { return; }
    });
    let raw = Raw::start()?;
    let mut bytes = Vec::new();
    let way = if colors == Colors::None { None } else { way(&mut bytes) };
    let mut before: Option<(Screen, Option<Pictures>)> = None;
    let mut look = Look::settled(&c);
    let (mut last, mut moving, mut fresh, mut loading) = (Instant::now(), false, true, true);
    loop {
        while !bytes.is_empty() {
            let (key, used) = match decode(&bytes) {
                Some(k) => k,
                None if ready(50) => break,
                None if bytes == [27] => (Some(Key::Escape), 1),
                None => (None, bytes.len()),
            };
            bytes.drain(..used);
            if key.is_some_and(|k| !c.key(k)) { return Ok(()); }
            fresh = true;
        }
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
        let pictures = way.zip(cell()).map(|(way, cell)| Pictures { way, cell });
        if fresh || moving || before.as_ref().is_none_or(|(b, p)| (b.w, b.h, *p) != (w, h, pictures)) {
            // After a rest, start with a short step.
            let dt = if moving { last.elapsed().as_secs_f32().min(0.05) } else { 0.016 };
            last = Instant::now();
            moving = look.step(Look::settled(&c), dt) && pictures.is_some();
            let screen = draw(&c, &look, &cards, w, h, pictures);
            let new = changes(before.as_ref().filter(|(b, p)| *p == pictures && !lost(b, &screen)).map(|b| &b.0), &screen, colors, pictures);
            if !new.is_empty() {
                let mut out = std::io::stdout().lock();
                out.write_all(format!("\x1b[?2026h{new}\x1b[?2026l").as_bytes()).and_then(|_| out.flush()).map_err(|e| e.to_string())?;
            }
            before = Some((screen, pictures));
            fresh = false;
        }
        // Come back now and then for a new window size or a file changed elsewhere.
        let wait = if moving { 16u64.saturating_sub(last.elapsed().as_millis() as u64) as i32 } else if loading { 40 } else { 300 };
        if !ready(wait) { continue; }
        match take(&mut bytes) { Ok(Some(())) => {} Ok(None) => return Ok(()), Err(e) => { drop(raw); return Err(e); } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configurator::tests::{finish, sample, select};

    const SIXEL: Option<Pictures> = Some(Pictures { way: Way::Sixel, cell: (7, 15) });

    fn at_rest(c: &Configurator, w: usize, h: usize, pictures: Option<Pictures>) -> Screen {
        let cards: Vec<_> = c.places.iter().map(|_| None).collect();
        draw(c, &Look::settled(c), &cards, w, h, pictures)
    }
    fn line(s: &Screen, y: usize) -> String { s.cells[y * s.w..(y + 1) * s.w].iter().map(|c| c.c).filter(|c| *c != '\0').collect() }

    #[test]
    fn every_line_fills_the_screen_exactly() {
        let mut c = sample("draw", "memory = 2048\n[\"z.b\"]\naudio = false\nsize = \"1280x720\"\n");
        c.places[1].label = "日本\x1b[31m\u{202e}e\u{301} app with a rather long name".into();
        for (w, h) in [(1, 1), (20, 5), (44, 12), (79, 24), (90, 26), (200, 60), (300, 26)] {
            for name in ["size", "phone", "microg_sha256"] {
                select(&mut c, name);
                for step in 0..6 {
                    c.place = step % 3;
                    c.message = (step == 1).then(|| ("wrong ".repeat(60), true));
                    c.mode = match step { 2 => Mode::Choose(3), 3 => Mode::Edit("/a/very/long/日本".repeat(12).chars().collect(), 100), 4 => Mode::Edit(vec![], 0), 5 => Mode::Find("日".into(), 0), _ => Mode::Browse };
                    let s = at_rest(&c, w, h, SIXEL.filter(|_| step != 0));
                    for y in 0..h {
                        let l = line(&s, y);
                        assert!(!l.chars().any(|c| c.is_control()));
                        assert_eq!(wide(&l), w, "{w}x{h} {name} {step}: {l:?}");
                    }
                    // Pictures lie on empty ground, whole characters large, and leave the last line free: it would scroll.
                    for t in &s.tiles {
                        let (tw, th) = (t.picture.w / 7, t.picture.h / 15);
                        assert!(t.picture.w == tw * 7 && t.picture.h == th * 15 && t.x + tw <= w && t.y + th < h);
                        for y in t.y..t.y + th { assert!(s.cells[y * w + t.x..][..tw].iter().all(|c| c.c == ' ' && c.bg == HOT), "{w}x{h} {name} {step}"); }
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
            for (w, h, p) in [(80, 12, None), (100, 30, SIXEL), (60, 20, SIXEL)] {
                let screen = at_rest(&c, w, h, p);
                assert!((1..h).any(|y| line(&screen, y).contains(&field(s.name)) && screen.cells[y * w..(y + 1) * w].iter().any(|c| c.bg == INK)), "{} {w}x{h}", s.name);
            }
        }
        finish(c);
    }

    #[test]
    fn only_what_changed_is_sent_and_it_comes_to_rest() {
        let mut c = sample("rest", "");
        let first = at_rest(&c, 100, 30, SIXEL);
        assert_eq!(first.tiles.len(), 3);
        assert!(changes(Some(&first), &at_rest(&c, 100, 30, SIXEL), Colors::All, SIXEL).is_empty());
        c.at = 1;
        assert!(!changes(Some(&first), &at_rest(&c, 100, 30, SIXEL), Colors::All, SIXEL).contains("\x1bP"), "text alone");
        let mut look = Look::settled(&c);
        c.place = 2;
        let frames = (1..500).find(|_| !look.step(Look::settled(&c), 0.016)).unwrap();
        assert!((5..30).contains(&frames), "{frames}");
        assert!(changes(None, &first, Colors::Few, None).contains("48;5;") && !changes(None, &first, Colors::None, None).contains("48;"));
        c.places[2].label = "日本".into();
        assert!(lost(&first, &at_rest(&c, 100, 30, SIXEL)), "a name in text takes the place of a picture");
        finish(c);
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
