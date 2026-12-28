//! The configurator in a terminal. Drawn with plain escape codes; colours are the terminal's own.

use crate::configurator::{readable, shown, Configurator, From, Key, Mode, GROUPS};
use std::io::{IsTerminal, Write};

const BOLD: &str = "1";
const DIM: &str = "2";
const HERE: &str = "1;32";
const BAD: &str = "1;31";
const SELECTED: &str = "7";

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

fn paint(style: &str, text: &str) -> String {
    if style.is_empty() { text.into() } else { format!("\x1b[{style}m{text}\x1b[0m") }
}

/// The part of `rows` that fits, with row `at` in sight, as exactly `height` rows.
fn window(mut rows: Vec<String>, at: usize, height: usize, width: usize) -> Vec<String> {
    let first = at.saturating_sub(height / 2).min(rows.len().saturating_sub(height));
    rows.drain(..first);
    rows.resize(height, " ".repeat(width));
    rows
}

fn places(c: &Configurator, width: usize, height: usize) -> Vec<String> {
    let rows = c.places.iter().enumerate().map(|(i, p)| {
        let own = i > 0 && c.has_own(p);
        let text = fit(&format!(" {} {}", if own { "•" } else { " " }, p.label), width);
        paint(match (i == c.place, c.on_places) { (true, true) => SELECTED, (true, false) => BOLD, _ => "" }, &text)
    }).collect();
    window(rows, c.place, height, width)
}

fn settings(c: &Configurator, width: usize, height: usize) -> Vec<String> {
    let (mut rows, mut at, mut n) = (vec![], 0, 0);
    let value_width = width.saturating_sub(18 + 13).clamp(10, 28);
    for (title, names) in GROUPS {
        if !rows.is_empty() { rows.push(" ".repeat(width)); }
        rows.push(paint(DIM, &fit(&format!("  {title}"), width)));
        for setting in shown().skip(n).take(names.len()) {
            let (value, from) = c.value(setting);
            let here = c.is_here(setting);
            let from = match from { _ if here => "set here", From::EveryApp => "every app", From::ThisApp => "this app", From::BuiltIn => "" };
            let line = format!(" {} {} {} {from}", if here { "•" } else { " " }, fit(setting.name, 14), fit(&readable(setting, &value), value_width));
            let selected = n == c.at;
            if selected { at = rows.len(); }
            rows.push(paint(match (selected, c.on_places) { (true, false) => SELECTED, (true, true) => BOLD, _ if here => HERE, _ => "" }, &fit(&line, width)));
            n += 1;
        }
    }
    window(rows, at, height, width)
}

fn choices(c: &Configurator, at: usize, width: usize, height: usize) -> Vec<String> {
    let rows = c.choices().iter().enumerate().map(|(i, (value, about))| {
        let name = if matches!(value.as_str(), "" | "/") { about.clone() } else { format!("{} {about}", fit(value, 18)) };
        paint(if i == at { SELECTED } else { "" }, &fit(&format!("   {name}"), width))
    }).collect();
    window(rows, at, height, width)
}

/// The whole screen as lines, each `width` columns.
pub fn draw(c: &Configurator, width: usize, height: usize) -> Vec<String> {
    if width < 44 || height < 12 {
        let mut out = vec![fit("Make this terminal larger, please.", width)];
        out.resize(height, " ".repeat(width));
        return out;
    }
    let both = width >= 80;
    let left = if both { 28 } else { width };
    let right = if both { width - left - 1 } else { width };
    let body = height - 7;
    let mut out = vec![
        paint(BOLD, &fit(&format!(" ALR settings: {}", c.places[c.place].label), width)),
        paint(DIM, &"─".repeat(width)),
    ];
    let main = || match c.mode { Mode::Choose(at) => choices(c, at, right, body), _ => settings(c, right, body) };
    if both {
        out.extend(places(c, left, body).iter().zip(main()).map(|(l, r)| format!("{l}{}{r}", paint(DIM, "│"))));
    } else {
        out.extend(if c.on_places { places(c, left, body) } else { main() });
    }
    out.push(paint(DIM, &"─".repeat(width)));

    let setting = c.setting();
    let mut about = format!("{}: {}.", setting.name, setting.help);
    if std::env::var_os(setting.var).is_some_and(|v| !v.is_empty()) {
        about = format!("{} is set in this terminal and wins over what you change here.", setting.var);
    }
    if c.on_places { about = "Choose whose settings to change. An app uses what is set for every app until it has its own; • marks those.".into(); }
    let text = width - 2;
    let mut say = |style: &str, s: &str, lines| out.extend(wrap(s, text, lines).iter().map(|l| paint(style, &format!(" {l} "))));
    if let Mode::Edit(typed, at) = &c.mode {
        match &c.message { Some((m, true)) => say(BAD, m, 1), _ => say(DIM, &format!("{}. Empty: back to normal.", setting.kind.expects()), 1) }
        let before: usize = typed[..*at].iter().map(|c| columns(*c)).sum();
        // Keep the cursor in sight in a long value.
        let room = text.saturating_sub(setting.name.len() + 3);
        let mut from = 0;
        let mut hidden = 0;
        while before - hidden >= room { hidden += columns(typed[from]); from += 1; }
        let cursor = typed.get(*at).copied().unwrap_or(' ');
        let head: String = typed[from..*at].iter().collect();
        let tail: String = typed.iter().skip(at + 1).collect();
        let used = before - hidden + columns(cursor);
        out.push(format!(" {}: {head}{}{} ", paint(BOLD, setting.name), paint(SELECTED, &cursor.to_string()), fit(&tail, (room + 1).saturating_sub(used))));
    } else if let Some(e) = &c.broken { say(BAD, e, 2); }
    else if let Some((m, bad)) = &c.message { say(if *bad { BAD } else { HERE }, m, 2); }
    else { say("", &about, 2); }
    out.push(" ".repeat(width));
    let keys = match (&c.mode, c.on_places) {
        (Mode::Edit(..), _) => "Enter save   Esc cancel   Ctrl+U clear",
        (Mode::Choose(_), _) => "↑↓ move   Enter choose   Esc cancel",
        (_, true) => "↑↓ move   Enter its settings   q quit",
        _ => "↑↓ move   Enter change   Backspace back to normal   ← apps   q quit",
    };
    out.push(paint(DIM, &fit(&format!(" {keys}"), width)));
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
                    (b'Z', _) => Key::Tab,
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

pub fn run(mut c: Configurator) -> Result<(), String> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() || std::env::var("TERM").as_deref() == Ok("dumb") {
        return Err("this needs a terminal; `alr config` works everywhere".into());
    }
    let raw = Raw::start()?;
    let (mut before, mut bytes) = (String::new(), Vec::new());
    loop {
        c.reload();
        let (w, h) = size();
        let screen = format!("\x1b[?2026h\x1b[H{}\x1b[?2026l", draw(&c, w, h).join("\r\n"));
        if screen != before {
            let mut out = std::io::stdout().lock();
            out.write_all(screen.as_bytes()).and_then(|_| out.flush()).map_err(|e| e.to_string())?;
            before = screen;
        }
        // Come back now and then for a new window size or a file changed elsewhere.
        if !ready(300) { continue; }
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configurator::tests::{finish, sample, select};

    fn plain(line: &str) -> String {
        let mut out = String::new();
        let mut rest = line;
        while let Some(i) = rest.find('\x1b') {
            out += &rest[..i];
            rest = &rest[i + rest[i..].find('m').unwrap() + 1..];
        }
        out + rest
    }

    #[test]
    fn every_line_fills_the_screen_exactly() {
        let mut c = sample("draw", "memory = 2048\n[\"z.b\"]\naudio = false\n");
        c.places[1].label = "日本\x1b[31m\u{202e}e\u{301} app with a rather long name".into();
        for (w, h) in [(20, 5), (44, 12), (79, 24), (80, 24), (200, 60)] {
            for name in ["size", "phone", "microg_sha256"] {
                select(&mut c, name);
                for step in 0..5 {
                    c.on_places = step == 1;
                    c.place = step % 3;
                    c.mode = match step { 2 => Mode::Choose(3), 3 => Mode::Edit("/a/very/long/path".repeat(12).chars().collect(), 100), 4 => Mode::Edit(vec![], 0), _ => Mode::Browse };
                    let lines = draw(&c, w, h);
                    assert_eq!(lines.len(), h);
                    for l in lines {
                        let p = plain(&l);
                        assert!(!p.chars().any(|c| c.is_control()));
                        assert_eq!(p.chars().map(columns).sum::<usize>(), w, "{w}x{h} {name} {step}: {p:?}");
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
            assert!(draw(&c, 80, 12).iter().any(|l| l.contains("\x1b[7m") && l.contains(&format!(" {} ", s.name))), "{}", s.name);
        }
        finish(c);
    }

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
