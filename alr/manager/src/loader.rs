//! What a window shows until its app does: the phone of ALR's logo, a card that flips between the A and the app's icon,
//! over the app's name, and ink that rises as far as the last start of this app says it should be. Once there is
//! something to see, the card flips a last time: the app is on its other side, and it grows into the window.

use crate::icon;
use crate::picture::Picture;
use crate::scene::{self, Card, HOT, INK};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use tiny_skia::*;

/// How long the card takes to become the window.
pub const OPENING: Duration = Duration::from_millis(640);
/// How long an app may show one plain colour, as games do while they start, before it is taken at its word.
const PLAIN: Duration = Duration::from_secs(5);
/// A start nothing is known about.
const USUAL: Duration = Duration::from_secs(6);

/// How far the launch is, told by the thread that prepares it.
#[derive(Default)]
pub struct Stage { at: AtomicU8, gone: AtomicBool }

impl Stage {
    /// From here on another app may be in the way.
    pub fn queued(&self) { self.at.store(1, SeqCst); }
    pub fn ours(&self) { self.at.store(2, SeqCst); }
    /// What an earlier run left is deleted: a picture from now on is the app's.
    pub fn staged(&self) { self.at.store(3, SeqCst); }
    /// The window is no more.
    pub fn leave(&self) { self.gone.store(true, SeqCst); }
    pub fn left(&self) -> bool { self.gone.load(SeqCst) }
}

/// An installed app: where its icon is kept, and how its last start went.
pub struct App { pub dir: PathBuf, pub stamp: String }

pub struct Loading {
    pub stage: Arc<Stage>,
    pub app: Option<App>,
    pub apks: Vec<PathBuf>,
    /// Told once the window is there.
    pub up: mpsc::Sender<()>,
}

/// The last start: how long it took, and whether the app lay on its side.
fn last(dir: &Path) -> Option<(Duration, bool)> {
    let text = std::fs::read_to_string(dir.join("launch.txt")).ok()?;
    let (ms, way) = text.trim().split_once(' ')?;
    Some((Duration::from_millis(ms.parse::<u64>().ok()?.clamp(500, 120_000)), way == "wide"))
}

/// The frame, turned the way the app had it last time. A size the user chose stays.
pub fn turned(app: Option<&App>, (w, h): (i32, i32)) -> (i32, i32) {
    let chosen = std::env::var_os("ALR_FRAME_CHOSEN").is_some() || std::env::var("ALR_AUTO_ROTATE").as_deref() == Ok("0");
    match app.filter(|_| !chosen).and_then(|a| last(&a.dir)) { Some((_, wide)) if wide != (w > h) => (h, w), _ => (w, h) }
}

/// Is this picture, RGBA, all of one colour?
fn plain(pixels: &[u8]) -> bool {
    let mut some = pixels.chunks_exact(4).step_by(37).map(|p| &p[..3]);
    let first = some.next();
    some.all(|p| Some(p) == first)
}

pub struct Loader {
    stage: Arc<Stage>,
    dir: Option<PathBuf>,
    usual: Duration,
    start: Instant,
    queued: Option<Instant>,
    /// Another app holds Android.
    blocked: bool,
    art: mpsc::Receiver<(Option<Card>, Option<String>)>,
    card: Option<Card>,
    name: String,
    first: Option<Instant>,
    seen: Option<(u64, std::time::SystemTime)>,
    /// When the app had something to show.
    done: Option<Instant>,
    still: Option<Still>,
    /// The app's first picture, for the last flip.
    picture: Vec<u8>,
    app: Option<Face>,
}

/// What stays the same between two pictures of one size: the name, and the sides of the card.
struct Still { w: usize, h: usize, cover: Vec<u8>, letter: Face, icon: Face, card: Place }

/// Where the card is, and how it lies.
#[derive(Clone, Copy)]
struct Place { at: (f32, f32), w: f32, h: f32, round: f32, thick: f32, tilt: f32, flip: f32 }

/// A picture on the card, in halving sizes: width, height, and the pixels as wl_shm has them.
struct Face(Vec<(usize, usize, Vec<[u8; 4]>)>);

impl Loader {
    pub fn new(l: Loading) -> Loader {
        let (tell, art) = mpsc::channel();
        let (app, apks) = (l.app, l.apks);
        let dir = app.as_ref().map(|a| a.dir.clone());
        // Reading them takes a moment the first time; nothing waits for it.
        std::thread::spawn(move || {
            let (icon, label) = match &app { Some(a) => icon::cached(&a.dir, &a.stamp, &apks), None => icon::load(&apks) };
            let _ = tell.send((icon.as_ref().and_then(Card::new), label));
        });
        Loader {
            usual: dir.as_deref().and_then(last).map_or(USUAL, |l| l.0),
            stage: l.stage, dir, start: Instant::now(), queued: None, blocked: false, art, card: None, name: String::new(),
            first: None, seen: None, done: None, still: None, picture: vec![], app: None,
        }
    }

    pub fn staged(&self) -> bool { self.stage.at.load(SeqCst) >= 3 }

    /// Look at how the launch goes. True once the app has something to show in `frame`.
    pub fn look(&mut self, frame: &Path) -> bool {
        if let Ok((card, label)) = self.art.try_recv() {
            self.card = card;
            self.name = label.unwrap_or_default();
            self.still = None;
        }
        let waits = self.stage.at.load(SeqCst) == 1;
        if waits && self.queued.is_none() { self.queued = Some(Instant::now()); }
        let blocked = waits && self.queued.is_some_and(|t| t.elapsed() > Duration::from_millis(1100));
        if blocked != self.blocked {
            self.blocked = blocked;
            self.still = None;
        }
        // The time another app took is not this one's.
        if blocked { self.start = Instant::now(); }
        if !self.staged() { return false; }
        let Some(stamp) = crate::window::frame_file_stamp(frame) else { return false };
        let first = *self.first.get_or_insert_with(Instant::now);
        if first.elapsed() < PLAIN {
            if self.seen == Some(stamp) { return false; }
            self.seen = Some(stamp);
            self.picture = std::fs::read(frame).unwrap_or_default();
            if self.picture.is_empty() || plain(&self.picture) { return false; }
        } else {
            self.picture = std::fs::read(frame).unwrap_or_default();
        }
        self.done = Some(Instant::now());
        true
    }

    /// The app's picture is this large. Remember this start for the next one.
    pub fn note(&mut self, (w, h): (i32, i32)) {
        self.app = Face::new(w as usize, h as usize, std::mem::take(&mut self.picture).chunks_exact(4).map(|p| [p[2], p[1], p[0], 255]).collect());
        let Some(dir) = &self.dir else { return };
        let text = format!("{} {}\n", self.start.elapsed().as_millis(), if w > h { "wide" } else { "tall" });
        if let Err(e) = std::fs::write(dir.join("launch.txt"), text) { eprintln!("alr: remember the launch: {e}"); }
    }

    /// How high the ink stands, of 1. It keeps rising when a start takes longer than the last one, but never arrives.
    fn level(&self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.start).as_secs_f32() / self.usual.as_secs_f32();
        if t < 1.0 { t * 0.9 } else { 1.0 - 0.1 * (1.0 - t).exp() }
    }

    /// `opening` goes from 0 to 1 while the card becomes the window.
    pub fn draw(&mut self, to: &mut [u8], (w, h): (i32, i32), opening: Option<f32>) {
        let (w, h) = (w.max(1) as usize, h.max(1) as usize);
        if self.still.as_ref().is_none_or(|s| (s.w, s.h) != (w, h)) { self.still = Still::new(w, h, &self.name, self.blocked, self.card.as_ref()); }
        let Some(s) = &self.still else { return };
        let now = self.done.unwrap_or_else(Instant::now);
        let (flip, lift) = flip(now.saturating_duration_since(self.start).as_secs_f32());
        // The A is on the even sides of the card, the icon on the odd ones.
        let side = ((flip + 90.0) / 180.0).floor() as i64;
        let usual = |n: i64| if n % 2 == 0 { &s.letter } else { &s.icon };
        let mut card = Place { flip, w: s.card.w * lift, h: s.card.h * lift, ..s.card };
        let mut face = usual(side);
        if let Some(p) = opening {
            let p = ease(p);
            let mix = |a: f32, b: f32| a + (b - a) * p;
            // On to the next side, a quarter turn away at least: what is on it cannot be seen yet.
            let flip = mix(flip, (side + 1) as f32 * 180.0);
            if ((flip + 90.0) / 180.0).floor() as i64 > side { face = self.app.as_ref().unwrap_or(usual(side + 1)); }
            card = Place {
                at: (mix(card.at.0, w as f32 / 2.0), mix(card.at.1, h as f32 / 2.0)), w: mix(card.w, w as f32), h: mix(card.h, h as f32),
                round: mix(card.round, 0.0), thick: mix(card.thick, 0.0), tilt: mix(card.tilt, 0.0), flip,
            };
        }
        s.ground(to, self.level(now));
        card.draw(to, w, face);
    }
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (2.0 - 2.0 * t).powi(3) / 2.0 }
}

/// How far around the card is after `t` seconds, in degrees, and how much nearer: it rests on a side, then flips.
fn flip(t: f32) -> (f32, f32) {
    let turns = t / 1.25;
    let p = ease((turns.fract() - 0.3) / 0.7);
    (180.0 * (turns.floor() + p), 1.0 + 0.07 * (p * std::f32::consts::PI).sin())
}

impl Face {
    fn new(w: usize, h: usize, pixels: Vec<[u8; 4]>) -> Option<Face> {
        if w == 0 || h == 0 || pixels.len() < w * h { return None; }
        let mut all = vec![(w, h, pixels)];
        while let Some((w, h, p)) = all.last().filter(|(w, h, _)| *w.min(h) > 64) {
            let (hw, hh) = (w / 2, h / 2);
            let half = (0..hw * hh).map(|i| {
                let at = (i / hw * w + i % hw) * 2;
                std::array::from_fn(|c| ((p[at][c] as u32 + p[at + 1][c] as u32 + p[at + w][c] as u32 + p[at + w + 1][c] as u32 + 2) / 4) as u8)
            }).collect();
            all.push((hw, hh, half));
        }
        Some(Face(all))
    }

    fn of(p: &Pixmap) -> Option<Face> {
        Face::new(p.width() as usize, p.height() as usize, p.pixels().iter().map(|p| [p.blue(), p.green(), p.red(), 255]).collect())
    }

    /// The size that suits a card this wide.
    fn size(&self, w: f32) -> &(usize, usize, Vec<[u8; 4]>) { self.0.iter().rev().find(|f| f.0 as f32 >= w).unwrap_or(&self.0[0]) }
}

/// The colour at `x`, `y` of 0..1, between the four pixels around it.
fn sample((w, h, pixels): &(usize, usize, Vec<[u8; 4]>), x: f32, y: f32) -> [f32; 4] {
    let (x, y) = ((x * *w as f32 - 0.5).clamp(0.0, (w - 1) as f32), (y * *h as f32 - 0.5).clamp(0.0, (h - 1) as f32));
    let (x0, y0) = (x as usize, y as usize);
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (a, b, c, d) = (pixels[y0 * w + x0], pixels[y0 * w + x1], pixels[y1 * w + x0], pixels[y1 * w + x1]);
    std::array::from_fn(|i| (a[i] as f32 * (1.0 - fx) + b[i] as f32 * fx) * (1.0 - fy) + (c[i] as f32 * (1.0 - fx) + d[i] as f32 * fx) * fy)
}

/// The smallest shape without dents around all these points.
fn around(mut dots: Vec<(f32, f32)>) -> Option<tiny_skia::Path> {
    dots.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let half = |dots: &mut dyn Iterator<Item = (f32, f32)>| {
        let mut out: Vec<(f32, f32)> = vec![];
        for p in dots {
            while let [.., a, b] = out[..] {
                if (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0) > 0.0 { break; }
                out.pop();
            }
            out.push(p);
        }
        out.pop();
        out
    };
    let mut all = half(&mut dots.iter().copied());
    all.extend(half(&mut dots.iter().rev().copied()));
    let mut path = PathBuilder::new();
    for (i, (x, y)) in all.into_iter().enumerate() { if i == 0 { path.move_to(x, y) } else { path.line_to(x, y) } }
    path.close();
    path.finish()
}

/// The edge of the card, seen while it flips.
const EDGE: [f32; 4] = [0xb4 as f32, 0xbc as f32, 0xc8 as f32, 255.0];

impl Place {
    fn draw(&self, to: &mut [u8], width: usize, face: &Face) {
        let height = to.len() / 4 / width;
        let (sin, cos) = self.flip.to_radians().sin_cos();
        let (tsin, tcos) = self.tilt.to_radians().sin_cos();
        let eye = 2.4 * self.w.max(self.h);
        let (hw, hh, half) = (self.w / 2.0, self.h / 2.0, self.thick / 2.0);
        let picture = face.size(self.w * 0.9);
        // The whole card, edge included, as one shape: what its two sides span together.
        let mut dots = vec![];
        for (d, x, y) in [half, -half].into_iter().flat_map(|d| [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)].map(|(x, y)| (d, x, y))) {
            for i in 0..=8 {
                let (rs, rc) = (i as f32 / 8.0 * std::f32::consts::FRAC_PI_2).sin_cos();
                let (u, v) = (x * (hw - self.round * (1.0 - rc)), y * (hh - self.round * (1.0 - rs)));
                let grow = eye / (eye + u * sin - d * cos);
                let (a, b) = ((u * cos + d * sin) * grow, v * grow);
                dots.push((self.at.0 + a * tcos - b * tsin, self.at.1 + a * tsin + b * tcos));
            }
        }
        let Some(shape) = around(dots) else { return };
        let b = shape.bounds();
        let span = |from: f32, till: f32, most: usize| from.floor().clamp(0.0, most as f32) as usize..till.ceil().clamp(0.0, most as f32) as usize;
        let (columns, rows) = (span(b.left(), b.right(), width), span(b.top(), b.bottom(), height));
        let Some(mut mask) = Mask::new(columns.len() as u32, rows.len() as u32) else { return };
        mask.fill_path(&shape, FillRule::Winding, true, Transform::from_translate(-(columns.start as f32), -(rows.start as f32)));
        // Where the plane `d` in front of the card's middle is hit, and how much of the pixel it covers there.
        let hit = |a: f32, b: f32, d: f32| -> Option<(f32, f32, f32)> {
            let (over, under) = (a * (eye - d * cos) - eye * d * sin, eye * cos - a * sin);
            if under.abs() < eye * 1e-3 { return None; }
            let u = over / under;
            let near = (eye + u * sin - d * cos) / eye;
            let v = b * near;
            let (x, y) = (u.abs() - hw + self.round, v.abs() - hh + self.round);
            let (out, nx, ny) = if x > 0.0 && y > 0.0 { let l = x.hypot(y); (l, x / l, y / l) } else if x > y { (x, 1.0, 0.0) } else { (y, 0.0, 1.0) };
            let grow = ((eye - d * cos) * under + over * sin) / (under * under);
            let pixel = (nx * grow).hypot(ny * near).max(1e-4);
            Some((u, v, (0.5 - (out - self.round) / pixel).clamp(0.0, 1.0)))
        };
        // The side towards the eye, if one is.
        let front = if eye * cos > half { 1.0 } else if -eye * cos > half { -1.0 } else { 0.0 };
        let line = |y: usize, row: &mut [u8]| {
            let covers = &mask.data()[(y - rows.start) * columns.len()..][..columns.len()];
            for (x, all) in columns.clone().zip(covers).filter(|c| *c.1 > 0) {
                let (dx, dy) = (x as f32 + 0.5 - self.at.0, y as f32 + 0.5 - self.at.1);
                let (a, b) = (dx * tcos + dy * tsin, dy * tcos - dx * tsin);
                let (mut sum, mut cover) = ([0.0; 4], 0.0);
                if front != 0.0 {
                    if let Some((u, v, c)) = hit(a, b, half * front).filter(|h| h.2 > 0.0) {
                        (sum, cover) = (sample(picture, 0.5 + u * front / self.w, 0.5 + v / self.h), c);
                    }
                }
                let all = (*all as f32 / 255.0).max(cover);
                for ((p, s), e) in row[x * 4..x * 4 + 4].iter_mut().zip(sum).zip(EDGE) {
                    *p = (*p as f32 * (1.0 - all) + s * cover + e * (all - cover) + 0.5) as u8;
                }
            }
        };
        let part = &mut to[rows.start * width * 4..rows.end * width * 4];
        // Large cards are shared out, or the last flip would stutter in a wide window.
        let hands = if rows.len() * columns.len() > 200_000 { std::thread::available_parallelism().map_or(1, |n| n.get().min(4)) } else { 1 };
        let each = rows.len().div_ceil(hands * 4).max(1);
        let work = std::sync::Mutex::new(part.chunks_mut(each * width * 4).enumerate());
        let run = || loop {
            let Some((n, some)) = work.lock().unwrap().next() else { return };
            for (i, row) in some.chunks_exact_mut(width * 4).enumerate() { line(rows.start + n * each + i, row); }
        };
        std::thread::scope(|s| {
            for _ in 1..hands { s.spawn(run); }
            run();
        });
    }
}

fn blend(a: u8, b: u8, by: f32) -> u8 { (a as f32 + (b as f32 - a as f32) * by).round() as u8 }

/// For each amount of cover the colour, in the order of wl_shm, with `ink` of the ground gone dark.
fn colours(ink: f32) -> [[u8; 4]; 256] {
    std::array::from_fn(|c| {
        let c = c as f32 / 255.0;
        let by = c + ink - 2.0 * c * ink;
        [blend(HOT[2], INK[2], by), blend(HOT[1], INK[1], by), blend(HOT[0], INK[0], by), 255]
    })
}

impl Still {
    fn new(w: usize, h: usize, name: &str, blocked: bool, icon: Option<&Card>) -> Option<Still> {
        let (fw, fh) = (w as f32, h as f32);
        let edge = (fw.min(fh) * 0.07).round();
        let mut cover = vec![0; w * h];
        let text = if blocked { "Close the other app first" } else { name };
        let (lines, size) = scene::lines(text, fw - 2.0 * edge, fh * 0.22, fh * 0.16);
        for (i, line) in lines.iter().rev().enumerate() {
            let foot = fh - edge - i as f32 * size * scene::PITCH;
            let Some(words) = scene::words(line, fw - 2.0 * edge, size) else { break };
            lay(&mut cover, (w, h), &words, (edge as usize, (foot - words.h as f32 * 0.75).max(0.0) as usize));
        }
        // The card has the shape of the window it will be.
        let tall = if h > w { 0.5 } else { 0.44 };
        let (ch, cw) = (fh * tall, fw * tall);
        let (pw, ph) = (cw.ceil().max(1.0) as u32, ch.ceil().max(1.0) as u32);
        let blank = || { let mut p = Pixmap::new(pw, ph)?; p.fill(Color::WHITE); Some(p) };
        let (mx, my, small) = (pw as f32 / 2.0, ph as f32 / 2.0, cw.min(ch));
        let mut letter = blank()?;
        scene::logo(&mut letter, mx, my, small * 0.8, Color::from_rgba8(HOT[0], HOT[1], HOT[2], 255), None);
        let mut front = blank()?;
        match icon {
            Some(c) => c.draw(&mut front, mx, my, small * 0.68, None),
            None => scene::logo(&mut front, mx, my, small * 0.8, Color::from_rgba8(HOT[0], HOT[1], HOT[2], 255), None),
        }
        let card = Place { at: (fw / 2.0, fh * if h > w { 0.385 } else { 0.4 }), w: cw, h: ch, round: small * 0.12, thick: small * 0.05, tilt: 14.0, flip: 0.0 };
        Some(Still { w, h, cover, letter: Face::of(&letter)?, icon: Face::of(&front)?, card })
    }

    /// Everything but the card. The edge of the ink leans as the card does.
    fn ground(&self, to: &mut [u8], level: f32) {
        let lean = 14f32.to_radians().tan();
        let (w, h) = (self.w as f32, self.h as f32);
        let (dry, wet) = (colours(0.0), colours(1.0));
        // From all below the window to all above it.
        let middle = h + lean * w / 2.0 - level * (h + lean * w);
        for (y, (row, cover)) in to.chunks_exact_mut(self.w * 4).zip(self.cover.chunks_exact(self.w)).enumerate() {
            let depth = y as f32 + 0.5 - middle;
            let whole = if depth <= -lean * w / 2.0 - 1.0 { Some(&dry) } else if depth >= lean * w / 2.0 + 1.0 { Some(&wet) } else { None };
            for (x, (p, c)) in row.chunks_exact_mut(4).zip(cover).enumerate() {
                let c = *c as usize;
                let from = whole.unwrap_or_else(|| {
                    if depth + (x as f32 + 0.5 - w / 2.0) * lean > 0.0 { &wet } else { &dry }
                });
                p.copy_from_slice(&from[c]);
            }
            if whole.is_none() {
                // The pixel the edge goes through, and its neighbours, for a smooth one.
                let cross = w / 2.0 - depth / lean;
                for x in (cross - 4.0).max(0.0) as usize..((cross + 5.0).max(0.0) as usize).min(self.w) {
                    let ink = (depth + (x as f32 + 0.5 - w / 2.0) * lean + 0.5).clamp(0.0, 1.0);
                    let c = cover[x] as usize;
                    for i in 0..3 { row[x * 4 + i] = blend(dry[c][i], wet[c][i], ink); }
                }
            }
        }
    }
}

/// White words on black, added to the cover.
fn lay(cover: &mut [u8], (w, h): (usize, usize), words: &Picture, (left, top): (usize, usize)) {
    for (y, line) in words.dots.chunks_exact(words.w).enumerate().take_while(|(y, _)| top + y < h) {
        for (x, d) in line.iter().enumerate().take_while(|(x, _)| left + x < w) {
            let c = &mut cover[(top + y) * w + left + x];
            *c = (*c).max(d[0]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loader(dir: Option<PathBuf>, apks: Vec<PathBuf>) -> (Loader, Arc<Stage>) {
        let stage = Arc::new(Stage::default());
        let app = dir.map(|dir| App { dir, stamp: "1".into() });
        (Loader::new(Loading { stage: stage.clone(), app, apks, up: mpsc::channel().0 }), stage)
    }

    #[test]
    fn waits_for_a_picture_of_this_run_with_something_in_it() {
        let dir = std::env::temp_dir().join(format!("alr-loader-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let frame = dir.join("frame.rgba");
        let (mut l, stage) = loader(Some(dir.clone()), vec![]);
        let mut picture = vec![9u8; 400 * 4];
        picture[37 * 4] = 200;
        std::fs::write(&frame, &picture).unwrap();
        assert!(!l.look(&frame), "left by an earlier run");
        stage.staged();
        std::fs::write(&frame, vec![9u8; 400 * 4]).unwrap();
        assert!(!l.look(&frame), "one plain colour");
        std::fs::remove_file(&frame).unwrap();
        std::fs::write(dir.join("new"), &picture).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::rename(dir.join("new"), &frame).unwrap();
        assert!(l.look(&frame));
        l.note((1600, 720));
        let app = App { dir: dir.clone(), stamp: "1".into() };
        assert!(last(&dir).is_some_and(|l| l.1));
        assert_eq!(turned(Some(&app), (720, 1600)), (1600, 720));
        assert_eq!(turned(None, (720, 1600)), (720, 1600));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ink_rises_and_never_arrives() {
        let (l, _) = loader(None, vec![]);
        let at = |s: f32| l.level(l.start + Duration::from_secs_f32(s));
        assert_eq!(at(0.0), 0.0);
        let all: Vec<f32> = (0..60).map(|s| at(s as f32)).collect();
        assert!(all.windows(2).all(|p| p[0] <= p[1]) && at(6.0) > 0.89 && at(20.0) < 1.0, "{all:?}");
    }

    #[test]
    fn the_card_ends_as_the_window() {
        let (mut l, _) = loader(None, vec![]);
        l.name = "Dicer".into();
        for (w, h) in [(405, 900), (1600, 900), (160, 120), (3000, 130)] {
            let mut to = vec![1u8; (w * h * 4) as usize];
            l.draw(&mut to, (w, h), None);
            assert!(to.chunks(4).all(|p| p[3] == 255), "solid while loading");
            l.app = Face::new(w as usize, h as usize, (0..w * h).map(|i| [(i % w % 251) as u8, (i / w % 241) as u8, 7, 255]).collect());
            l.draw(&mut to, (w, h), Some(1.0));
            let want = &l.app.as_ref().unwrap().0[0].2;
            let off = to.chunks(4).zip(want).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 2)).count();
            assert_eq!(off, 0, "the app as it will be, at {w}x{h}");
        }
    }

    /// ALR_LOADER_SHEET=out.png ALR_LOADER_APK=a.apk: moments of a start side by side, to look at, and what one costs.
    #[test]
    #[ignore]
    fn sheet() {
        let (mut l, _) = loader(None, vec![std::env::var("ALR_LOADER_APK").unwrap().into()]);
        let (card, label) = l.art.recv().unwrap();
        (l.card, l.name) = (card, label.unwrap_or_default());
        if let Ok(name) = std::env::var("ALR_LOADER_NAME") { l.name = name; }
        let moments = [(0.1, None), (0.78, None), (0.85, None), (1.3, None), (4.5, None), (4.5, Some(0.35)), (4.5, Some(0.5)), (4.5, Some(0.62))];
        for (n, (w, h)) in [(405usize, 900usize), (1600, 900)].into_iter().enumerate() {
            l.app = Face::new(w, h, (0..w * h).map(|i| if (i % w / 50 + i / w / 50) % 2 == 0 { [180, 110, 0, 255] } else { [240, 230, 220, 255] }).collect());
            let mut out = vec![0u8; w * moments.len() * h * 4];
            for (i, (t, opening)) in moments.into_iter().enumerate() {
                l.done = Some(l.start + Duration::from_secs_f32(t));
                let mut to = vec![0u8; w * h * 4];
                l.draw(&mut to, (w as i32, h as i32), opening);
                let clock = Instant::now();
                l.draw(&mut to, (w as i32, h as i32), opening);
                println!("{w}x{h} {t} {opening:?}: {:.2} ms", clock.elapsed().as_secs_f32() * 1000.0);
                for (k, p) in to.chunks(4).enumerate() {
                    let at = ((k / w) * w * moments.len() + i * w + k % w) * 4;
                    out[at..at + 4].copy_from_slice(&[p[2], p[1], p[0], p[3]]);
                }
            }
            let file = std::fs::File::create(format!("{}-{n}.png", std::env::var("ALR_LOADER_SHEET").unwrap())).unwrap();
            let mut e = png::Encoder::new(file, (w * moments.len()) as u32, h as u32);
            e.set_color(png::ColorType::Rgba);
            e.write_header().unwrap().write_image_data(&out).unwrap();
        }
    }
}
