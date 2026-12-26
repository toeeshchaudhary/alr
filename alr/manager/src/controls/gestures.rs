//! Android's edge swipes: in from the left or right edge is back, up from the bottom edge is home.
//!
//! The app gets the touch first and loses it once the finger has clearly set off as a swipe, so taps and
//! scrolling at the edges still work. As on a phone, an app can keep parts of the side edges for itself, and in a
//! full-screen app the first swipe only says how it works.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge { Left, Right, Bottom }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The app's touch, as it came.
    App,
    /// A swipe begins: take the touch away from the app.
    Take,
    /// Part of a swipe; the app sees nothing of it.
    Ours,
    Back,
    Home,
    /// The first swipe in a full-screen app.
    Again,
}

/// What the app asked for (Navigation.java): whether it is full screen, and the places it keeps.
#[derive(Default, Debug, PartialEq)]
pub struct Rules { pub full: bool, pub keep: Vec<[f32; 4]> }

impl Rules {
    pub fn parse(text: &str) -> Rules {
        let mut lines = text.lines();
        Rules {
            full: lines.next() == Some("full"),
            keep: lines.filter_map(|l| {
                let n: Vec<f32> = l.split(' ').filter_map(|v| v.parse().ok()).collect();
                n.try_into().ok()
            }).collect(),
        }
    }
}

/// Fractions of the picture's shorter side; on a phone it is about 400 dp wide.
const SIDE: f32 = 0.05;
const BOTTOM: f32 = 0.06;
const SLOP: f32 = 0.02;
const BACK_AT: f32 = 0.09;
const HOME_AT: f32 = 0.16;
/// The second swipe in a full-screen app has to come within this time.
const AGAIN: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Gestures {
    pub on: bool,
    /// Where the touch began, and whether the swipe is ours by now.
    from: Option<(Edge, f32, f32, bool)>,
    full: bool,
    armed: Option<Instant>,
    /// For drawing: the edge, how far along it, and 1.0 where letting go does it.
    pub hint: Option<(Edge, f32, f32)>,
}

impl Gestures {
    /// A touch record (0 down, 1 up, 2 move, 3 cancel) at a place in a picture of `size`. `rules` is only asked
    /// for when a touch begins at an edge.
    pub fn step(&mut self, action: u8, (x, y): (f32, f32), size: (f32, f32), now: Instant, rules: impl FnOnce() -> Rules) -> Step {
        let short = size.0.min(size.1);
        match action {
            0 => {
                (self.from, self.hint) = (None, None);
                if !self.on { return Step::App; }
                let edge = if y >= size.1 - BOTTOM * short { Edge::Bottom } else if x < SIDE * short { Edge::Left }
                    else if x >= size.0 - SIDE * short { Edge::Right } else { return Step::App };
                let rules = rules();
                self.full = rules.full;
                // Only the sides can be kept, and a full-screen app gets the first swipe anyway.
                let kept = edge != Edge::Bottom && !rules.full
                    && rules.keep.iter().any(|r| x >= r[0] && y >= r[1] && x < r[2] && y < r[3]);
                if !kept { self.from = Some((edge, x, y, false)); }
                Step::App
            }
            2 => {
                let Some((edge, fx, fy, ours)) = self.from else { return Step::App };
                let (dx, dy) = (x - fx, y - fy);
                let (inward, across) = match edge { Edge::Left => (dx, dy), Edge::Right => (-dx, dy), Edge::Bottom => (-dy, dx) };
                if !ours {
                    if across.abs() > SLOP * short && across.abs() >= inward { self.from = None; return Step::App; }
                    if inward <= SLOP * short { return Step::App; }
                    if self.full && !self.armed.is_some_and(|t| now.duration_since(t) < AGAIN) {
                        // The app keeps this one.
                        self.armed = Some(now);
                        self.from = None;
                        return Step::Again;
                    }
                }
                self.from = Some((edge, fx, fy, true));
                let (need, along) = match edge { Edge::Bottom => (HOME_AT, fx / size.0), _ => (BACK_AT, fy / size.1) };
                self.hint = Some((edge, along, (inward / (need * short)).clamp(0.0, 1.0)));
                if ours { Step::Ours } else { Step::Take }
            }
            _ => {
                let hint = self.hint.take();
                let Some((edge, _, _, true)) = self.from.take() else { return Step::App };
                match hint {
                    Some((_, _, far)) if action == 1 && far >= 1.0 => {
                        self.armed = None;
                        if edge == Edge::Bottom { Step::Home } else { Step::Back }
                    }
                    _ => Step::Ours,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f32, f32) = (720.0, 1600.0);

    fn swipe(g: &mut Gestures, rules: &str, path: &[(f32, f32)], end: u8) -> Vec<Step> {
        let t = Instant::now();
        let mut out = vec![g.step(0, path[0], SIZE, t, || Rules::parse(rules))];
        out.extend(path[1..].iter().map(|p| g.step(2, *p, SIZE, t, || panic!("asked again"))));
        out.push(g.step(end, *path.last().unwrap(), SIZE, t, || panic!("asked again")));
        out
    }

    #[test]
    fn swipes_from_the_edges_go_back_and_home() {
        let mut g = Gestures { on: true, ..Default::default() };
        assert_eq!(swipe(&mut g, "", &[(3.0, 800.0), (30.0, 802.0), (200.0, 810.0)], 1), [Step::App, Step::Take, Step::Ours, Step::Back]);
        assert_eq!(swipe(&mut g, "", &[(718.0, 800.0), (690.0, 802.0), (500.0, 810.0)], 1), [Step::App, Step::Take, Step::Ours, Step::Back]);
        assert_eq!(swipe(&mut g, "", &[(360.0, 1590.0), (362.0, 1560.0), (360.0, 1300.0)], 1), [Step::App, Step::Take, Step::Ours, Step::Home]);
        assert_eq!(g.hint, None);
    }

    #[test]
    fn the_rest_stays_with_the_app() {
        let mut g = Gestures { on: true, ..Default::default() };
        let app = |s: Vec<Step>| s.iter().all(|s| *s == Step::App);
        assert!(app(swipe(&mut g, "", &[(360.0, 800.0), (600.0, 800.0)], 1)), "from the middle");
        assert!(app(swipe(&mut g, "", &[(10.0, 800.0), (14.0, 801.0)], 1)), "a tap at the edge");
        assert!(app(swipe(&mut g, "", &[(10.0, 800.0), (14.0, 700.0), (300.0, 600.0)], 1)), "scrolling along the edge");
        assert!(app(swipe(&mut g, "\n0 700 100 900", &[(10.0, 800.0), (300.0, 800.0)], 1)), "a place the app keeps");
        assert!(!app(swipe(&mut g, "\n0 700 100 900", &[(10.0, 950.0), (300.0, 950.0)], 1)), "beside that place");
        g.on = false;
        assert!(app(swipe(&mut g, "", &[(10.0, 800.0), (300.0, 800.0)], 1)), "switched off");
    }

    #[test]
    fn a_swipe_can_be_taken_back() {
        let mut g = Gestures { on: true, ..Default::default() };
        assert_eq!(swipe(&mut g, "", &[(3.0, 800.0), (200.0, 800.0), (20.0, 800.0)], 1), [Step::App, Step::Take, Step::Ours, Step::Ours]);
        assert_eq!(swipe(&mut g, "", &[(3.0, 800.0), (200.0, 800.0)], 3), [Step::App, Step::Take, Step::Ours]);
    }

    #[test]
    fn full_screen_takes_two_swipes() {
        let mut g = Gestures { on: true, ..Default::default() };
        let path = [(3.0, 800.0), (100.0, 800.0), (200.0, 800.0)];
        assert_eq!(swipe(&mut g, "full\n", &path, 1), [Step::App, Step::Again, Step::App, Step::App]);
        assert_eq!(swipe(&mut g, "full\n", &path, 1), [Step::App, Step::Take, Step::Ours, Step::Back]);
        assert_eq!(swipe(&mut g, "full\n", &path, 1)[1], Step::Again, "and two again for the next");
    }
}
