//! The app's log over its picture: the newest lines, kept here by whoever reads the log.

use super::raster::{text_width, Canvas, Ink, Rect, Weight, BLACK, WHITE};
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

const KEEP: usize = 40;
/// Redrawing costs the thread that shows the app's frames.
const EVERY: Duration = Duration::from_millis(500);

/// `key` is the line without its time and numbers: some apps repeat one for every frame.
struct Line { text: String, key: String, times: u32 }
struct Lines { seen: u64, last: VecDeque<Line> }
static LINES: Mutex<Lines> = Mutex::new(Lines { seen: 0, last: VecDeque::new() });

fn lines() -> MutexGuard<'static, Lines> { LINES.lock().unwrap_or_else(|e| e.into_inner()) }

/// `time level tag message`; debug lines and binary records are left to the log file.
pub fn push(line: &str) {
    if !matches!(level(line), Some('I' | 'W' | 'E' | 'F')) { return; }
    let (time, rest) = line.split_once(' ').unwrap_or(("", line));
    let rest: String = rest.chars().take(300).collect();
    let key = rest.chars().filter(|c| !c.is_ascii_digit()).collect();
    let text = format!("{} {rest}", time.split('.').next().unwrap_or(""));
    let mut l = lines();
    l.seen += 1;
    if let Some(old) = l.last.iter_mut().find(|o| o.key == key) {
        (old.text, old.times) = (text, old.times + 1);
        return;
    }
    if l.last.len() == KEEP { l.last.pop_front(); }
    l.last.push_back(Line { text, key, times: 1 });
}

fn level(line: &str) -> Option<char> {
    let mut w = line.split(' ').nth(1)?.chars();
    w.next().filter(|_| w.next().is_none())
}

pub struct LogView { pub on: bool, drawn: u64, at: Instant }

impl Default for LogView {
    fn default() -> LogView { LogView { on: false, drawn: 0, at: Instant::now() } }
}

impl LogView {
    /// Are there lines to show that are not on the screen yet?
    pub fn stale(&self, now: Instant) -> bool {
        self.on && now.duration_since(self.at) >= EVERY && lines().seen != self.drawn
    }

    pub fn draw(&mut self, c: &mut Canvas, w: f32, h: f32, s: f32) {
        let (size, step, pad) = (12.0 * s, 17.0 * s, 10.0 * s);
        let rows = ((h * 0.36 / step) as usize).clamp(4, KEEP);
        let shown: Vec<(String, u32)> = {
            let l = lines();
            self.drawn = l.seen;
            l.last.iter().skip(l.last.len().saturating_sub(rows)).map(|o| (o.text.clone(), o.times)).collect()
        };
        self.at = Instant::now();
        let bh = (rows as f32 + 1.0) * step + 2.0 * pad;
        c.block(Rect::new(0.0, h - bh, w, bh), BLACK.alpha(0.66));
        let top = h - bh + pad + size;
        c.text("Log", pad, top, size, Weight::Bold, WHITE);
        let hint = "F3 closes";
        c.text(hint, w - pad - text_width(hint, size, Weight::Medium), top, size, Weight::Medium, WHITE.alpha(0.7));
        for (i, (line, times)) in shown.iter().enumerate() {
            let (weight, ink) = match level(line) {
                Some('E' | 'F') => (Weight::Bold, WHITE),
                Some('W') => (Weight::Medium, WHITE),
                _ => (Weight::Medium, Ink(0.72, 1.0)),
            };
            let y = top + (i as f32 + 1.0) * step;
            let count = if *times > 1 { format!("  x{times}") } else { String::new() };
            let room = text_width(&count, size, Weight::Bold);
            c.text(&count, w - pad - room, y, size, Weight::Bold, WHITE);
            c.text(fit(line, w - 2.0 * pad - room, size, weight), pad, y, size, weight, ink);
        }
    }
}

/// As much of the line as fits.
fn fit(line: &str, max: f32, size: f32, weight: Weight) -> &str {
    let mut x = 0.0;
    for (at, ch) in line.char_indices() {
        x += text_width(ch.encode_utf8(&mut [0; 4]), size, weight);
        if x > max { return &line[..at]; }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_lines_and_draws_only_new_ones() {
        let long = Instant::now() + EVERY * 2;
        let mut v = LogView { on: true, ..LogView::default() };
        push("10:00:00.000 D tag chatter");
        push("4 M 0k  4/     %");
        assert_eq!(lines().seen, 0);
        for i in 0..KEEP + 5 { push(&format!("10:00:00.000 {} tag line {} {}", ["I", "W", "E"][i % 3], "z".repeat(i + 1), "word ".repeat(60))); }
        assert_eq!(lines().last.len(), KEEP);
        assert!(lines().last[0].text.contains(" line zzzzzz "), "the oldest five are gone");
        for n in 0..9 { push(&format!("10:00:01.000 E Fence merge {n} failed")); }
        let last = { let l = lines(); (l.last.len(), l.last[KEEP - 1].times, l.last[KEEP - 1].text.clone()) };
        assert_eq!(last, (KEEP, 9, "10:00:01 E Fence merge 8 failed".into()));
        assert!(v.stale(long));
        for (w, h) in [(720, 1600), (1920, 1080), (40, 30)] {
            let mut px = vec![0u8; w * h * 4];
            let mut draw = || v.draw(&mut Canvas { w: w as i32, h: h as i32, px: &mut px }, w as f32, h as f32, 1.2);
            draw();
            let t = Instant::now();
            draw();
            println!("\nredraw {w}x{h}: {:?}", t.elapsed());
            assert!(px[(w * h - 1) * 4 + 3] > 100);
            if let (Some(dir), 720) = (std::env::var_os("ALR_LOG_PICTURE"), w) { std::fs::write(dir, &px).unwrap(); }
        }
        assert!(!v.stale(long), "nothing new");
        assert!(fit("some words", 20.0, 12.0, Weight::Medium).len() < 10);
    }
}
