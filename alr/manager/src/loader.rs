//! What a window shows until its app does: the A of ALR, whose card turns, the app's icon and name, and ink that rises
//! as far as the last start of this app says it should be. Then the card becomes the window, and the app is in it.

use crate::icon;
use crate::picture::Picture;
use crate::scene::{self, Card, HOT, INK};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use tiny_skia::*;

/// How long the card takes to become the window.
pub const OPENING: Duration = Duration::from_millis(420);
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
}

/// What stays the same between two pictures of one size.
struct Still { w: usize, h: usize, cover: Vec<u8>, icon: Option<(usize, usize, Pixmap)>, logo: f32, at: (f32, f32) }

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
            first: None, seen: None, done: None, still: None,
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
            if std::fs::read(frame).map_or(true, |p| plain(&p)) { return false; }
        }
        self.done = Some(Instant::now());
        true
    }

    /// Remember this start for the next one.
    pub fn note(&self, (w, h): (i32, i32)) {
        let Some(dir) = &self.dir else { return };
        let text = format!("{} {}\n", self.start.elapsed().as_millis(), if w > h { "wide" } else { "tall" });
        if let Err(e) = std::fs::write(dir.join("launch.txt"), text) { eprintln!("alr: remember the launch: {e}"); }
    }

    /// How high the ink stands, of 1. It keeps rising when a start takes longer than the last one, but never arrives.
    fn level(&self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.start).as_secs_f32() / self.usual.as_secs_f32();
        if t < 1.0 { t * 0.9 } else { 1.0 - 0.1 * (1.0 - t).exp() }
    }

    /// `opening` goes from 0 to 1 while the card becomes the window; what is behind it is see-through.
    pub fn draw(&mut self, to: &mut [u8], (w, h): (i32, i32), opening: Option<f32>) {
        let (w, h) = (w.max(1) as usize, h.max(1) as usize);
        if self.still.as_ref().is_none_or(|s| (s.w, s.h) != (w, h)) { self.still = Still::new(w, h, &self.name, self.blocked, self.card.as_ref()); }
        let Some(s) = &self.still else { return };
        let now = self.done.unwrap_or_else(Instant::now);
        s.ground(to, self.level(now));
        let turn = angle(now.saturating_duration_since(self.start).as_secs_f32());
        let (cw, ch, r) = (206.0 * s.logo, 350.0 * s.logo, 34.0 * s.logo);
        match opening {
            None => s.card(to, (cw, ch, r), s.at, turn, false),
            Some(p) => {
                let p = ease(p);
                let mix = |a: f32, b: f32| a + (b - a) * p;
                // Half a turn looks like none, so the way to upright is short.
                let turn = (turn + 90.0).rem_euclid(180.0) - 90.0;
                s.card(to, (mix(cw, w as f32), mix(ch, h as f32), mix(r, 0.0)),
                    (mix(s.at.0, w as f32 / 2.0), mix(s.at.1, h as f32 / 2.0)), turn * (1.0 - p), true);
            }
        }
    }
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (2.0 - 2.0 * t).powi(3) / 2.0 }
}

/// The card rests as it does in the logo, then turns half around.
fn angle(t: f32) -> f32 { 14.0 + 180.0 * (t / 1.3).floor() % 360.0 + 180.0 * ease(((t / 1.3).fract() - 0.35) / 0.65) }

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
    fn new(w: usize, h: usize, name: &str, blocked: bool, card: Option<&Card>) -> Option<Still> {
        let (fw, fh) = (w as f32, h as f32);
        let size = (fw * 0.62).min(fh * 0.5);
        let (logo, x, y) = (size / 946.0, fw / 2.0, fh * 0.42);
        let mut mask = Mask::new(w as u32, h as u32)?;
        // The box of the letter is 8..946 by 0..688.
        let place = Transform::from_row(logo, 0.0, 0.0, logo, x - 477.0 * logo, y - 344.0 * logo);
        mask.fill_path(&icon::path(scene::LETTER)?, FillRule::Winding, true, place);
        let mut cover = mask.data().to_vec();
        let edge = (fw.min(fh) * 0.07).round();
        let line = fh - edge;
        let text = if blocked { "Close the other app first" } else { name };
        let mut top = line;
        if let Some((words, size)) = scene::words(text, fw - 2.0 * edge, fh * 0.1) {
            // Letters may hang below the line, and begin a little left of where they stand.
            let (left, up) = (edge as usize, (line - words.h as f32 * 0.75).max(0.0) as usize);
            lay(&mut cover, (w, h), &words, (left, up));
            top -= size * 0.69 + edge * 0.6;
        }
        let side = (fw.min(fh) * 0.16).round();
        let icon = card.filter(|_| top > side).and_then(|c| {
            let mut p = Pixmap::new(side as u32, side as u32)?;
            c.draw(&mut p, side / 2.0, side / 2.0, side, None);
            Some((edge as usize, (top - side) as usize, p))
        });
        Some(Still { w, h, cover, icon, logo, at: (x, y - 53.0 * logo) })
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
        let Some((x0, y0, icon)) = &self.icon else { return };
        for (y, line) in icon.pixels().chunks_exact(icon.width() as usize).enumerate() {
            for (x, p) in line.iter().enumerate().filter(|(x, _)| x0 + x < self.w && y0 + y < self.h) {
                let at = ((y0 + y) * self.w + x0 + x) * 4;
                let rest = 255 - p.alpha() as u32;
                for (o, c) in to[at..at + 3].iter_mut().zip([p.blue(), p.green(), p.red()]) { *o = (c as u32 + *o as u32 * rest / 255).min(255) as u8; }
            }
        }
    }

    /// The card, white or a hole.
    fn card(&self, to: &mut [u8], (w, h, r): (f32, f32, f32), (x, y): (f32, f32), turn: f32, hole: bool) {
        let place = Transform::from_translate(x, y).pre_rotate(turn);
        let (Some(path), Some(mut mask)) = (scene::rounded(w, h, r), Mask::new(self.w as u32, self.h as u32)) else { return };
        let Some(b) = path.clone().transform(place).map(|p| p.bounds()) else { return };
        mask.fill_path(&path, FillRule::Winding, true, place);
        let (x0, x1) = (b.left().max(0.0) as usize, (b.right().max(0.0).ceil() as usize + 1).min(self.w));
        let rows = b.top().max(0.0) as usize..(b.bottom().max(0.0).ceil() as usize + 1).min(self.h);
        if x0 >= x1 { return; }
        for y in rows {
            let line = y * self.w;
            for (p, m) in to[(line + x0) * 4..(line + x1) * 4].chunks_exact_mut(4).zip(&mask.data()[line + x0..line + x1]) {
                let m = *m as u32;
                for v in p { *v = (*v as u32 * (255 - m) / 255 + if hole { 0 } else { m }) as u8; }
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
            l.draw(&mut to, (w, h), Some(0.5));
            assert!(to.chunks(4).all(|p| p[..3].iter().all(|c| *c <= p[3])), "premultiplied");
            l.draw(&mut to, (w, h), Some(1.0));
            assert!(to.iter().all(|v| *v == 0), "nothing left over the app at {w}x{h}");
        }
    }

    /// ALR_LOADER_SHEET=out.png ALR_LOADER_APK=a.apk: moments of a start side by side, to look at, and what one costs.
    #[test]
    #[ignore]
    fn sheet() {
        let (mut l, _) = loader(None, vec![std::env::var("ALR_LOADER_APK").unwrap().into()]);
        let (card, label) = l.art.recv().unwrap();
        (l.card, l.name) = (card, label.unwrap_or_default());
        let moments = [(0.1, None), (2.5, None), (4.7, None), (4.7, Some(0.35)), (4.7, Some(0.5)), (4.7, Some(0.65))];
        for (n, (w, h)) in [(405usize, 900usize), (1600, 900)].into_iter().enumerate() {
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
