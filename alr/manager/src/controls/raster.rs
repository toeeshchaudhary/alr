//! A small anti-aliased painter for the overlay: premultiplied ARGB8888, shapes from distance fields.

use fontdue::{Font, FontSettings, Metrics};
use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::OnceLock};

/// Grey level and opacity: the overlay is monochrome.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink(pub f32, pub f32);

pub const WHITE: Ink = Ink(1.0, 1.0);
pub const BLACK: Ink = Ink(0.0, 1.0);

impl Ink {
    pub fn alpha(self, a: f32) -> Ink { Ink(self.0, self.1 * a) }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect { Rect { x, y, w, h } }
    pub fn has(&self, x: f32, y: f32) -> bool { x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h }
    pub fn grow(&self, d: f32) -> Rect { Rect::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d) }
    pub fn mid(&self) -> (f32, f32) { (self.x + self.w / 2.0, self.y + self.h / 2.0) }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Weight { Medium, Bold }

fn font(w: Weight) -> &'static Font {
    static FONTS: OnceLock<[Font; 2]> = OnceLock::new();
    &FONTS.get_or_init(|| [&include_bytes!("../../assets/fonts/Inter-Medium.ttf")[..],
        &include_bytes!("../../assets/fonts/Inter-Bold.ttf")[..]]
        .map(|b| Font::from_bytes(b, FontSettings::default()).expect("embedded font")))[(w == Weight::Bold) as usize]
}

pub fn text_width(s: &str, size: f32, w: Weight) -> f32 {
    s.chars().map(|c| font(w).metrics(c, size).advance_width).sum()
}

type Glyph = Rc<(Metrics, Vec<u8>)>;

/// Drawn letters are kept: a page of log is a thousand of them, and nearly all repeat.
fn glyph(ch: char, size: f32, w: Weight) -> Glyph {
    thread_local!(static DRAWN: RefCell<HashMap<(char, u32, bool), Glyph>> = RefCell::default());
    DRAWN.with_borrow_mut(|d| {
        if d.len() > 2000 { d.clear(); }
        d.entry((ch, size.to_bits(), w == Weight::Bold)).or_insert_with(|| Rc::new(font(w).rasterize(ch, size))).clone()
    })
}

pub struct Canvas<'a> { pub w: i32, pub h: i32, pub px: &'a mut [u8] }

impl Canvas<'_> {
    pub fn clear(&mut self, ink: Ink) {
        let v = (ink.0 * ink.1 * 255.0).round() as u8;
        let a = (ink.1 * 255.0).round() as u8;
        for p in self.px.chunks_exact_mut(4) { p.copy_from_slice(&[v, v, v, a]); }
    }

    /// A plain rectangle on an empty canvas; much cheaper than `fill` for a large one.
    pub fn block(&mut self, b: Rect, ink: Ink) {
        let (v, a) = ((ink.0 * ink.1 * 255.0).round() as u8, (ink.1 * 255.0).round() as u8);
        let (x0, x1) = (b.x.clamp(0.0, self.w as f32) as usize, (b.x + b.w).clamp(0.0, self.w as f32) as usize);
        for y in b.y.clamp(0.0, self.h as f32) as usize..(b.y + b.h).clamp(0.0, self.h as f32) as usize {
            for p in self.px[(y * self.w as usize + x0) * 4..(y * self.w as usize + x1) * 4].chunks_exact_mut(4) {
                p.copy_from_slice(&[v, v, v, a]);
            }
        }
    }

    #[inline]
    fn blend(&mut self, x: i32, y: i32, ink: Ink, cover: f32) {
        let a = ink.1 * cover;
        if a <= 0.002 || x < 0 || y < 0 || x >= self.w || y >= self.h { return; }
        let p = &mut self.px[(y as usize * self.w as usize + x as usize) * 4..][..4];
        let mix = |old: u8, new: f32| (old as f32 * (1.0 - a) + new * a * 255.0 + 0.5) as u8;
        for c in &mut p[..3] { *c = mix(*c, ink.0); }
        p[3] = mix(p[3], 1.0);
    }

    /// Fill where the distance function is negative; one pixel of anti-aliasing.
    fn shape(&mut self, b: Rect, ink: Ink, d: impl Fn(f32, f32) -> f32) {
        let b = b.grow(1.0);
        for y in (b.y.floor() as i32).max(0)..((b.y + b.h).ceil() as i32).min(self.h) {
            for x in (b.x.floor() as i32).max(0)..((b.x + b.w).ceil() as i32).min(self.w) {
                let c = 0.5 - d(x as f32 + 0.5, y as f32 + 0.5);
                if c > 0.0 { self.blend(x, y, ink, c.min(1.0)); }
            }
        }
    }

    pub fn disc(&mut self, cx: f32, cy: f32, r: f32, ink: Ink) {
        self.shape(Rect::new(cx - r, cy - r, 2.0 * r, 2.0 * r), ink, |x, y| (x - cx).hypot(y - cy) - r);
    }

    /// A circle line, `t` thick, inside radius `r`.
    pub fn ring(&mut self, cx: f32, cy: f32, r: f32, t: f32, ink: Ink) {
        self.shape(Rect::new(cx - r, cy - r, 2.0 * r, 2.0 * r), ink,
            |x, y| ((x - cx).hypot(y - cy) - (r - t / 2.0)).abs() - t / 2.0);
    }

    pub fn fill(&mut self, b: Rect, radius: f32, ink: Ink) {
        let ((cx, cy), radius) = (b.mid(), radius.min(b.w / 2.0).min(b.h / 2.0));
        self.shape(b, ink, |x, y| {
            let (qx, qy) = ((x - cx).abs() - b.w / 2.0 + radius, (y - cy).abs() - b.h / 2.0 + radius);
            qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius
        });
    }

    /// A straight line with round ends.
    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), t: f32, ink: Ink) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        let area = Rect::new(a.0.min(b.0), a.1.min(b.1), dx.abs(), dy.abs()).grow(t / 2.0);
        self.shape(area, ink, |x, y| {
            let k = (((x - a.0) * dx + (y - a.1) * dy) / len2).clamp(0.0, 1.0);
            (x - a.0 - k * dx).hypot(y - a.1 - k * dy) - t / 2.0
        });
    }

    /// `y` is the baseline. Returns the end of the text.
    pub fn text(&mut self, s: &str, x: f32, y: f32, size: f32, w: Weight, ink: Ink) -> f32 {
        let mut pen = x;
        for ch in s.chars() {
            let g = glyph(ch, size, w);
            let (m, cover) = (&g.0, &g.1);
            let (left, top) = ((pen + m.xmin as f32).round() as i32, y.round() as i32 - m.ymin - m.height as i32);
            for (i, c) in cover.iter().enumerate() {
                if *c > 0 { self.blend(left + (i % m.width) as i32, top + (i / m.width) as i32, ink, *c as f32 / 255.0); }
            }
            pen += m.advance_width;
        }
        pen
    }

    /// Text centred on a point; it shrinks to fit `max` wide.
    pub fn label(&mut self, s: &str, cx: f32, cy: f32, size: f32, max: f32, w: Weight, ink: Ink) {
        let width = text_width(s, size, w);
        let size = if width > max { size * max / width } else { size };
        // Inter's capitals are 0.727 em high.
        self.text(s, cx - text_width(s, size, w) / 2.0, cy + size * 0.3635, size, w, ink);
    }
}
