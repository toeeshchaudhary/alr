//! Pictures in a terminal, pixel for pixel: as sixels, or the way kitty and Ghostty want them.

use std::fmt::Write;

/// Opaque pixels, row by row.
#[derive(Clone, PartialEq)]
pub struct Picture { pub w: usize, pub h: usize, pub dots: Vec<[u8; 3]> }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way { Sixel, Kitty }

/// Asks for both ways. Every terminal answers the last question, so nobody waits for the first in vain.
pub const QUESTION: &str = "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\x1b[c";

/// What the terminal said, once it is all there, and what else was typed meanwhile.
pub fn answer(bytes: &[u8]) -> Option<(Option<Way>, Vec<u8>)> {
    let find = |from: &[u8]| bytes.windows(from.len()).position(|w| w == from);
    let start = find(b"\x1b[?")?;
    let end = start + bytes[start..].iter().position(|b| *b == b'c')?;
    let sixel = bytes[start + 3..end].split(|b| *b == b';').any(|v| v == b"4");
    let mut rest = bytes.to_vec();
    rest.drain(start..=end);
    let mut kitty = false;
    if let Some(a) = find(b"\x1b_G") {
        let b = a + bytes[a..].windows(2).position(|w| w == b"\x1b\\")? + 2;
        kitty = bytes[a..b].ends_with(b";OK\x1b\\");
        if b <= start { rest.drain(a..b); }
    }
    Some((if kitty { Some(Way::Kitty) } else { sixel.then_some(Way::Sixel) }, rest))
}

impl Picture {
    /// The rectangle outside of which `old` is the same, on a grid of `cell`: x, y, w, h.
    pub fn differs(&self, old: &Picture, cell: (usize, usize)) -> Option<(usize, usize, usize, usize)> {
        if (old.w, old.h) != (self.w, self.h) { return Some((0, 0, self.w, self.h)); }
        let (mut left, mut right, mut top, mut bottom) = (self.w, 0, self.h, 0);
        for (y, (a, b)) in self.dots.chunks(self.w).zip(old.dots.chunks(self.w)).enumerate() {
            if a == b { continue; }
            top = top.min(y);
            bottom = y + 1;
            left = left.min(a.iter().zip(b).position(|(a, b)| a != b).unwrap_or(left));
            right = right.max(self.w - a.iter().zip(b).rev().position(|(a, b)| a != b).unwrap_or(self.w));
        }
        if bottom == 0 { return None; }
        let (x, y) = (left / cell.0 * cell.0, top / cell.1 * cell.1);
        Some((x, y, right.next_multiple_of(cell.0).min(self.w) - x, bottom.next_multiple_of(cell.1).min(self.h) - y))
    }

    pub fn part(&self, (x, y, w, h): (usize, usize, usize, usize)) -> Picture {
        Picture { w, h, dots: (y..y + h).flat_map(|y| &self.dots[y * self.w + x..][..w]).copied().collect() }
    }

    /// The codes that show it where the cursor is. `id` tells kitty which picture this one replaces.
    pub fn codes(&self, way: Way, id: usize) -> String { match way { Way::Sixel => self.sixel(), Way::Kitty => self.kitty(id) } }

    fn kitty(&self, id: usize) -> String {
        let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::fast());
        std::io::Write::write_all(&mut z, self.dots.as_flattened()).expect("in memory");
        let text = base64(&z.finish().expect("in memory"));
        let mut out = String::with_capacity(text.len() + 4096);
        let mut parts = text.as_bytes().chunks(4096).peekable();
        let mut head = format!("a=T,f=24,o=z,s={},v={},i={id},p=1,C=1,q=2,", self.w, self.h);
        while let Some(p) = parts.next() {
            let _ = write!(out, "\x1b_G{head}m={};{}\x1b\\", parts.peek().is_some() as u8, std::str::from_utf8(p).expect("base64"));
            head.clear();
        }
        out
    }

    fn sixel(&self) -> String {
        let (index, colors) = self.palette();
        let mut out = format!("\x1bP0;1;0q\"1;1;{};{}", self.w, self.h);
        for (i, c) in colors.iter().enumerate() {
            let [r, g, b] = c.map(|v| (v as u32 * 100 + 127) / 255);
            let _ = write!(out, "#{i};2;{r};{g};{b}");
        }
        // For each colour the columns of a band it is in, and which of the six dots there.
        let mut seen: Vec<Vec<(usize, u8)>> = vec![vec![]; colors.len()];
        for band in index.chunks(self.w * 6) {
            let mut used: Vec<u8> = vec![];
            for x in 0..self.w {
                for (y, row) in band.chunks(self.w).enumerate() {
                    let columns = &mut seen[row[x] as usize];
                    if columns.is_empty() { used.push(row[x]); }
                    match columns.last_mut() { Some(l) if l.0 == x => l.1 |= 1 << y, _ => columns.push((x, 1 << y)) }
                }
            }
            for c in used {
                let _ = write!(out, "#{c}");
                let (mut at, mut run, mut dots) = (0, 0, 0);
                for (x, d) in seen[c as usize].drain(..) {
                    if x == at && d == dots { run += 1; at += 1; continue; }
                    repeat(&mut out, run, dots);
                    repeat(&mut out, x - at, 0);
                    (at, run, dots) = (x + 1, 1, d);
                }
                repeat(&mut out, run, dots);
                out.push('$');
            }
            out.push('-');
        }
        out + "\x1b\\"
    }

    /// At most 256 colours, and which one each dot has. Splits the busiest box of colours until there are enough.
    fn palette(&self) -> (Vec<u8>, Vec<[u8; 3]>) {
        const STEP: usize = 64;
        let slot = |c: &[u8; 3]| (c[0] as usize >> 2) * STEP * STEP + (c[1] as usize >> 2) * STEP + (c[2] as usize >> 2);
        let mut sums = vec![[0u32; 4]; STEP * STEP * STEP];
        for d in &self.dots { let s = &mut sums[slot(d)]; for i in 0..3 { s[i] += d[i] as u32; } s[3] += 1; }
        struct Color { slot: usize, rgb: [f32; 3], count: f32 }
        let all: Vec<Color> = sums.iter().enumerate().filter(|s| s.1[3] > 0)
            .map(|(slot, s)| Color { slot, rgb: std::array::from_fn(|i| s[i] as f32 / s[3] as f32), count: s[3] as f32 }).collect();
        // Mean, the axis it is widest along, and how much there is to gain from splitting.
        let measure = |b: &[Color]| {
            let n: f32 = b.iter().map(|c| c.count).sum();
            let mean: [f32; 3] = std::array::from_fn(|i| b.iter().map(|c| c.rgb[i] * c.count).sum::<f32>() / n);
            // Weighed by the root of how often: large plain areas would take all the colours otherwise.
            let off: [f32; 3] = std::array::from_fn(|i| b.iter().map(|c| (c.rgb[i] - mean[i]).powi(2) * c.count.sqrt()).sum());
            let axis = (0..3).max_by(|a, b| off[*a].total_cmp(&off[*b])).unwrap_or(0);
            (mean, axis, off.iter().sum::<f32>())
        };
        let first = measure(&all);
        let mut boxes = vec![(all, first)];
        while boxes.len() < 256 {
            let Some(at) = (0..boxes.len()).filter(|i| boxes[*i].0.len() > 1 && boxes[*i].1.2 > 0.0).max_by(|a, b| boxes[*a].1.2.total_cmp(&boxes[*b].1.2)) else { break };
            let (colors, (mean, axis, _)) = boxes.swap_remove(at);
            let (a, b): (Vec<_>, Vec<_>) = colors.into_iter().partition(|c| c.rgb[axis] <= mean[axis]);
            for part in [a, b] { if !part.is_empty() { let m = measure(&part); boxes.push((part, m)); } }
        }
        let mut which = vec![0u8; STEP * STEP * STEP];
        for (i, b) in boxes.iter().enumerate().take(256) { for c in &b.0 { which[c.slot] = i as u8; } }
        (self.dots.iter().map(|d| which[slot(d)]).collect(), boxes.iter().map(|b| b.1.0.map(|v| v.round() as u8)).collect())
    }
}

fn repeat(out: &mut String, n: usize, dots: u8) {
    let c = (63 + dots) as char;
    if n > 3 { let _ = write!(out, "!{n}{c}"); } else { for _ in 0..n { out.push(c); } }
}

fn base64(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 4);
    for c in bytes.chunks(3) {
        let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 { out.push(if i <= c.len() { SIGNS[(v >> (18 - 6 * i) & 63) as usize] as char } else { '=' }); }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        assert_eq!(answer(b"\x1b[?62;4;22c"), Some((Some(Way::Sixel), vec![])));
        assert_eq!(answer(b"\x1b_Gi=31;OK\x1b\\\x1b[?62;c"), Some((Some(Way::Kitty), vec![])));
        assert_eq!(answer(b"\x1b_Gi=31;EINVAL\x1b\\j\x1b[?64;14;24cq"), Some((None, b"jq".to_vec())));
        assert_eq!(answer(b"\x1b[?62;4"), None);
    }

    #[test]
    fn encodings() {
        for (a, b) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg==")] { assert_eq!(base64(a.as_bytes()), b); }
        let p = Picture { w: 5, h: 7, dots: vec![[255, 0, 0]; 35] };
        assert_eq!(p.sixel(), "\x1bP0;1;0q\"1;1;5;7#0;2;100;0;0#0!5~$-#0!5@$-\x1b\\");
        let mut q = p.clone();
        q.dots[5 * 3 + 2] = [0, 0, 0];
        assert_eq!(q.differs(&p, (2, 3)), Some((2, 3, 2, 3)));
        assert_eq!(p.differs(&p, (2, 3)), None);
        assert_eq!(q.part((2, 3, 2, 3)).dots.iter().filter(|d| **d == [0, 0, 0]).count(), 1);
    }

    /// Reads sixels back: every dot is there once, in nearly its colour.
    #[test]
    fn sixels_hold_the_picture() {
        let (w, h) = (61, 47);
        let p = Picture { w, h, dots: (0..w * h).map(|i| [(i % w * 4) as u8, (i / w * 5) as u8, (i * 7 % 256) as u8]).collect() };
        let text = p.sixel();
        let body = &text.as_bytes()[text.find(";47").unwrap() + 3..text.len() - 2];
        let (mut i, mut x, mut y, mut now) = (0, 0, 0, 0);
        let (mut colors, mut back) = (std::collections::HashMap::new(), vec![None; w * (h + 6)]);
        let number = |i: &mut usize| { let mut n = 0; while body[*i].is_ascii_digit() { n = n * 10 + (body[*i] - b'0') as usize; *i += 1; } n };
        while i < body.len() {
            let c = body[i];
            i += 1;
            match c {
                b'#' => { now = number(&mut i); if body[i] == b';' { let mut v = [0; 4]; for v in &mut v { i += 1; *v = number(&mut i); } colors.insert(now, [v[1], v[2], v[3]]); } }
                b'$' => x = 0,
                b'-' => { x = 0; y += 6; }
                _ => {
                    let (n, c) = if c == b'!' { let n = number(&mut i); i += 1; (n, body[i - 1]) } else { (1, c) };
                    for _ in 0..n { for d in 0..6 { if (c - 63) >> d & 1 == 1 { assert!(back[(y + d) * w + x].replace(now).is_none()); } } x += 1; }
                }
            }
        }
        assert!(back[w * h..].iter().all(Option::is_none));
        for (d, b) in p.dots.iter().zip(&back) {
            let c = colors[&b.unwrap()];
            for i in 0..3 { assert!((d[i] as i32 - c[i] as i32 * 255 / 100).abs() < 48, "{d:?} {c:?}"); }
        }
    }
}
