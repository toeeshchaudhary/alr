//! The phone in `alr settings`: ALR's logo, a phone that turns and changes shape with the settings, and the apps' icons
//! going in and out of it. Painted large and averaged down, so that it stays smooth at a few dots per character.

use crate::icon::Icon;
use tiny_skia::*;

pub const HOT: [u8; 3] = [0xff, 0x4b, 0x1f];
pub const INK: [u8; 3] = [0x12, 0x0a, 0x08];
/// Painted pixels to a character's width. A character counts as twice as high as wide.
const FINE: u32 = 6;

/// An icon cut to a rounded square, and the colour of the screen behind it.
pub struct Card { picture: Pixmap, tint: Color }

pub struct Scene<'a> {
    pub cards: &'a [Option<Card>],
    /// Which card is in the phone; between two while they change places. 0 is every app.
    pub place: f32,
    /// 0 upright, 1 on its side.
    pub turn: f32,
    /// The long side over the short one.
    pub shape: f32,
    /// 0 to 1 as it opens.
    pub rise: f32,
    pub gestures: f32,
    pub fps: f32,
    pub log: f32,
}

fn rgb(c: [u8; 3]) -> Color { Color::from_rgba8(c[0], c[1], c[2], 255) }

fn paint(c: Color, alpha: f32) -> Paint<'static> {
    let mut c = c;
    c.set_alpha((c.alpha() * alpha).clamp(0.0, 1.0));
    let mut p = Paint { anti_alias: true, ..Default::default() };
    p.set_color(c);
    p
}

/// A rounded rectangle around the origin.
fn rounded(w: f32, h: f32, r: f32) -> Option<Path> {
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

impl Card {
    pub fn new(icon: &Icon) -> Option<Card> {
        let size = icon.picture.width();
        let mut picture = Pixmap::new(size, size)?;
        let half = size as f32 / 2.0;
        let mut mask = Mask::new(size, size)?;
        mask.fill_path(&rounded(half * 2.0, half * 2.0, if icon.full { half * 0.46 } else { 0.0 })?, FillRule::Winding, true, Transform::from_translate(half, half));
        picture.draw_pixmap(0, 0, icon.picture.as_ref(), &PixmapPaint::default(), Transform::identity(), icon.full.then_some(&mask));
        // The screen takes the icon's colour, but darker, so that the icon stands out.
        let (mut sum, mut n) = ([0f32; 3], 0.0);
        for p in icon.picture.pixels() {
            let (r, g, b) = (p.red() as f32, p.green() as f32, p.blue() as f32);
            let strong = r.max(g).max(b) - r.min(g).min(b) + 1.0; // grey and white say little about an icon
            for (s, c) in sum.iter_mut().zip([r, g, b]) { *s += c * strong; }
            n += strong * p.alpha() as f32;
        }
        let [r, g, b] = sum.map(|s| (s / f32::max(n, 1.0) * 0.42).clamp(0.05, 0.5));
        Some(Card { picture, tint: Color::from_rgba(r, g, b, 1.0)? })
    }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    let m = |a: f32, b: f32| (a + (b - a) * t).clamp(0.0, 1.0);
    Color::from_rgba(m(a.red(), b.red()), m(a.green(), b.green()), m(a.blue(), b.blue()), 1.0).unwrap_or(a)
}

/// The logo's letters and card, as in the site's logo, `width` wide at `x`, `y`.
fn logo(to: &mut Pixmap, x: f32, y: f32, width: f32) {
    let s = width / 2593.0;
    let place = Transform::from_row(s, 0.0, 0.0, s, x, y);
    for (d, dx) in [("M8 688 341 0H613L946 688H681L629 562H315L263 688Z", 0.0), ("M0 688V0H247V499H693V688Z", 1000.0),
        ("M0 688V0H596Q673 0 724 32 776 64 802 116 828 168 828 228 828 297 798 350 767 404 708 436L844 688H565L461 473H247V688ZM247 302H509Q537 302 556 284 575 267 575 236 575 215 566 200 557 186 542 178 528 171 509 171H247Z", 1757.0)] {
        if let Some(p) = crate::icon::path(d) { to.fill_path(&p, &paint(rgb(INK), 1.0), FillRule::EvenOdd, place.pre_translate(dx, 0.0), None); }
    }
    if let Some(p) = rounded(206.0, 350.0, 34.0) {
        to.fill_path(&p, &paint(Color::WHITE, 1.0), FillRule::Winding, place.pre_translate(477.0, 291.0).pre_rotate(14.0), None);
    }
}

pub fn logo_height(width: usize) -> f32 { width as f32 * 688.0 / 2593.0 }

impl Scene<'_> {
    fn card(&self, to: &mut Pixmap, i: usize, x: f32, y: f32, size: f32, turn: f32, alpha: f32) {
        let place = Transform::from_translate(x, y).pre_rotate(turn);
        let r = size * 0.23;
        match self.cards.get(i).and_then(Option::as_ref) {
            Some(c) => {
                let s = size / c.picture.width() as f32;
                let paint = PixmapPaint { opacity: alpha.clamp(0.0, 1.0), quality: FilterQuality::Bilinear, ..Default::default() };
                to.draw_pixmap(0, 0, c.picture.as_ref(), &paint, place.pre_scale(s, s).pre_translate(-(c.picture.width() as f32) / 2.0, -(c.picture.height() as f32) / 2.0), None);
            }
            // No icon: a card like the one in the logo.
            None => if let Some(p) = rounded(size * 0.62, size, r * 0.7) {
                to.fill_path(&p, &paint(Color::WHITE, alpha), FillRule::Winding, place.pre_rotate(14.0), None);
            },
        }
    }

    /// `w` by `h` characters, each of two by `dots` dots: red, green and blue, row by row. The phone keeps clear of `top`
    /// and `bottom`; like all measures here, they are in widths of a character.
    pub fn draw(&self, w: usize, h: usize, dots: usize, logo_width: usize, top: f32, bottom: f32) -> Vec<[u8; 3]> {
        let lines = h;
        let h = h * 2;
        let f = FINE as f32;
        let Some(mut to) = Pixmap::new(w as u32 * FINE, h as u32 * FINE) else { return vec![] };
        to.fill(rgb(HOT));
        logo(&mut to, 2.0 * f, 2.0 * f, logo_width as f32 * f);

        let (room_w, room_h) = (w as f32 * f, (h as f32 - top - bottom) * f);
        let away = 1.0 - self.rise;
        let (cx, cy) = (room_w / 2.0, top * f + room_h / 2.0 + away * away * room_h * 0.9);
        // As large as fits, upright and on its side.
        let upright = (room_h, room_h / self.shape);
        let side = { let l = (room_w * 0.9).min(room_h * self.shape); (l, l / self.shape) };
        let (long, short) = (upright.0 + (side.0 - upright.0) * self.turn, upright.1 + (side.1 - upright.1) * self.turn);
        let angle = -90.0 * self.turn;
        let body = Transform::from_translate(cx, cy).pre_rotate(angle);
        let (sin, cos) = (angle.to_radians().sin().abs(), angle.to_radians().cos().abs());
        let (half_w, half_h) = ((short * cos + long * sin) / 2.0, (long * cos + short * sin) / 2.0);
        let edge = (short * 0.07).max(1.1 * f);
        let near = self.place.round().max(0.0) as usize;
        let count = self.cards.len();

        // Its neighbours look out from behind it.
        let big = short * 0.64;
        for i in (0..count).filter(|i| *i != near) {
            let d = i as f32 - self.place;
            if d.abs() > 2.6 { continue; }
            self.outside(&mut to, i, d, (cx, cy), half_w, big);
        }

        let r = short * 0.17;
        // Its keys, on the right side.
        for (at, tall) in [(-0.2, 0.13), (-0.05, 0.07)] {
            if let Some(p) = rounded(edge * 1.2, long * tall, edge * 0.4) { to.fill_path(&p, &paint(rgb(INK), 1.0), FillRule::Winding, body.pre_translate(short / 2.0, long * at), None); }
        }
        if let Some(p) = rounded(short, long, r) {
            to.fill_path(&p, &paint(Color::BLACK, 0.22), FillRule::Winding, Transform::from_translate(cx + f, cy + 1.6 * f).pre_rotate(angle), None);
            to.fill_path(&p, &paint(rgb(INK), 1.0), FillRule::Winding, body, None);
        }
        let home = (1.0 - self.place.abs() * 2.5).clamp(0.0, 1.0);
        let tint = |i: usize| self.cards.get(i).and_then(Option::as_ref).map_or(rgb([0x3a, 0x1a, 0x10]), |c| c.tint);
        let low = self.place.max(0.0).floor() as usize;
        let screen = mix(tint(low), tint((low + 1).min(count.saturating_sub(1))), self.place.max(0.0).fract());
        if let Some(p) = rounded(short - 2.0 * edge, long - 2.0 * edge, r - edge * 0.6) {
            let mut lit = paint(screen, 1.0);
            // Light from above.
            let stops = vec![GradientStop::new(0.0, mix(screen, Color::WHITE, 0.2)), GradientStop::new(0.55, screen), GradientStop::new(1.0, mix(screen, Color::BLACK, 0.45))];
            if let Some(g) = LinearGradient::new(Point::from_xy(cx, cy - half_h), Point::from_xy(cx, cy + half_h), stops, SpreadMode::Pad, Transform::identity()) { lit.shader = g; }
            // The shader is moved with the path: undo that by placing the path first.
            if let Some(p) = p.transform(body) { to.fill_path(&p, &lit, FillRule::Winding, Transform::identity(), None); }
        }
        if let Some(p) = rounded(short * 0.075, short * 0.075, short) { to.fill_path(&p, &paint(rgb(INK), 1.0), FillRule::Winding, body.pre_translate(0.0, edge * 2.0 - long / 2.0), None); }

        let (sw, sh) = (half_w - edge, half_h - edge);
        if home > 0.0 && count > 1 {
            let (columns, rows) = if sw > sh { (5, 3) } else { (3, 5) };
            let cell = (2.0 * sw / columns as f32).min(2.0 * sh / (rows as f32 + 0.6));
            for n in 0..(count - 1).min(columns * rows) {
                let (x, y) = ((n % columns) as f32 - (columns - 1) as f32 / 2.0, (n / columns) as f32 - (rows - 1) as f32 / 2.0);
                self.card(&mut to, n + 1, cx + x * cell, cy + y * cell, cell * 0.8 * (0.7 + 0.3 * home), 0.0, home);
            }
        }
        let line = |to: &mut Pixmap, x: f32, y: f32, w: f32, c: Color, a: f32| if a > 0.02 {
            if let Some(p) = rounded(w, 0.9 * f, 0.4 * f) { to.fill_path(&p, &paint(c, a), FillRule::Winding, Transform::from_translate(x, y), None); }
        };
        for (n, wide) in [0.9, 0.6, 0.75].iter().enumerate() {
            line(&mut to, cx - sw + sw * wide * 0.8 + f, cy + sh - (3.0 + 2.0 * n as f32) * f - f, sw * wide * 1.6, Color::WHITE, self.log * 0.55);
        }
        for (n, c) in [[0x6d, 0xe0, 0x8c], [0xff, 0xd9, 0xcd]].iter().enumerate() {
            line(&mut to, cx - sw + (4.2 - n as f32) * f, cy - sh + (2.0 + 2.0 * n as f32) * f, (6.0 - 2.0 * n as f32) * f, rgb(*c), self.fps);
        }
        line(&mut to, cx, cy + sh - 1.2 * f, sw * 0.8, Color::WHITE, self.gestures * 0.9);
        if near > 0 || home < 1.0 {
            let d = near as f32 - self.place;
            if near > 0 { self.outside(&mut to, near, d, (cx, cy), half_w, big); }
        }

        let (across, down) = (FINE as usize / 2, FINE as usize * 2 / dots);
        let wide = to.width() as usize;
        let mut out = Vec::with_capacity(w * 2 * lines * dots);
        for y in 0..lines * dots {
            for x in 0..w * 2 {
                let mut sum = [0u32; 3];
                for v in 0..down {
                    let row = (y * down + v) * wide + x * across;
                    for p in &to.pixels()[row..row + across] { sum[0] += p.red() as u32; sum[1] += p.green() as u32; sum[2] += p.blue() as u32; }
                }
                out.push(sum.map(|s| (s / (across * down) as u32) as u8));
            }
        }
        out
    }

    /// Card `i`, `d` places from the phone's screen: in it at 0, then smaller, turned, and past its edge.
    fn outside(&self, to: &mut Pixmap, i: usize, d: f32, (cx, cy): (f32, f32), half_w: f32, big: f32) {
        let far = d.abs();
        let one = far.min(1.0);
        let size = big * (1.0 - 0.3 * one - 0.12 * (far - one));
        let x = cx + d.signum() * (one * (half_w + size * 0.22) + (far - one) * size * 0.75);
        // They jump a little on the way, and sit at different heights.
        let y = cy - (one * std::f32::consts::PI).sin() * big * 0.35 + d.clamp(-2.0, 2.0) * big * 0.42;
        let alpha = if i == 0 { (far * 2.5 - 0.2).clamp(0.0, 1.0) } else { 1.0 };
        self.card(to, i, x, y, size, d.clamp(-2.0, 2.0) * 11.0, alpha * (2.6 - far).clamp(0.0, 1.0));
    }
}
