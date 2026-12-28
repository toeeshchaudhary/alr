//! The icon and name of an installed app, from its APKs: PNG, WebP, and the drawings Android puts together from layers,
//! shapes and vectors. What cannot be drawn is left out; an icon is never worth an error.

use alr_apk::{arsc::Table, axml::{self, Node, TypedValue}, zip::Zip};
use std::path::PathBuf;
use tiny_skia::*;

/// Icons are squares of this many pixels.
pub const SIZE: u32 = 288;
/// Files bigger than this are game data, not icons.
const MOST: u64 = 300 << 20;

pub struct Icon {
    pub picture: Pixmap,
    /// Filled to the edges, to be cut to a shape by whoever shows it.
    pub full: bool,
}

struct Package { zips: Vec<Zip>, tables: Vec<Table> }

enum Found { File(String), Color(Color) }

/// Icon and name. Reading a big APK takes a moment.
pub fn load(apks: &[PathBuf]) -> (Option<Icon>, Option<String>) {
    let zips: Vec<Zip> = apks.iter().filter(|p| p.metadata().is_ok_and(|m| m.len() < MOST)).filter_map(|p| Zip::open(p).ok())
        .filter(|z| z.find("resources.arsc").is_some()).collect();
    let tables = zips.iter().filter_map(|z| Table::new(z.read("resources.arsc").ok()?)).collect();
    let p = Package { zips, tables };
    let Some(app) = p.xml("AndroidManifest.xml").and_then(|m| m.find_child("application").cloned()) else { return (None, None) };
    let label = app.attr_ref("label").and_then(|id| p.text(id));
    let icon = app.attr("icon").or(app.attr("roundIcon")).and_then(|v| p.icon(v));
    (icon, label)
}

fn color(v: u32) -> Color { Color::from_rgba8((v >> 16) as u8, (v >> 8) as u8, v as u8, (v >> 24) as u8) }

fn faded(c: Color, by: f32) -> Color { let mut c = c; c.set_alpha((c.alpha() * by).clamp(0.0, 1.0)); c }

fn canvas(size: u32) -> Pixmap { Pixmap::new(size, size).expect("not empty") }

impl Package {
    fn file(&self, name: &str) -> Option<Vec<u8>> { self.zips.iter().find_map(|z| z.read(name).ok()) }
    fn xml(&self, name: &str) -> Option<Node> { axml::parse(&self.file(name)?).ok() }

    fn text(&self, mut id: u32) -> Option<String> {
        for _ in 0..8 {
            let (t, v) = self.tables.iter().find_map(|t| t.variants(id).into_iter().next().map(|v| (t, v)))?;
            match v.data_type { 1 => id = v.data, 3 => return t.string(v.data).map(Into::into), _ => return None }
        }
        None
    }

    fn look_up(&self, mut id: u32) -> Option<Found> {
        for _ in 0..8 {
            // A drawing for any screen first, then the finest picture.
            let (t, v) = self.tables.iter().flat_map(|t| t.variants(id).into_iter().map(move |v| (t, v)))
                .filter(|(_, v)| !v.night && v.sdk <= 36)
                .max_by_key(|(_, v)| (match v.density { 0xfffe => 10000, 0 => 160, 0xffff => 1, d => d as u32 }, v.sdk))?;
            match v.data_type {
                1 => id = v.data,
                3 => return t.string(v.data).map(|s| Found::File(s.into())),
                0x1c..=0x1f => return Some(Found::Color(color(v.data))),
                _ => return None,
            }
        }
        None
    }

    fn icon(&self, v: &TypedValue) -> Option<Icon> {
        let mut out = canvas(SIZE);
        if let TypedValue::Ref(id) = v {
            if let Some(Found::File(name)) = self.look_up(*id) {
                if let Some(n) = name.ends_with(".xml").then(|| self.xml(&name)).flatten().filter(|n| n.name == "adaptive-icon") {
                    // Layers are 108 wide, of which the middle 72 show.
                    let mut big = canvas(SIZE * 3 / 2);
                    let drawn = ["background", "foreground"].map(|l| n.find_child(l).is_some_and(|l| self.held(l, &mut big, 0)));
                    let at = -(SIZE as i32) / 4;
                    out.draw_pixmap(at, at, big.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                    return drawn[1].then_some(Icon { picture: out, full: drawn[0] });
                }
            }
        }
        self.draw(v, &mut out, 0).then_some(Icon { picture: out, full: false })
    }

    /// What an element shows: its `drawable`, or the element inside.
    fn held(&self, n: &Node, to: &mut Pixmap, depth: u8) -> bool {
        match n.attr("drawable").or(n.attr("src")) {
            Some(v) => self.draw(v, to, depth),
            None => n.children.first().is_some_and(|c| self.node(c, to, depth)),
        }
    }

    /// Fill `to` with a drawable. Whether there was anything to see.
    fn draw(&self, v: &TypedValue, to: &mut Pixmap, depth: u8) -> bool {
        if depth > 8 { return false; }
        let name = match v {
            TypedValue::Ref(id) => match self.look_up(*id) {
                Some(Found::File(name)) => name,
                Some(Found::Color(c)) => { over(to, c); return true; }
                None => return false,
            },
            TypedValue::String(name) => name.clone(),
            _ => return self.color(Some(v)).map(|c| over(to, c)).is_some(),
        };
        if name.ends_with(".xml") { return self.xml(&name).is_some_and(|n| self.node(&n, to, depth + 1)); }
        let Some(picture) = self.file(&name).and_then(|b| decode(&b)) else { return false };
        let (x, y) = (to.width() as f32 / picture.width() as f32, to.height() as f32 / picture.height() as f32);
        to.draw_pixmap(0, 0, shrink(&picture, to.width()).as_ref().unwrap_or(&picture).as_ref(),
            &PixmapPaint { quality: FilterQuality::Bicubic, ..Default::default() },
            if picture.width() >= to.width() * 2 { Transform::identity() } else { Transform::from_scale(x, y) }, None);
        true
    }

    fn node(&self, n: &Node, to: &mut Pixmap, depth: u8) -> bool {
        if depth > 8 { return false; }
        let part = |to: &mut Pixmap, n: &Node, insets: [f32; 4]| {
            let mut layer = canvas(to.width());
            if !self.held(n, &mut layer, depth + 1) { return false; }
            let (w, [l, t, r, b]) = (to.width() as f32, insets);
            let place = Transform::from_row((1.0 - l - r).max(0.01), 0.0, 0.0, (1.0 - t - b).max(0.01), l * w, t * w);
            to.draw_pixmap(0, 0, layer.as_ref(), &PixmapPaint { quality: FilterQuality::Bicubic, ..Default::default() }, place, None);
            true
        };
        let inset = |n: &Node, name: &str| n.attr(name).or(n.attr("inset")).map_or(0.0, |v| share(v)).clamp(-0.5, 0.49);
        match n.name.as_str() {
            "vector" => self.vector(n, to),
            "bitmap" => n.attr("src").is_some_and(|v| self.draw(v, to, depth + 1)),
            "color" => self.color(n.attr("color")).map(|c| over(to, c)).is_some(),
            "inset" => part(to, n, ["insetLeft", "insetTop", "insetRight", "insetBottom"].map(|a| inset(n, a))),
            "layer-list" => {
                let mut any = false;
                for i in n.children_named("item") { any |= part(to, i, ["left", "top", "right", "bottom"].map(|a| i.attr(a).map_or(0.0, share).clamp(0.0, 0.49))); }
                any
            }
            "shape" => {
                let w = to.width() as f32;
                let mut paint = Paint { anti_alias: true, ..Default::default() };
                if let Some(g) = n.find_child("gradient") {
                    let stops = [("startColor", 0.0), ("centerColor", 0.5), ("endColor", 1.0)].iter()
                        .filter_map(|(a, at)| Some(GradientStop::new(*at, self.color(g.attr(a))?))).collect::<Vec<_>>();
                    let angle = g.attr("angle").map_or(0.0, number).to_radians();
                    let (x, y) = (angle.cos() * w / 2.0, angle.sin() * w / 2.0);
                    let Some(s) = LinearGradient::new(Point::from_xy(w / 2.0 - x, w / 2.0 + y), Point::from_xy(w / 2.0 + x, w / 2.0 - y),
                        stops, SpreadMode::Pad, Transform::identity()) else { return false };
                    paint.shader = s;
                } else {
                    let Some(c) = n.find_child("solid").and_then(|s| self.color(s.attr("color"))) else { return false };
                    paint.set_color(c);
                }
                let area = Rect::from_xywh(0.0, 0.0, w, w).expect("not empty");
                let path = if n.attr_i32("shape") == Some(1) { PathBuilder::from_oval(area).expect("not empty") } else { PathBuilder::from_rect(area) };
                to.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
                true
            }
            "selector" | "animated-selector" | "level-list" => n.children_named("item").last().is_some_and(|i| self.held(i, to, depth + 1)),
            "animated-vector" => self.held(n, to, depth + 1),
            _ => false,
        }
    }

    fn color(&self, v: Option<&TypedValue>) -> Option<Color> {
        match v? {
            TypedValue::Other { data_type: 0x1c..=0x1f, data } => Some(color(*data)),
            TypedValue::Ref(id) => match self.look_up(*id)? {
                Found::Color(c) => Some(c),
                Found::File(name) => {
                    let n = self.xml(&name)?;
                    // A list of colours for states: the last is for none of them.
                    n.children_named("item").last().and_then(|i| match i.attr("color") {
                        Some(TypedValue::Ref(r)) if r == id => None,
                        c => self.color(c),
                    })
                }
            },
            _ => None,
        }
    }

    fn paint(&self, v: Option<&TypedValue>, alpha: f32) -> Option<Paint<'static>> {
        let mut paint = Paint { anti_alias: true, ..Default::default() };
        if let Some(c) = self.color(v) {
            paint.set_color(faded(c, alpha));
            return (c.alpha() * alpha > 0.0).then_some(paint);
        }
        let TypedValue::Ref(id) = v? else { return None };
        let Found::File(name) = self.look_up(*id)? else { return None };
        let n = self.xml(&name).filter(|n| n.name == "gradient")?;
        let get = |a: &str| n.attr(a).map_or(0.0, number);
        let mut stops: Vec<_> = n.children_named("item").filter_map(|i| Some(GradientStop::new(i.attr("offset").map_or(0.0, number), faded(self.color(i.attr("color"))?, alpha)))).collect();
        if stops.is_empty() {
            stops = [("startColor", 0.0), ("centerColor", 0.5), ("endColor", 1.0)].iter()
                .filter_map(|(a, at)| Some(GradientStop::new(*at, faded(self.color(n.attr(a))?, alpha)))).collect();
        }
        if stops.is_empty() { return None; }
        paint.shader = if n.attr_i32("type") == Some(1) {
            let c = Point::from_xy(get("centerX"), get("centerY"));
            RadialGradient::new(c, c, get("gradientRadius"), stops, SpreadMode::Pad, Transform::identity())?
        } else {
            LinearGradient::new(Point::from_xy(get("startX"), get("startY")), Point::from_xy(get("endX"), get("endY")), stops, SpreadMode::Pad, Transform::identity())?
        };
        Some(paint)
    }

    fn vector(&self, n: &Node, to: &mut Pixmap) -> bool {
        let (w, h) = (n.attr("viewportWidth").map_or(0.0, number), n.attr("viewportHeight").map_or(0.0, number));
        if w <= 0.0 || h <= 0.0 { return false; }
        let scale = (to.width() as f32 / w).min(to.height() as f32 / h);
        let place = Transform::from_row(scale, 0.0, 0.0, scale, (to.width() as f32 - w * scale) / 2.0, (to.height() as f32 - h * scale) / 2.0);
        self.group(n, to, place, n.attr("alpha").map_or(1.0, number), 0)
    }

    fn group(&self, n: &Node, to: &mut Pixmap, place: Transform, alpha: f32, depth: u8) -> bool {
        let mut any = false;
        let mut clip: Option<Mask> = None;
        for c in &n.children {
            let get = |a: &str, or: f32| c.attr(a).map_or(or, number);
            match c.name.as_str() {
                "group" if depth < 16 => {
                    let (px, py) = (get("pivotX", 0.0), get("pivotY", 0.0));
                    let t = place.pre_translate(get("translateX", 0.0) + px, get("translateY", 0.0) + py)
                        .pre_concat(Transform::from_rotate(get("rotation", 0.0))).pre_scale(get("scaleX", 1.0), get("scaleY", 1.0)).pre_translate(-px, -py);
                    any |= self.group(c, to, t, alpha, depth + 1);
                }
                "clip-path" => {
                    let mut m = Mask::new(to.width(), to.height());
                    if let (Some(m), Some(p)) = (&mut m, c.attr_str("pathData").and_then(|d| path(&d))) { m.fill_path(&p, FillRule::Winding, true, place); clip = Some(m.clone()); }
                }
                "path" => {
                    let Some(p) = c.attr_str("pathData").and_then(|d| path(&d)) else { continue };
                    let rule = if c.attr_i32("fillType") == Some(1) { FillRule::EvenOdd } else { FillRule::Winding };
                    if let Some(paint) = self.paint(c.attr("fillColor"), alpha * get("fillAlpha", 1.0)) {
                        to.fill_path(&p, &paint, rule, place, clip.as_ref());
                        any = true;
                    }
                    let width = get("strokeWidth", 0.0);
                    if let Some(paint) = self.paint(c.attr("strokeColor"), alpha * get("strokeAlpha", 1.0)).filter(|_| width > 0.0) {
                        let line_cap = match c.attr_i32("strokeLineCap") { Some(1) => LineCap::Round, Some(2) => LineCap::Square, _ => LineCap::Butt };
                        let line_join = match c.attr_i32("strokeLineJoin") { Some(1) => LineJoin::Round, Some(2) => LineJoin::Bevel, _ => LineJoin::Miter };
                        to.stroke_path(&p, &paint, &Stroke { width, line_cap, line_join, ..Default::default() }, place, clip.as_ref());
                        any = true;
                    }
                }
                _ => {}
            }
        }
        any
    }
}

fn over(to: &mut Pixmap, c: Color) {
    let mut paint = Paint::default();
    paint.set_color(c);
    let all = Rect::from_xywh(0.0, 0.0, to.width() as f32, to.height() as f32).expect("not empty");
    to.fill_rect(all, &paint, Transform::identity(), None);
}

/// The number of a dimension or fraction: 24 bits with the point at one of four places.
fn complex(v: u32) -> f32 { (v & 0xffff_ff00) as i32 as f32 / 256.0 / [1.0, 128.0, 32768.0, 8388608.0][(v >> 4 & 3) as usize] }

fn number(v: &TypedValue) -> f32 {
    match v {
        TypedValue::Float(f) => *f,
        TypedValue::Int(i) => *i as f32,
        TypedValue::Other { data_type: 5 | 6, data } => complex(*data),
        TypedValue::String(s) => s.parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// An inset as a share of the whole. Lengths are taken as those of a layer 108 wide.
fn share(v: &TypedValue) -> f32 {
    match v { TypedValue::Other { data_type: 6, data } => complex(*data), v => number(v) / 108.0 }
}

fn decode(bytes: &[u8]) -> Option<Pixmap> {
    let (w, h, rgba) = if bytes.starts_with(b"RIFF") {
        let mut d = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)).ok()?;
        let (w, h) = d.dimensions();
        if w > 2048 || h > 2048 { return None; }
        let mut buf = vec![0; d.output_buffer_size()?];
        let alpha = d.has_alpha();
        d.read_image(&mut buf).ok()?;
        (w, h, if alpha { buf } else { buf.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect() })
    } else {
        let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
        d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut r = d.read_info().ok()?;
        if r.info().width > 2048 || r.info().height > 2048 { return None; }
        let mut buf = vec![0; r.output_buffer_size()?];
        let i = r.next_frame(&mut buf).ok()?;
        buf.truncate(i.buffer_size());
        let rgba = match i.color_type {
            png::ColorType::Rgba => buf,
            png::ColorType::Rgb => buf.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
            png::ColorType::Grayscale => buf.iter().flat_map(|v| [*v, *v, *v, 255]).collect(),
            png::ColorType::GrayscaleAlpha => buf.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
            png::ColorType::Indexed => return None,
        };
        (i.width, i.height, rgba)
    };
    let mut out = Pixmap::new(w, h)?;
    for (to, p) in out.pixels_mut().iter_mut().zip(rgba.chunks_exact(4)) { *to = ColorU8::from_rgba(p[0], p[1], p[2], p[3]).premultiply(); }
    Some(out)
}

/// `from` made `size` wide by averaging, when it is at least twice that. Finer than what a drawing library does.
pub fn shrink(from: &Pixmap, size: u32) -> Option<Pixmap> {
    if from.width() < size * 2 || size == 0 { return None; }
    let mut out = canvas(size);
    let (w, h) = (from.width(), from.height());
    for y in 0..size {
        for x in 0..size {
            let (x0, x1, y0, y1) = (x * w / size, ((x + 1) * w / size).max(x * w / size + 1), y * h / size, ((y + 1) * h / size).max(y * h / size + 1));
            let (mut sum, mut n) = ([0u32; 4], 0);
            for v in y0..y1.min(h) {
                for u in x0..x1.min(w) {
                    let p = from.pixels()[(v * w + u) as usize];
                    for (s, c) in sum.iter_mut().zip([p.red(), p.green(), p.blue(), p.alpha()]) { *s += c as u32; }
                    n += 1;
                }
            }
            let [r, g, b, a] = sum.map(|s| (s / n.max(1)) as u8);
            out.pixels_mut()[(y * size + x) as usize] = PremultipliedColorU8::from_rgba(r.min(a), g.min(a), b.min(a), a).expect("premultiplied");
        }
    }
    Some(out)
}

/// The path language of SVG, which Android's vectors use too.
pub fn path(text: &str) -> Option<tiny_skia::Path> {
    let b = text.as_bytes();
    let mut i = 0;
    let skip = |i: &mut usize| while *i < b.len() && (b[*i].is_ascii_whitespace() || b[*i] == b',') { *i += 1; };
    let num = |i: &mut usize| -> Option<f32> {
        skip(i);
        let start = *i;
        if matches!(b.get(*i), Some(b'+' | b'-')) { *i += 1; }
        let (mut dot, mut digits) = (false, false);
        while let Some(c) = b.get(*i) {
            match c {
                b'0'..=b'9' => digits = true,
                b'.' if !dot => dot = true,
                b'e' | b'E' if digits => { *i += 1; if matches!(b.get(*i), Some(b'+' | b'-')) { *i += 1; } dot = true; continue; }
                _ => break,
            }
            *i += 1;
        }
        text.get(start..*i)?.parse().ok()
    };
    // The two flags of an arc may stand without anything between them.
    let flag = |i: &mut usize| -> Option<bool> { skip(i); let v = *b.get(*i)?; *i += 1; Some(v == b'1') };
    let mut p = PathBuilder::new();
    let (mut x, mut y, mut sx, mut sy) = (0f32, 0f32, 0f32, 0f32);
    let (mut cx, mut cy, mut last, mut open) = (0f32, 0f32, b' ', false);
    let mut cmd = b' ';
    loop {
        skip(&mut i);
        let Some(&c) = b.get(i) else { break };
        if c.is_ascii_alphabetic() { cmd = c; i += 1; } else if matches!(cmd, b' ' | b'z' | b'Z') { return None; }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
        let op = cmd.to_ascii_uppercase();
        if !open && !matches!(op, b'M' | b'Z') { p.move_to(x, y); open = true; }
        match op {
            b'M' => {
                (x, y) = (ox + num(&mut i)?, oy + num(&mut i)?);
                (sx, sy) = (x, y);
                p.move_to(x, y);
                open = true;
                cmd = if rel { b'l' } else { b'L' };
            }
            b'L' => { (x, y) = (ox + num(&mut i)?, oy + num(&mut i)?); p.line_to(x, y); }
            b'H' => { x = ox + num(&mut i)?; p.line_to(x, y); }
            b'V' => { y = oy + num(&mut i)?; p.line_to(x, y); }
            b'C' | b'S' => {
                let (ax, ay) = if op == b'C' { (ox + num(&mut i)?, oy + num(&mut i)?) }
                    else if matches!(last, b'C' | b'S') { (2.0 * x - cx, 2.0 * y - cy) } else { (x, y) };
                (cx, cy) = (ox + num(&mut i)?, oy + num(&mut i)?);
                (x, y) = (ox + num(&mut i)?, oy + num(&mut i)?);
                p.cubic_to(ax, ay, cx, cy, x, y);
            }
            b'Q' | b'T' => {
                (cx, cy) = if op == b'Q' { (ox + num(&mut i)?, oy + num(&mut i)?) }
                    else if matches!(last, b'Q' | b'T') { (2.0 * x - cx, 2.0 * y - cy) } else { (x, y) };
                (x, y) = (ox + num(&mut i)?, oy + num(&mut i)?);
                p.quad_to(cx, cy, x, y);
            }
            b'A' => {
                let (rx, ry, turn) = (num(&mut i)?, num(&mut i)?, num(&mut i)?);
                let (large, sweep) = (flag(&mut i)?, flag(&mut i)?);
                let to = (ox + num(&mut i)?, oy + num(&mut i)?);
                arc(&mut p, (x, y), to, rx.abs(), ry.abs(), turn.to_radians(), large, sweep);
                (x, y) = to;
            }
            b'Z' => { p.close(); (x, y) = (sx, sy); open = false; }
            _ => return None,
        }
        last = op;
    }
    p.finish()
}

/// An elliptical arc as curves: from end points to centre as in the appendix of the SVG specification.
#[allow(clippy::too_many_arguments)]
fn arc(p: &mut PathBuilder, (x0, y0): (f32, f32), (x1, y1): (f32, f32), mut rx: f32, mut ry: f32, turn: f32, large: bool, sweep: bool) {
    if rx < 1e-6 || ry < 1e-6 { p.line_to(x1, y1); return; }
    if (x0 - x1).abs() < 1e-9 && (y0 - y1).abs() < 1e-9 { return; }
    let (s, c) = turn.sin_cos();
    let (dx, dy) = ((x0 - x1) / 2.0, (y0 - y1) / 2.0);
    let (ux, uy) = (c * dx + s * dy, c * dy - s * dx);
    let grow = (ux * ux / (rx * rx) + uy * uy / (ry * ry)).sqrt();
    if grow > 1.0 { rx *= grow; ry *= grow; }
    let (a, b) = (rx * rx * uy * uy, ry * ry * ux * ux);
    let k = ((rx * rx * ry * ry - a - b).max(0.0) / (a + b)).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let (qx, qy) = (k * rx * uy / ry, -k * ry * ux / rx);
    let (mx, my) = (c * qx - s * qy + (x0 + x1) / 2.0, s * qx + c * qy + (y0 + y1) / 2.0);
    let from = ((uy - qy) / ry).atan2((ux - qx) / rx);
    let mut by = ((-uy - qy) / ry).atan2((-ux - qx) / rx) - from;
    let full = std::f32::consts::TAU;
    if sweep && by < 0.0 { by += full; } else if !sweep && by > 0.0 { by -= full; }
    let n = (by.abs() / (full / 4.0) - 1e-4).ceil().max(1.0);
    let (step, t) = (by / n, 4.0 / 3.0 * (by / n / 4.0).tan());
    let at = |x: f32, y: f32| (mx + c * rx * x - s * ry * y, my + s * rx * x + c * ry * y);
    for i in 0..n as i32 {
        let (s0, c0) = (from + step * i as f32).sin_cos();
        let (s1, c1) = (from + step * (i + 1) as f32).sin_cos();
        let (a, b, e) = (at(c0 - t * s0, s0 + t * c0), at(c1 + t * s1, s1 - t * c1), at(c1, s1));
        p.cubic_to(a.0, a.1, b.0, b.1, e.0, e.1);
    }
}

/// `load`, remembered beside the app until `stamp` changes with an update.
pub fn cached(dir: &std::path::Path, stamp: &str, apks: &[PathBuf]) -> (Option<Icon>, Option<String>) {
    let (file, notes) = (dir.join("icon.png"), dir.join("icon.txt"));
    let stamp = &format!("{stamp} {SIZE}");
    let known = || {
        let text = std::fs::read_to_string(&notes).ok()?;
        let mut lines = text.splitn(3, '\n');
        let kind = (lines.next()? == stamp).then(|| lines.next())??;
        let label = lines.next().filter(|l| !l.is_empty()).map(Into::into);
        let icon = if kind == "none" { None } else { Some(Icon { picture: decode(&std::fs::read(&file).ok()?)?, full: kind == "full" }) };
        Some((icon, label))
    };
    if let Some(found) = known() { return found; }
    let (icon, label) = load(apks);
    let save = || -> Option<()> {
        if let Some(i) = &icon { std::fs::write(&file, encode(&i.picture)?).ok()?; }
        let kind = match &icon { None => "none", Some(i) if i.full => "full", _ => "free" };
        std::fs::write(&notes, format!("{stamp}\n{kind}\n{}", label.as_deref().unwrap_or(""))).ok()
    };
    let _ = save();
    (icon, label)
}

fn encode(picture: &Pixmap) -> Option<Vec<u8>> {
    let mut out = vec![];
    let mut e = png::Encoder::new(&mut out, picture.width(), picture.height());
    e.set_color(png::ColorType::Rgba);
    let bytes: Vec<u8> = picture.pixels().iter().map(|p| p.demultiply()).flat_map(|p| [p.red(), p.green(), p.blue(), p.alpha()]).collect();
    e.write_header().ok()?.write_image_data(&bytes).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        let area = |t: &str| { let b = path(t).unwrap().bounds(); [b.left(), b.top(), b.right(), b.bottom()].map(|v| (v * 10.0).round() / 10.0) };
        assert_eq!(area("M1,2h3v4H1z"), [1.0, 2.0, 4.0, 6.0]);
        assert_eq!(area("m1 2 3-0 0 4-3 0Z"), [1.0, 2.0, 4.0, 6.0]);
        assert_eq!(area("M0 0L.5.5 1e1-2"), [0.0, -2.0, 10.0, 0.5]);
        let round = area("M10 0a10 10 0 10.01 0z"); // the flags without a gap
        assert!(round.iter().zip([0.0, 0.0, 20.0, 20.0]).all(|(a, b): (&f32, f32)| (a - b).abs() < 0.2), "{round:?}");
        assert_eq!(area("M0 0q5 5 10 0t10 0")[2], 20.0);
        for bad in ["", "1 2", "M1", "M0 0 L x", "M0 0 z 1"] { assert!(path(bad).is_none(), "{bad}"); }
    }

    #[test]
    fn numbers() {
        assert_eq!(complex(0x0000_1801), 24.0);
        assert!((complex(0x2000_0030) - 0.25).abs() < 1e-6);
        assert!((share(&TypedValue::Other { data_type: 5, data: 0x0000_1b01 }) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn remembered_until_the_next_update() {
        let dir = std::env::temp_dir().join(format!("alr-icon-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(cached(&dir, "1", &[]).0.is_none());
        let mut p = canvas(SIZE);
        over(&mut p, Color::from_rgba8(200, 40, 10, 255));
        std::fs::write(dir.join("icon.png"), encode(&p).unwrap()).unwrap();
        std::fs::write(dir.join("icon.txt"), format!("1 {SIZE}\nfull\nNotes")).unwrap();
        let (icon, label) = cached(&dir, "1", &[]);
        assert!(icon.is_some_and(|i| i.full && i.picture == p) && label.as_deref() == Some("Notes"));
        assert!(cached(&dir, "2", &[]).0.is_none() && cached(&dir, "1", &[]).1.is_none());
        assert_eq!(shrink(&p, 10).unwrap().pixels()[55].red(), 200);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ALR_ICON_SHEET=out.png ALR_ICON_APPS=dir: every installed app's icon side by side, to look at.
    #[test]
    #[ignore]
    fn sheet() {
        let mut apps: Vec<_> = std::fs::read_dir(std::env::var("ALR_ICON_APPS").unwrap()).unwrap().flatten().map(|e| e.path()).collect();
        apps.sort();
        let mut out = Pixmap::new(SIZE * 7, SIZE * apps.len().div_ceil(7) as u32).unwrap();
        out.fill(Color::from_rgba8(255, 75, 31, 255));
        for (i, a) in apps.iter().enumerate() {
            let t = std::time::Instant::now();
            let mut files: Vec<_> = std::fs::read_dir(a.join("apks")).unwrap().flatten().map(|e| e.path()).collect();
            files.sort();
            let (icon, label) = load(&files);
            println!("{} {:?} {} {} ms", a.file_name().unwrap().to_string_lossy(), label, icon.as_ref().map_or("none", |i| if i.full { "full" } else { "free" }), t.elapsed().as_millis());
            if let Some(icon) = icon { out.draw_pixmap((i % 7) as i32 * SIZE as i32, (i / 7) as i32 * SIZE as i32, icon.picture.as_ref(), &PixmapPaint::default(), Transform::identity(), None); }
        }
        out.fill_rect(Rect::from_xywh(0.0, 0.0, 1.0, 1.0).unwrap(), &Paint::default(), Transform::identity(), None);
        let mut e = png::Encoder::new(std::fs::File::create(std::env::var("ALR_ICON_SHEET").unwrap()).unwrap(), out.width(), out.height());
        e.set_color(png::ColorType::Rgba);
        e.write_header().unwrap().write_image_data(out.data()).unwrap();
    }
}
