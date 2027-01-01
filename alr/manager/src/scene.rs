//! What `alr settings` draws in pixels: the name of an app in the type of ALR's site, the row of icons, and the phone,
//! which shows what the settings do to it. Flat, in the three colours of ALR.

use crate::icon::{self, Icon};
use crate::picture::Picture;
use fontdue::{Font, FontSettings};
use std::sync::OnceLock;
use tiny_skia::*;

/// #ff4b1f, but for a trifle: sixels count colours in hundredths, and the ground around a picture must be the same.
pub const HOT: [u8; 3] = [255, 73, 30];
pub const INK: [u8; 3] = [0x12, 0x0a, 0x08];

/// An icon with the corners of a phone's, in halving sizes.
pub struct Card(Vec<Pixmap>);

/// What the phone shows.
pub struct Phone<'a> {
    pub cards: &'a [Option<Card>],
    /// Which page is in sight: that of every app, then the apps one by one. Between two while they slide.
    pub place: f32,
    /// 0 upright, 1 on its side.
    pub turn: f32,
    /// The long side over the short one.
    pub shape: f32,
    /// How large things are on the screen, by its density.
    pub scale: f32,
    pub gestures: bool,
    pub fps: bool,
    pub log: bool,
}

fn rgb(c: [u8; 3]) -> Color { Color::from_rgba8(c[0], c[1], c[2], 255) }

fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint { anti_alias: true, ..Default::default() };
    p.set_color(c);
    p
}

/// A rounded rectangle around the origin.
pub fn rounded(w: f32, h: f32, r: f32) -> Option<Path> {
    let (x, y, r) = (w / 2.0, h / 2.0, r.min(w / 2.0).min(h / 2.0));
    let k = r * 0.4477;
    let mut p = PathBuilder::new();
    p.move_to(r - x, -y);
    p.line_to(x - r, -y);
    p.cubic_to(x - k, -y, x, k - y, x, r - y);
    p.line_to(x, y - r);
    p.cubic_to(x, y - k, x - k, y, x - r, y);
    p.line_to(r - x, y);
    p.cubic_to(k - x, y, -x, y - k, -x, y - r);
    p.line_to(-x, r - y);
    p.cubic_to(-x, k - y, k - x, -y, r - x, -y);
    p.close();
    p.finish()
}

fn fill(to: &mut Pixmap, p: Option<Path>, c: Color, place: Transform, within: Option<&Mask>) {
    if let Some(p) = p { to.fill_path(&p, &paint(c), FillRule::Winding, place, within); }
}

fn finished(p: Pixmap) -> Picture {
    Picture { w: p.width() as usize, h: p.height() as usize, dots: p.pixels().iter().map(|p| [p.red(), p.green(), p.blue()]).collect() }
}

/// With `w` more columns of plain ground at the right.
pub fn wider(left: Picture, w: usize) -> Picture {
    let dots = left.dots.chunks(left.w).flat_map(|r| r.iter().copied().chain(std::iter::repeat_n(HOT, w))).collect();
    Picture { w: left.w + w, h: left.h, dots }
}

fn ground(w: usize, h: usize) -> Option<Pixmap> {
    let mut p = Pixmap::new(w as u32, h as u32)?;
    p.fill(rgb(HOT));
    Some(p)
}

impl Card {
    pub fn new(icon: &Icon) -> Option<Card> {
        let size = icon.picture.width();
        let half = size as f32 / 2.0;
        let mut first = Pixmap::new(size, size)?;
        let mut mask = Mask::new(size, size)?;
        mask.fill_path(&rounded(half * 2.0, half * 2.0, half * 0.46)?, FillRule::Winding, true, Transform::from_translate(half, half));
        first.draw_pixmap(0, 0, icon.picture.as_ref(), &PixmapPaint::default(), Transform::identity(), icon.full.then_some(&mask));
        let mut sizes = vec![first];
        while let Some(next) = sizes.last().filter(|l| l.width() > 24).and_then(|l| icon::shrink(l, l.width() / 2)) { sizes.push(next); }
        Some(Card(sizes))
    }

    /// Around `x`, `y`, `size` wide.
    pub fn draw(&self, to: &mut Pixmap, x: f32, y: f32, size: f32, within: Option<&Mask>) {
        let from = self.0.iter().rev().find(|p| p.width() as f32 >= size).unwrap_or(&self.0[0]);
        let s = size / from.width() as f32;
        // Whole pixels where it matters.
        let place = Transform::from_translate((x - size / 2.0).round(), (y - size / 2.0).round()).pre_scale(s, s);
        to.draw_pixmap(0, 0, from.as_ref(), &PixmapPaint { quality: FilterQuality::Bicubic, ..Default::default() }, place, within);
    }
}

/// An app without an icon: the card of ALR's logo, on ink.
fn no_icon(to: &mut Pixmap, x: f32, y: f32, size: f32, within: Option<&Mask>) {
    let at = Transform::from_translate(x, y);
    fill(to, rounded(size, size, size * 0.23), rgb(INK), at, within);
    fill(to, rounded(size * 0.35, size * 0.6, size * 0.06), Color::WHITE, at.pre_rotate(14.0), within);
}

/// The A of ALR, for every app. Its card has the colour of what is behind the whole on a phone, white elsewhere.
pub fn logo(to: &mut Pixmap, x: f32, y: f32, size: f32, card: Color, within: Option<&Mask>) {
    let s = size / 946.0;
    let place = Transform::from_row(s, 0.0, 0.0, s, x - size / 2.0, y - 344.0 * s);
    fill(to, icon::path("M8 688 341 0H613L946 688H681L629 562H315L263 688Z"), rgb(INK), place, within);
    fill(to, rounded(206.0, 350.0, 34.0), card, place.pre_translate(477.0, 291.0).pre_rotate(14.0), within);
}

fn show(to: &mut Pixmap, card: Option<&Option<Card>>, x: f32, y: f32, size: f32, within: Option<&Mask>) {
    match card.and_then(Option::as_ref) { Some(c) => c.draw(to, x, y, size, within), None => no_icon(to, x, y, size, within) }
}

fn font() -> &'static Font {
    static FONT: OnceLock<Font> = OnceLock::new();
    FONT.get_or_init(|| Font::from_bytes(&include_bytes!("../assets/fonts/Archivo-ExpandedExtraBold.ttf")[..], FontSettings { scale: 120.0, ..Default::default() }).expect("embedded font"))
}

/// Set tight, as on the site.
const TIGHT: f32 = -0.045;

pub fn width(text: &str, size: f32) -> f32 { text.chars().map(|c| font().metrics(c, size).advance_width + TIGHT * size).sum() }

/// `text` standing on `line`.
fn write(to: &mut Picture, text: &str, mut x: f32, line: f32, size: f32, color: [u8; 3]) {
    for c in text.chars() {
        let (m, cover) = font().rasterize(c, size);
        let (left, top) = ((x + m.xmin as f32).round() as i32, (line - m.ymin as f32 - m.height as f32).round() as i32);
        for (i, a) in cover.iter().enumerate().filter(|a| *a.1 > 0) {
            let (px, py) = (left + (i % m.width) as i32, top + (i / m.width) as i32);
            if px < 0 || py < 0 || px >= to.w as i32 || py >= to.h as i32 { continue; }
            let p = &mut to.dots[py as usize * to.w + px as usize];
            for (now, new) in p.iter_mut().zip(color) { *now = (*now as i32 + (new as i32 - *now as i32) * *a as i32 / 255) as u8; }
        }
        x += m.advance_width + TIGHT * size;
    }
}

/// From one line to the next, of the size.
pub const PITCH: f32 = 0.9;

/// `text` on up to three lines, broken where it can be largest inside `w` and `h`, and that size. Empty when the font
/// lacks a character.
pub fn lines(text: &str, w: f32, h: f32, most: f32) -> (Vec<String>, f32) {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() || words.iter().flat_map(|w| w.chars()).any(|c| font().lookup_glyph_index(c) == 0) { return (vec![], 0.0); }
    let n = words.len();
    let mut best = (vec![], 0.0);
    for (a, b) in (1..=n).flat_map(|a| (a..=n).map(move |b| (a, b))) {
        let all: Vec<String> = [&words[..a], &words[a..b], &words[b..]].iter().filter(|l| !l.is_empty()).map(|l| l.join(" ")).collect();
        let widest = all.iter().map(|l| width(l, 100.0)).fold(1.0, f32::max);
        let size = most.min(100.0 * w / widest).min(h / (all.len() as f32 * PITCH));
        // Another line has to be worth it.
        if size > best.1 * 1.1 || size > best.1 && all.len() <= best.0.len() { best = (all, size); }
    }
    best
}

/// The letters of `text` one by one: where each is from the start of the line on it stands on, its size, and its cover.
pub fn letters(text: &str, size: f32) -> Vec<(f32, f32, usize, usize, Vec<u8>)> {
    let mut x = 0.0;
    text.chars().map(|c| {
        let (m, cover) = font().rasterize(c, size);
        let at = x + m.xmin as f32;
        x += m.advance_width + TIGHT * size;
        (at, -(m.ymin as f32) - m.height as f32, m.width, m.height, cover)
    }).filter(|l| l.2 > 0).collect()
}

/// `text` in white on black, `w` wide, standing at three quarters of the height.
pub fn words(text: &str, w: f32, size: f32) -> Option<Picture> {
    if size < 1.0 { return None; }
    let (w, h) = (w.max(1.0) as usize, (size / 0.75).ceil() as usize);
    let mut to = Picture { w, h, dots: vec![[0; 3]; w * h] };
    write(&mut to, text, 0.0, h as f32 * 0.75, size, [255; 3]);
    Some(to)
}

/// `text` as large as fits, standing on the same line whatever its size. None when the font lacks a character.
pub fn headline(text: &str, w: usize, h: usize) -> Option<Picture> {
    if text.trim().is_empty() || text.chars().any(|c| c != ' ' && font().lookup_glyph_index(c) == 0) { return None; }
    // Capitals are 0.69 high, some letters a little more; what hangs below the line needs 0.24.
    let size = h as f32 / 0.99;
    let size = size.min(size * w as f32 / (width(text, size) + size * 0.1));
    let mut to = finished(ground(w, h)?);
    write(&mut to, text, -size * 0.05, h as f32 * 0.75, size, INK);
    Some(to)
}

/// Everything there are settings for, in one row; a bar stands under the chosen one.
pub fn row(cards: &[Option<Card>], at: usize, w: usize, h: usize) -> Option<Picture> {
    let mut to = ground(w, h)?;
    let size = (h as f32 * 0.74).round();
    let step = (size * 1.28).round();
    // The chosen one stays in sight.
    let fits = ((w as f32 + step - size) / step).floor().max(1.0) as usize;
    let first = at.saturating_sub(fits / 2).min(cards.len().saturating_sub(fits));
    for i in first..cards.len().min(first + fits) {
        let x = (i - first) as f32 * step + size / 2.0;
        if i == 0 {
            logo(&mut to, x, size / 2.0, size, Color::WHITE, None);
        } else { show(&mut to, cards.get(i), x, size / 2.0, size, None); }
        if i == at {
            let bar = (h as f32 * 0.09).round().max(2.0);
            if let Some(r) = Rect::from_xywh(x - size / 2.0, h as f32 - bar, size, bar) { to.fill_rect(r, &paint(rgb(INK)), Transform::identity(), None); }
        }
    }
    Some(finished(to))
}

impl Phone<'_> {
    /// How wide it is when it stands `h` high.
    pub fn width(shape: f32, h: usize) -> usize { (h as f32 / shape).ceil() as usize }

    /// Onto `behind`, at the right and as high as that. Lying down it stays below the first `clear` rows.
    pub fn draw(&self, behind: &Picture, clear: usize) -> Option<Picture> {
        let (w, h) = (behind.w, behind.h);
        let mut to = Pixmap::new(w as u32, h as u32)?;
        for (p, d) in to.pixels_mut().iter_mut().zip(&behind.dots) { *p = PremultipliedColorU8::from_rgba(d[0], d[1], d[2], 255)?; }
        let (room_w, room_h) = (w as f32, h as f32);
        let up = room_h.min(room_w * self.shape);
        let side = room_w.min((room_h - clear as f32) * self.shape);
        let angle = -90.0 * self.turn;
        let (sin, cos) = (angle.to_radians().sin().abs(), angle.to_radians().cos().abs());
        // While it turns, its corners reach further than its sides.
        let long = (up + (side - up) * self.turn).min(room_h / (cos + sin / self.shape)).min(room_w / (sin + cos / self.shape));
        let short = long / self.shape;
        let (half_w, half_h) = ((short * cos + long * sin) / 2.0, (long * cos + short * sin) / 2.0);
        let (cx, cy) = (room_w - half_w, room_h - half_h);
        let body = Transform::from_translate(cx, cy).pre_rotate(angle);
        let edge = (short * 0.035).max(3.0);
        let r = short * 0.13;
        fill(&mut to, rounded(short, long, r), rgb(INK), body, None);
        let glass = rounded(short - 2.0 * edge, long - 2.0 * edge, r - edge);
        let mut screen = Mask::new(w as u32, h as u32)?;
        screen.fill_path(glass.as_ref()?, FillRule::Winding, true, body);
        fill(&mut to, glass, Color::WHITE, body, None);
        let within = Some(&screen);

        // The pages lie side by side. An app starts as Android starts it: its icon on a plain screen.
        let (sw, sh) = (half_w - edge, half_h - edge);
        let unit = sw.min(sh) * 2.0;
        for i in self.place.floor() as usize..=self.place.ceil() as usize {
            let x = cx + (i as f32 - self.place) * 2.0 * sw;
            if i > 0 { show(&mut to, self.cards.get(i), x, cy, unit * 0.4 * self.scale, within); }
            else { logo(&mut to, x, cy, unit * 0.5 * self.scale, rgb(HOT), within); }
        }
        fill(&mut to, rounded(short * 0.05, short * 0.05, short), rgb(INK), body.pre_translate(0.0, edge + short * 0.055 - long / 2.0), None);
        let still = self.turn == 0.0 || self.turn == 1.0;
        if self.gestures && still { fill(&mut to, rounded(unit * 0.34, unit * 0.014, unit), rgb(INK), Transform::from_translate(cx, cy + sh - unit * 0.035), None); }
        let mut picture = finished(to);
        // The overlays, where they are in a running app.
        let size = (unit * 0.05).max(11.0);
        let mut note = |text: &str, x: f32, y: f32| {
            let (wide, tall) = ((width(text, size) + size) as usize, (size * 1.5) as usize);
            for v in (y as usize..y as usize + tall).take_while(|v| *v < h) { for u in (x as usize..x as usize + wide).take_while(|u| *u < w) { picture.dots[v * w + u] = INK; } }
            write(&mut picture, text, x + size / 2.0, y + size * 1.1, size, [255; 3]);
        };
        if self.fps && still { note("FPS", cx - sw + unit * 0.05, cy - sh + unit * 0.05); }
        if self.log && still { note("Log", cx - sw + unit * 0.05, cy + sh - unit * 0.07 - size * 1.5); }
        Some(picture)
    }
}
