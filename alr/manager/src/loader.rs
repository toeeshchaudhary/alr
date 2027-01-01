//! What a window shows until its app does. A phone, the card of ALR's logo, is thrown about and lands on its other side
//! each time; the app's icon or the A bursts out of its screen. Behind it runs a wall of the app's name, and ink rises
//! as far as the last start of this app says it should be. Every landing shakes the ink and the letters of the name.
//! Once there is something to see, the phone is thrown a last time: the app is on it, and it lands as the window.

use crate::icon;
use crate::scene::{self, Card, HOT, INK};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use tiny_skia::*;

/// How long the card takes to become the window.
pub const OPENING: Duration = Duration::from_millis(760);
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
    /// Since when this app is the one that starts; the time another one took does not count.
    begun: Instant,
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
    /// When the name was there, seconds after the start.
    named: f32,
}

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
            stage: l.stage, dir, start: Instant::now(), begun: Instant::now(), queued: None, blocked: false, art, card: None, name: String::new(),
            first: None, seen: None, done: None, still: None, picture: vec![], app: None, named: 0.0,
        }
    }

    pub fn staged(&self) -> bool { self.stage.at.load(SeqCst) >= 3 }

    /// Look at how the launch goes. True once the app has something to show in `frame`.
    pub fn look(&mut self, frame: &Path) -> bool {
        if let Ok((card, label)) = self.art.try_recv() {
            self.card = card;
            self.name = label.unwrap_or_default();
            self.named = self.start.elapsed().as_secs_f32();
            self.still = None;
        }
        let waits = self.stage.at.load(SeqCst) == 1;
        if waits && self.queued.is_none() { self.queued = Some(Instant::now()); }
        let blocked = waits && self.queued.is_some_and(|t| t.elapsed() > Duration::from_millis(1100));
        if blocked != self.blocked {
            self.blocked = blocked;
            self.still = None;
        }
        if blocked { self.begun = Instant::now(); }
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
        let text = format!("{} {}\n", self.begun.elapsed().as_millis(), if w > h { "wide" } else { "tall" });
        if let Err(e) = std::fs::write(dir.join("launch.txt"), text) { eprintln!("alr: remember the launch: {e}"); }
    }

    /// How high the ink stands, of 1. It keeps rising when a start takes longer than the last one, but never arrives.
    fn level(&self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.begun).as_secs_f32() / self.usual.as_secs_f32();
        if t < 1.0 { t * 0.9 } else { 1.0 - 0.1 * (1.0 - t).exp() }
    }

    /// `opening` goes from 0 to 1 while the phone becomes the window.
    pub fn draw(&mut self, to: &mut [u8], (w, h): (i32, i32), opening: Option<f32>) {
        let (w, h) = (w.max(1) as usize, h.max(1) as usize);
        if self.still.as_ref().is_none_or(|s| (s.w, s.h) != (w, h)) { self.still = Still::new(w, h, &self.name, self.blocked, self.card.as_ref()); }
        let Some(s) = &self.still else { return };
        let now = self.done.unwrap_or_else(Instant::now);
        let held = now.saturating_duration_since(self.start).as_secs_f32();
        let p = opening.unwrap_or(0.0).clamp(0.0, 1.0);
        // The phone goes on from where it was; the rest does not stop for it.
        let t = held + p * OPENING.as_secs_f32();
        let ink = s.ink(self.level(now), t);
        s.ground(to, &ink, t);
        s.letters(to, &ink, t, t - self.named, p);
        let (pose, n) = s.pose(held);
        let usual = |n: usize| if n % 2 == 0 { &s.icon } else { &s.letter };
        if opening.is_none() {
            let (front, pop) = if pose.turned() { (n + 1, 0.0) } else { (n, pose.pop) };
            return pose.draw(to, w, &s.blank, Some((usual(front), pop)));
        }
        // The side that cannot be seen yet gets the app, and the throw ends with that side up.
        let (seen, until) = if pose.turned() { (n + 1, 360.0) } else { (n, 180.0) };
        let (round, grow) = (ease(p), ease(p).powf(1.4));
        let mix = |a: f32, b: f32, by: f32| a + (b - a) * by;
        let crouch = 1.0 - 0.12 * ((p / 0.34).min(1.0) * std::f32::consts::PI).sin();
        let end = Pose {
            at: (mix(pose.at.0, w as f32 / 2.0, grow), mix(pose.at.1, h as f32 / 2.0, grow)),
            w: mix(pose.w, w as f32, grow) * crouch, h: mix(pose.h, h as f32, grow) * crouch,
            round: mix(pose.round, 0.0, grow), thick: mix(pose.thick, 0.0, grow),
            tilt: mix(pose.tilt, (pose.tilt / 360.0).round() * 360.0, round), pitch: mix(pose.pitch, 0.0, round), yaw: mix(pose.yaw, 0.0, round),
            turn: mix(pose.turn, until, round), ..pose
        };
        if end.turned() == pose.turned() {
            end.draw(to, w, &s.blank, Some((usual(seen), pose.pop * (1.0 - p / 0.2).max(0.0))));
        } else {
            end.draw(to, w, self.app.as_ref().unwrap_or(&s.blank), None);
        }
    }
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (2.0 - 2.0 * t).powi(3) / 2.0 }
}

/// Takes its time to get going, and comes down with speed: it stops in the last moment only.
fn throw(t: f32) -> f32 {
    const UP: f32 = 0.45;
    const DOWN: f32 = 0.14;
    let (t, all) = (t.clamp(0.0, 1.0), 1.0 - (UP + DOWN) / 2.0);
    if t < UP { t * t / (2.0 * UP * all) } else if t < 1.0 - DOWN { (t - UP / 2.0) / all } else { 1.0 - (1.0 - t).powi(2) / (2.0 * DOWN * all) }
}

/// Arrives early, goes a little too far and comes back.
fn spring(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.9 * t * t * t + 1.9 * t * t
}

fn blend(a: u8, b: u8, by: f32) -> u8 { (a as f32 + (b as f32 - a as f32) * by).round() as u8 }

/// When the phone first lands, and from one landing to the next; the first part of that it rests.
const LANDS: f32 = 0.55;
const BEAT: f32 = 1.05;
const REST: f32 = 0.3;

/// A throw: half a turn around an axis of the phone. Only its own right or down will do: around any other it would land
/// on its side. What makes one throw unlike another is how far it also rolls and nods on the way.
struct Throw { axis: (f32, f32), lean: f32, spins: f32, nod: f32 }

const THROWS: [Throw; 4] = [
    Throw { axis: (0.0, 1.0), lean: -10.0, spins: 0.0, nod: 0.0 },
    Throw { axis: (0.0, 1.0), lean: 12.0, spins: 0.0, nod: 50.0 },
    Throw { axis: (1.0, 0.0), lean: -14.0, spins: 0.0, nod: 0.0 },
    Throw { axis: (0.0, 1.0), lean: 14.0, spins: 360.0, nod: -35.0 },
];

/// The sum of what the last landings still do: `what` gets the seconds since one, and which it was.
fn echoes(t: f32, what: impl Fn(f32, usize) -> f32) -> f32 {
    if t < LANDS { return 0.0; }
    let n = ((t - LANDS) / BEAT) as usize;
    (n.saturating_sub(3)..=n).map(|n| what(t - LANDS - n as f32 * BEAT, n)).sum()
}

/// Seconds since the phone last landed.
fn landed(t: f32) -> Option<f32> { (t >= LANDS).then(|| (t - LANDS) % BEAT) }

/// The wall, where there is no ink, where the first wave is, and under ink. As wl_shm has it: blue, green, red.
const GROUND: [[u8; 3]; 3] = [[HOT[2], HOT[1], HOT[0]], [0x10, 0x26, 0xa0], [INK[2], INK[1], INK[0]]];
const WALL: [[u8; 3]; 3] = [[0x0c, 0x34, 0xe0], [0x0e, 0x20, 0x8c], [0x18, 0x1e, 0x2e]];

/// What stays the same between two pictures of one size.
struct Still {
    w: usize,
    h: usize,
    letters: Vec<Letter>,
    /// The name once, and its size: width, height, cover.
    wall: (usize, usize, Vec<u8>),
    size: f32,
    blank: Face,
    letter: Face,
    icon: Face,
    rest: Pose,
}

struct Letter { x: f32, y: f32, w: usize, h: usize, cover: Vec<u8> }

/// A picture in halving sizes: width, height, and the pixels as wl_shm has them. Then the colour of its sides, when it
/// stands out as a block; without one they are darker than the picture.
struct Face(Vec<(usize, usize, Vec<[u8; 4]>)>, Option<[u8; 3]>);

/// Where the phone is and how it lies, angles in degrees.
#[derive(Clone, Copy)]
struct Pose {
    at: (f32, f32), w: f32, h: f32, round: f32, thick: f32, tilt: f32, pitch: f32, yaw: f32,
    /// How far into a throw around `axis`: at 180 the other side is up, the right way round.
    axis: (f32, f32), turn: f32,
    /// How far what is on the screen stands out of it.
    pop: f32,
}

/// `work` for every row of `rows`, shared between a few threads when there is much of it. Not all of them: Android is
/// starting at the same time.
fn share(to: &mut [u8], width: usize, rows: std::ops::Range<usize>, heavy: bool, work: impl Fn(usize, &mut [u8]) + Sync) {
    if rows.is_empty() { return; }
    let part = &mut to[rows.start * width * 4..rows.end * width * 4];
    let hands = if heavy { std::thread::available_parallelism().map_or(1, |n| n.get().div_ceil(2).min(4)) } else { 1 };
    let each = rows.len().div_ceil(hands * 4).max(1);
    let all = std::sync::Mutex::new(part.chunks_mut(each * width * 4).enumerate());
    let run = || loop {
        let Some((n, some)) = all.lock().unwrap().next() else { return };
        for (i, row) in some.chunks_exact_mut(width * 4).enumerate() { work(rows.start + n * each + i, row); }
    };
    std::thread::scope(|s| {
        for _ in 1..hands { s.spawn(run); }
        run();
    });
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
        Some(Face(all, None))
    }

    fn of(p: &Pixmap) -> Option<Face> {
        Face::new(p.width() as usize, p.height() as usize, p.pixels().iter().map(|p| [p.blue(), p.green(), p.red(), p.alpha()]).collect())
    }

    /// The size that suits one shown this wide.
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

type V = [f32; 3];
fn dot(a: V, b: V) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn plus(a: V, b: V, by: f32) -> V { [a[0] + b[0] * by, a[1] + b[1] * by, a[2] + b[2] * by] }

/// The edge of the phone.
const EDGE: [f32; 3] = [0xb4 as f32, 0xbc as f32, 0xc8 as f32];

/// The phone in space, seen from `eye` in front of its middle: where its right, its down and its front point.
struct Space { right: V, down: V, front: V, eye: f32 }

impl Space {
    /// Where the ray through a point of the window meets the plane `d` in front of the phone's middle, in the phone's own right and down.
    fn hit(&self, a: f32, b: f32, d: f32) -> Option<(f32, f32)> {
        let under = self.front[0] * a + self.front[1] * b - self.front[2] * self.eye;
        if under.abs() < self.eye * 1e-3 { return None; }
        let by = (d - self.front[2] * self.eye) / under;
        if by <= 0.0 { return None; }
        let p = [a * by, b * by, self.eye * (1.0 - by)];
        Some((dot(p, self.right), dot(p, self.down)))
    }

    fn seen(&self, u: f32, v: f32, d: f32) -> (f32, f32) {
        let p = plus(plus(self.right.map(|c| c * u), self.down, v), self.front, d);
        let by = self.eye / (self.eye - p[2]).max(self.eye * 0.05);
        (p[0] * by, p[1] * by)
    }
}

impl Pose {
    /// Is the far side the one to be seen? That depends on how the phone lies, not only on the throw.
    fn turned(&self) -> bool { self.space().front[2] < 0.0 }

    fn space(&self) -> Space {
        let ((sz, cz), (sx, cx), (sy, cy)) = (self.tilt.to_radians().sin_cos(), self.pitch.to_radians().sin_cos(), self.yaw.to_radians().sin_cos());
        let (s, c) = self.turn.to_radians().sin_cos();
        let (kx, ky) = self.axis;
        let place = |v: V| {
            // Around the axis of the throw, which lies in the phone.
            let (along, cross) = (kx * v[0] + ky * v[1], [ky * v[2], -kx * v[2], kx * v[1] - ky * v[0]]);
            let v = plus(plus(v.map(|x| x * c), cross, s), [kx, ky, 0.0], along * (1.0 - c));
            let v = [v[0] * cy + v[2] * sy, v[1], v[2] * cy - v[0] * sy];
            let v = [v[0], v[1] * cx - v[2] * sx, v[1] * sx + v[2] * cx];
            [v[0] * cz - v[1] * sz, v[0] * sz + v[1] * cz, v[2]]
        };
        Space { right: place([1.0, 0.0, 0.0]), down: place([0.0, 1.0, 0.0]), front: place([0.0, 0.0, 1.0]), eye: 2.1 * self.w.max(self.h) }
    }

    /// `screen` covers the side that is up; `thing` stands on it, as far out as the number says.
    fn draw(&self, to: &mut [u8], width: usize, screen: &Face, thing: Option<(&Face, f32)>) {
        let height = to.len() / 4 / width;
        let space = self.space();
        let (hw, hh, half) = (self.w / 2.0, self.h / 2.0, self.thick / 2.0);
        // On the far side right and left, or up and down, are swapped: so that it is right after the throw.
        let (kx, ky) = self.axis;
        let back = self.turned();
        let way = if back { -1.0 } else { 1.0 };
        let side = move |u: f32, v: f32| if back { let l = 2.0 * (kx * u + ky * v); (l * kx - u, l * ky - v) } else { (u, v) };

        // The whole phone, edge included, as one shape: what its two sides span together.
        let mut dots = vec![];
        for (d, x, y) in [half, -half].into_iter().flat_map(|d| [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)].map(|(x, y)| (d, x, y))) {
            for i in 0..=8 {
                let (rs, rc) = (i as f32 / 8.0 * std::f32::consts::FRAC_PI_2).sin_cos();
                let (a, b) = space.seen(x * (hw - self.round * (1.0 - rc)), y * (hh - self.round * (1.0 - rs)), d);
                dots.push((self.at.0 + a, self.at.1 + b));
            }
        }
        let span = |from: f32, till: f32, most: usize| from.floor().clamp(0.0, most as f32) as usize..till.ceil().clamp(0.0, most as f32) as usize;
        let small = self.w.min(self.h);
        let (wide, deep) = (small * 0.66, small * 0.17);
        if let Some(shape) = around(dots) {
            let b = shape.bounds();
            let (columns, rows) = (span(b.left(), b.right(), width), span(b.top(), b.bottom(), height));
            let Some(mut mask) = Mask::new(columns.len() as u32, rows.len() as u32) else { return };
            mask.fill_path(&shape, FillRule::Winding, true, Transform::from_translate(-(columns.start as f32), -(rows.start as f32)));
            let facing = space.front[2] * way * space.eye > half;
            let picture = screen.size(self.w * 0.9);
            let shade = thing.filter(|t| t.1 > 0.02).map(|(f, pop)| (f.size(wide * 0.5), pop * small * 0.16));
            share(to, width, rows.clone(), rows.len() * columns.len() > 150_000, |y, row| {
                let covers = &mask.data()[(y - rows.start) * columns.len()..][..columns.len()];
                for (x, all) in columns.clone().zip(covers).filter(|c| *c.1 > 0) {
                    let (a, b) = (x as f32 + 0.5 - self.at.0, y as f32 + 0.5 - self.at.1);
                    let (mut sum, mut cover) = ([0.0; 4], 0.0);
                    if let Some((u, v)) = facing.then(|| space.hit(a, b, half * way)).flatten() {
                        let off = |u: f32, v: f32| {
                            let (x, y) = (u.abs() - hw + self.round, v.abs() - hh + self.round);
                            (if x > 0.0 && y > 0.0 { x.hypot(y) } else { x.max(y) }) - self.round
                        };
                        let out = off(u, v);
                        cover = if out < -4.0 - small * 0.02 { 1.0 } else {
                            // How much of the phone a step to the next pixel is.
                            let step = |h: Option<(f32, f32)>| h.map_or(1e3, |(u, v)| off(u, v) - out);
                            let pixel = step(space.hit(a + 1.0, b, half * way)).abs().max(step(space.hit(a, b + 1.0, half * way)).abs()).max(1e-4);
                            (0.5 - out / pixel).clamp(0.0, 1.0)
                        };
                        if cover > 0.0 {
                            let (u, v) = side(u, v);
                            sum = if let [only] = picture.2[..] { only.map(f32::from) } else { sample(picture, 0.5 + u / self.w, 0.5 + v / self.h) };
                            if let Some((f, far)) = shade {
                                let (u, v) = ((u - far) / wide, (v - far) / wide);
                                if u.abs() < 0.5 && v.abs() < 0.5 {
                                    let dark = 1.0 - 0.2 * sample(f, 0.5 + u, 0.5 + v)[3] / 255.0;
                                    for c in &mut sum[..3] { *c *= dark; }
                                }
                            }
                        }
                    }
                    let all = (*all as f32 / 255.0).max(cover);
                    for ((p, s), e) in row[x * 4..x * 4 + 3].iter_mut().zip(sum).zip(EDGE) {
                        *p = (*p as f32 * (1.0 - all) + s * cover + e * (all - cover) + 0.5) as u8;
                    }
                }
            });
        }

        // What stands on the screen: its picture many times over, darker ones behind, is a block of its shape.
        let Some((face, pop)) = thing else { return };
        if space.front[2] * way <= 0.0 { return; }
        let (near, far) = (way * (half + (small * 0.05 + deep) * pop.max(0.0)), way * (half + small * 0.05 * pop.max(0.0)));
        let size = wide / 2.0;
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (u, v, d) in [near, far].into_iter().flat_map(|d| [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)].map(|(x, y)| (x * size, y * size, d))) {
            let (u, v) = side(u, v);
            let (a, b) = space.seen(u, v, d);
            (x0, y0, x1, y1) = (x0.min(a), y0.min(b), x1.max(a), y1.max(b));
        }
        let (columns, rows) = (span(self.at.0 + x0, self.at.0 + x1, width), span(self.at.1 + y0, self.at.1 + y1, height));
        let picture = face.size(wide * 0.9);
        let layers = ((deep * pop.max(0.0)).ceil() as usize).clamp(1, 20);
        share(to, width, rows.clone(), rows.len() * columns.len() > 60_000, |y, row| for x in columns.clone() {
            let (a, b) = (x as f32 + 0.5 - self.at.0, y as f32 + 0.5 - self.at.1);
            let (Some(n), Some(f)) = (space.hit(a, b, near), space.hit(a, b, far)) else { continue };
            let (n, f) = (side(n.0, n.1), side(f.0, f.1));
            let (mut sum, mut left) = ([0.0f32; 3], 1.0f32);
            for l in 0..layers {
                let by = if layers > 1 { l as f32 / (layers - 1) as f32 } else { 0.0 };
                let (u, v) = ((n.0 + (f.0 - n.0) * by) / wide, (n.1 + (f.1 - n.1) * by) / wide);
                if u.abs() >= 0.5 || v.abs() >= 0.5 { continue; }
                let c = sample(picture, 0.5 + u, 0.5 + v);
                match face.1 {
                    _ if l == 0 => for (s, c) in sum.iter_mut().zip(c) { *s += c * left; },
                    Some(own) => for (s, o) in sum.iter_mut().zip(own) { *s += o as f32 * c[3] / 255.0 * left; },
                    None => for (s, c) in sum.iter_mut().zip(c) { *s += c * 0.5 * left; },
                }
                left *= 1.0 - c[3] / 255.0;
                if left < 0.01 { break; }
            }
            if left < 1.0 { for (p, s) in row[x * 4..x * 4 + 3].iter_mut().zip(sum) { *p = (*p as f32 * left + s + 0.5).min(255.0) as u8; } }
        });
    }
}

impl Still {
    fn new(w: usize, h: usize, name: &str, blocked: bool, icon: Option<&Card>) -> Option<Still> {
        let (fw, fh) = (w as f32, h as f32);
        let edge = (fw.min(fh) * 0.07).round();
        let text = if blocked { "Close the other app first" } else { name };
        let (lines, size) = scene::lines(text, fw - 2.0 * edge, fh * 0.24, fh * if h > w { 0.17 } else { 0.21 });
        let mut letters = vec![];
        for (i, line) in lines.iter().rev().enumerate() {
            let foot = fh - edge - i as f32 * size * scene::PITCH;
            letters.extend(scene::letters(line, size).into_iter().map(|(x, y, w, h, cover)| Letter { x: edge + x, y: foot + y, w, h, cover }));
        }
        let loud = name.to_uppercase();
        let loud = if scene::lines(&loud, 1e4, 100.0, 50.0).0.is_empty() { "ALR" } else { &loud };
        let wall_size = (fw.min(fh) * 0.2).max(8.0);
        let long = scene::width(loud, wall_size) + wall_size * 0.3;
        let all = scene::words(loud, long, wall_size)?;
        // Capitals only need the part above the line.
        let (top, tall) = ((all.h as f32 * 0.75 - wall_size * 0.7) as usize, (wall_size * 0.71) as usize);
        let wall = (all.w, tall, all.dots[top * all.w..(top + tall) * all.w].iter().map(|d| d[0]).collect());

        // The phone has the shape of the window it will be.
        let upright = h > w;
        let ch = fh * if upright { 0.5 } else { 0.46 };
        let cw = fw * ch / fh;
        let small = cw.min(ch);
        let blank = Face::new(1, 1, vec![[255; 4]])?;
        let side = ((small * 0.66 * 1.3).ceil() as u32).max(2);
        let middle = side as f32 / 2.0;
        let mut letter = Pixmap::new(side, side)?;
        scene::logo(&mut letter, middle, middle, side as f32 * 0.98, Color::from_rgba8(HOT[0], HOT[1], HOT[2], 255), None);
        let mut front = Pixmap::new(side, side)?;
        match icon {
            Some(c) => c.draw(&mut front, middle, middle, side as f32 - 2.0, None),
            None => front = letter.clone(),
        }
        let rest = Pose { at: (fw / 2.0, fh * if upright { 0.38 } else { 0.4 }), w: cw, h: ch, round: small * 0.12, thick: small * 0.07,
            tilt: 14.0, pitch: 0.0, yaw: 0.0, axis: (0.0, 1.0), turn: 0.0, pop: 0.0 };
        let block = |p: &Pixmap, side| Some(Face(Face::of(p)?.0, side));
        let hot = Some(GROUND[0]);
        Some(Still { w, h, letters, wall, size, blank, letter: block(&letter, hot)?, icon: block(&front, hot.filter(|_| icon.is_none()))?, rest })
    }

    /// The phone `t` seconds after the start, and how often it has been thrown.
    fn pose(&self, t: f32) -> (Pose, usize) {
        let h = self.h as f32;
        // It never lies quite still, so that it can be seen to be solid.
        let mut pose = Pose { yaw: -20.0 + 9.0 * (t * 1.9).sin(), pitch: 13.0 + 6.0 * (t * 1.4).cos(), ..self.rest };
        if t < LANDS {
            let p = spring(t / LANDS);
            pose.at.1 += (1.0 - p) * h * 0.95;
            pose.tilt = 14.0 + (1.0 - p) * 150.0;
            return (pose, 0);
        }
        let n = ((t - LANDS) / BEAT) as usize;
        let since = (t - LANDS) % BEAT;
        let before = if n == 0 { 14.0 } else { THROWS[(n - 1) % THROWS.len()].lean };
        let Throw { axis, lean, spins, nod } = THROWS[n % THROWS.len()];
        let p = throw((since - REST) / (BEAT - REST));
        let high = (p * std::f32::consts::PI).sin();
        // It gives way a little under its own weight, before a throw as after one.
        let give = (-7.0 * since).exp() * (24.0 * since).sin() * 0.07 + 0.05 * (1.0 - ((since - REST) / 0.14).abs()).max(0.0);
        let scale = 1.0 - give + 0.1 * high;
        (pose.w, pose.h) = (pose.w * scale, pose.h * scale);
        pose.at.1 -= high * h * 0.055;
        pose.axis = axis;
        pose.turn = 180.0 * p;
        pose.tilt = before + (lean + spins - before) * p;
        pose.pitch += nod * high;
        pose.pop = if since < REST + 0.16 { spring(since / 0.26) * (1.0 - ((since - REST) / 0.16).clamp(0.0, 1.0)) } else { 0.0 };
        (pose, n)
    }

    /// How high the ink stands in every column: the wave in front, and the one behind it. A landing sets it rocking.
    fn ink(&self, level: f32, t: f32) -> Vec<(f32, f32)> {
        let (w, h) = (self.w as f32, self.h as f32);
        // Both begin at nothing, or the ink would jump.
        let shake = echoes(t, |s, _| { let x = s / 0.16; x * (1.0 - x).exp() }).min(1.3);
        let sway = echoes(t, |s, n| (-2.0 * s).exp() * (6.5 * s).sin() * if n % 2 == 0 { 1.0 } else { -1.0 });
        let lean = (4.0 * (t * 1.1).sin() + 9.0 * sway).to_radians().tan() * (h / w).min(1.0);
        let high = h * (0.010 + 0.016 * shake);
        let room = h * 0.08 + lean.abs() * w / 2.0;
        let middle = h + room - level * (h + 2.0 * room);
        (0..self.w).map(|x| {
            let (x, k) = (x as f32, x as f32 / h * std::f32::consts::TAU);
            let wave = |k1: f32, k2: f32, v: f32| high * ((k * k1 + t * v).sin() + 0.5 * (k * k2 - t * v * 1.7).sin());
            let base = middle + (x - w / 2.0) * lean;
            (base + wave(1.3, 2.9, 3.1), base - h * 0.035 - (x - w / 2.0) * lean * 0.5 + wave(1.0, 2.3, -2.3))
        }).collect()
    }

    /// The wall, rows of the name that run against each other, and the ink in front of it.
    fn ground(&self, to: &mut [u8], ink: &[(f32, f32)], t: f32) {
        let (sin, cos) = (-14f32).to_radians().sin_cos();
        let (wide, tall, cover) = (self.wall.0, self.wall.1, &self.wall.2);
        let pitch = tall as f32 * 1.16;
        let run = self.w.min(self.h) as f32 * 0.16 * t;
        // All there is from the plain ground to the letters, for the three grounds.
        let shades: [Vec<[u8; 3]>; 3] = std::array::from_fn(|i| (0..256).map(|c| std::array::from_fn(|k| blend(GROUND[i][k], WALL[i][k], c as f32 / 255.0))).collect());
        share(to, self.w, 0..self.h, self.w * self.h > 200_000, |y, row| {
            let y = y as f32 + 0.5;
            // Along a row of the window only these two change, by the same amount each time.
            let (mut line, mut at, mut within) = (i32::MIN, 0.0f32, -1.0f32);
            for (x, (p, (front, behind))) in row.chunks_exact_mut(4).zip(ink).enumerate() {
                within -= sin;
                at += cos;
                if at >= wide as f32 { at -= wide as f32; }
                if !(0.0..pitch).contains(&within) || line == i32::MIN {
                    let x = x as f32;
                    let down = y * cos - x * sin;
                    line = (down / pitch).floor() as i32;
                    within = (down - line as f32 * pitch).max(0.0);
                    at = (x * cos + y * sin + if line & 1 == 0 { run } else { -run } + line as f32 * wide as f32 * 0.37).rem_euclid(wide as f32);
                }
                let c = if within >= tall as f32 - 1.0 { 0 } else {
                    let (x0, y0) = ((at as usize).min(wide - 1), within as usize);
                    let (fx, fy) = (((at - x0 as f32) * 64.0) as u32, ((within - y0 as f32) * 64.0) as u32);
                    let x1 = if x0 + 1 == wide { 0 } else { x0 + 1 };
                    let (up, low) = (&cover[y0 * wide..][..wide], &cover[(y0 + 1) * wide..][..wide]);
                    ((up[x0] as u32 * (64 - fx) + up[x1] as u32 * fx) * (64 - fy) + (low[x0] as u32 * (64 - fx) + low[x1] as u32 * fx) * fy) as usize >> 12
                };
                let (a, b) = ((y - behind + 0.5).clamp(0.0, 1.0), (y - front + 0.5).clamp(0.0, 1.0));
                let colour = if b >= 1.0 { shades[2][c] } else if a <= 0.0 && b <= 0.0 { shades[0][c] } else {
                    std::array::from_fn(|i| blend(blend(shades[0][c][i], shades[1][c][i], a), shades[2][c][i], b))
                };
                p.copy_from_slice(&[colour[0], colour[1], colour[2], 255]);
            }
        });
    }

    /// The name: it comes up letter by letter, jumps where the phone lands, and falls when the app is there (`p`).
    fn letters(&self, to: &mut [u8], ink: &[(f32, f32)], t: f32, since: f32, p: f32) {
        let (w, h) = (self.w as f32, self.h as f32);
        for (i, l) in self.letters.iter().enumerate() {
            let coming = 1.0 - spring((since - 0.12 - i as f32 * 0.028) / 0.42);
            let far = (l.x + l.w as f32 / 2.0 - w / 2.0).abs() / w;
            let jump = landed(t).map_or(0.0, |s| ((s - far * 0.3) / 0.3).clamp(0.0, 1.0) * std::f32::consts::PI).sin() * (1.0 - far);
            let fall = (p * 2.2 - far * 0.8).max(0.0).powi(2);
            let y = l.y + coming * (h - l.y + self.size * 0.2) - jump * self.size * 0.3 + fall * h * 0.3;
            let (top, part) = (y.floor() as i32, y - y.floor());
            let left = l.x.round() as i32;
            for row in 0..=l.h as i32 {
                let to_y = top + row;
                if to_y < 0 || to_y >= self.h as i32 { continue; }
                let get = |r: i32, x: usize| if r < 0 || r >= l.h as i32 { 0.0 } else { l.cover[r as usize * l.w + x] as f32 };
                for x in (0..l.w).filter(|x| (0..self.w as i32).contains(&(left + *x as i32))) {
                    let c = (get(row, x) * (1.0 - part) + get(row - 1, x) * part) / 255.0;
                    if c <= 0.0 { continue; }
                    let to_x = (left + x as i32) as usize;
                    let wet = (to_y as f32 + 1.0 - ink[to_x].0).clamp(0.0, 1.0);
                    let at = (to_y as usize * self.w + to_x) * 4;
                    for (k, p) in to[at..at + 3].iter_mut().enumerate() { *p = blend(*p, blend(GROUND[2][k], GROUND[0][k], wet), c); }
                }
            }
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
        let at = |s: f32| l.level(l.begun + Duration::from_secs_f32(s));
        assert_eq!(at(0.0), 0.0);
        let all: Vec<f32> = (0..60).map(|s| at(s as f32)).collect();
        assert!(all.windows(2).all(|p| p[0] <= p[1]) && at(6.0) > 0.89 && at(20.0) < 1.0, "{all:?}");
    }

    /// Everything moves from one picture to the next, over two rounds of throws; nothing jumps.
    #[test]
    fn nothing_jumps() {
        for (w, h) in [(405usize, 900usize), (1600, 900)] {
            let s = Still::new(w, h, "Dicer", false, None).unwrap();
            // Where the corners of the picture that is up are seen, which picture it is, and how far it stands out.
            let at = |t: f32| {
                let (pose, n) = s.pose(t);
                let (space, back) = (pose.space(), pose.turned());
                let (kx, ky) = pose.axis;
                let corners = [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)].map(|(x, y)| {
                    let (u, v) = (x * pose.w / 2.0, y * pose.h / 2.0);
                    let l = 2.0 * (kx * u + ky * v);
                    let (u, v) = if back { (l * kx - u, l * ky - v) } else { (u, v) };
                    let (a, b) = space.seen(u, v, 0.0);
                    (pose.at.0 + a, pose.at.1 + b)
                });
                let outline = [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)].map(|(x, y)| {
                    let (a, b) = space.seen(x * pose.w / 2.0, y * pose.h / 2.0, 0.0);
                    (pose.at.0 + a, pose.at.1 + b)
                });
                (corners, n + back as usize, if back { 0.0 } else { pose.pop }, outline)
            };
            // Steps so small that even the fastest throw hardly moves in one.
            let step = 1.0 / 4800.0;
            for i in 0..(2.0 * 4.0 * BEAT / step) as usize {
                let (a, b) = (i as f32 * step, (i + 1) as f32 * step);
                let ((was, side, out, old), (is, now, far, new)) = (at(a), at(b));
                assert!(now == side || now == side + 1, "a side was left out at {b}");
                let most = was.iter().zip(is).map(|(a, b)| (a.0 - b.0).hypot(a.1 - b.1)).fold(0.0, f32::max);
                // The phone itself, whichever of its corners is which.
                let apart = old.iter().map(|a| new.iter().map(|b| (a.0 - b.0).hypot(a.1 - b.1)).fold(f32::MAX, f32::min)).fold(0.0, f32::max);
                assert!(apart < h as f32 * 0.006, "the phone lies differently by {apart} at {b}");
                // Between two sides the corners change places.
                assert!(now != side || most < h as f32 * 0.006, "the phone jumps by {most} at {b}");
                assert!(now != side || (out - far).abs() < 0.01, "the icon jumps from {out} to {far} at {b}");
                if i % 4 != 0 && (a - LANDS).rem_euclid(BEAT) < BEAT - step { continue; }
                let ink = s.ink(0.5, a).iter().zip(s.ink(0.5, b)).map(|(a, b)| (a.0 - b.0).abs().max((a.1 - b.1).abs())).fold(0.0, f32::max);
                assert!(ink < h as f32 * 0.001, "the ink jumps by {ink} at {b}");
            }
        }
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
let moments = [(0.25, None), (0.95, None), (1.25, None), (1.8, None), (2.2, None), (2.35, None), (2.9, None), (4.35, None), (5.0, Some(0.2)), (5.0, Some(0.45)), (5.0, Some(0.6)), (5.0, Some(0.75))];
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

    /// ALR_LOADER_REEL=out.raw ALR_LOADER_APK=a.apk: every picture of the first 11 seconds at 60 a second, 405x900 BGRA.
    #[test]
    #[ignore]
    fn reel() {
        use std::io::Write;
        let (mut l, _) = loader(None, vec![std::env::var("ALR_LOADER_APK").unwrap().into()]);
        let (card, label) = l.art.recv().unwrap();
        (l.card, l.name) = (card, label.unwrap_or_default());
        let mut out = std::io::BufWriter::new(std::fs::File::create(std::env::var("ALR_LOADER_REEL").unwrap()).unwrap());
        let mut to = vec![0u8; 405 * 900 * 4];
        for i in 0..660 {
            l.done = Some(l.start + Duration::from_secs_f64(i as f64 / 60.0));
            l.draw(&mut to, (405, 900), None);
            out.write_all(&to).unwrap();
        }
        // Then the end, begun at twelve moments of two throws: 46 pictures each.
        l.app = Face::new(405, 900, (0..405 * 900).map(|i| if (i % 405 / 50 + i / 405 / 50) % 2 == 0 { [180, 110, 0, 255] } else { [240, 230, 220, 255] }).collect());
        for k in 0..12 {
            l.done = Some(l.start + Duration::from_secs_f32(0.3 + k as f32 * 0.37));
            for i in 0..46 {
                l.draw(&mut to, (405, 900), Some(i as f32 / 60.0 / OPENING.as_secs_f32()));
                out.write_all(&to).unwrap();
            }
        }
    }
}
