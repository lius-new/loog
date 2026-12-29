//! How the text's caret is painted over time: it travels to where it was sent
//! and blinks while it rests. Editing and input methods use where it is, not
//! where it shows.
//!
//! Places here are in the text's own space, which scrolling does not change.

use crate::domain::identity::PaneId;
use crate::features::settings::rules::{CaretBlink, CaretMotionStyle};
use loog_render::{Canvas, Color, Paint, Rect};
use std::time::Duration;

/// Seconds a caret takes to get where it was sent.
const GLIDE: f64 = 0.08;
/// Seconds a blinking caret stays shown, and then hidden; a breathing one takes
/// as long to fade out and again to come back.
const BLINK: f64 = 0.5;
/// Seconds a caret that lands stays flattened, and the ring round it lasts.
const SQUASH: f64 = 0.12;
const RING: f64 = 0.4;

/// What a caret is in. In another pane, another document or after an edit it
/// is placed at once, so that typing never leaves it behind the text.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Within {
    pub(crate) pane: PaneId,
    pub(crate) text: usize,
    pub(crate) version: u64,
}

/// What the caret may do, as the settings and the pointer have it.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct Manner {
    pub(crate) moves: bool,
    pub(crate) style: CaretMotionStyle,
    pub(crate) squash: bool,
    pub(crate) ring: bool,
    pub(crate) blinks: bool,
    pub(crate) blink: CaretBlink,
}

struct Placed {
    within: Within,
    from: (f32, f32),
    to: (f32, f32),
    since: f64,
    /// Whether it was sent far, which is what the showier manners are for.
    far: bool,
}

/// The one caret that has the keys. Set `now` and `manner` before drawing.
#[derive(Default)]
pub(crate) struct CaretMotion {
    pub(crate) now: f64,
    pub(crate) manner: Manner,
    placed: Option<Placed>,
}

/// What to paint of the caret in this frame.
pub(crate) struct Shown {
    pub(crate) caret: Rect,
    /// The outline of what is drawn out behind it.
    trail: Option<Vec<(f32, f32)>>,
    /// The ring of a landing: its middle, radius and strength.
    ring: Option<(f32, f32, f32, f32)>,
    /// How strongly the caret shows, 0 to 1.
    alpha: f32,
}

impl Shown {
    fn still(caret: Rect) -> Self {
        Self { caret, trail: None, ring: None, alpha: 1.0 }
    }

    pub(crate) fn visible(&self) -> bool {
        self.alpha > 0.0
    }

    /// Paints it in `color`, moved by `left` and `top` from the text's space.
    pub(crate) fn paint(&self, canvas: &mut Canvas<'_>, left: f32, top: f32, color: Color) {
        if let Some(points) = &self.trail {
            let points: Vec<_> = points.iter().map(|&(x, y)| (left + x, top + y)).collect();
            canvas.polygon(&points, &Paint::Solid(color.fade(0.55)));
        }
        if let Some((x, y, radius, strength)) = self.ring {
            let at = Rect::new(left + x - radius, top + y - radius, radius * 2.0, radius * 2.0);
            canvas.outline(at, radius, 1.5, color.fade(0.12 * strength), color.fade(0.8 * strength));
        }
        if self.alpha > 0.0 {
            let caret = Rect::new(left + self.caret.x, top + self.caret.y, self.caret.w, self.caret.h);
            canvas.fill(caret, color.fade(self.alpha));
        }
    }
}

impl CaretMotion {
    /// Forgets the caret, so that the next one is placed at once.
    pub(crate) fn lose(&mut self) {
        self.placed = None;
    }

    /// How the caret that is at `at` shows in this frame. Asks for the frames
    /// that change that.
    pub(crate) fn place(&mut self, canvas: &mut Canvas<'_>, within: Within, at: Rect) -> Shown {
        let (now, manner) = (self.now, self.manner);
        let to = (at.x, at.y);
        // Far enough that the eye could lose it.
        let far = |from: (f32, f32)| (from.0 - to.0).abs() > at.h * 4.0 || (from.1 - to.1).abs() > at.h * 3.0;
        // Scrolling leaves rounding behind that is not a move.
        let moved = |from: (f32, f32)| (from.0 - to.0).abs() > 0.5 || (from.1 - to.1).abs() > 0.5;
        match &mut self.placed {
            Some(placed) if placed.within == within => {
                if moved(placed.to) {
                    let far = far(placed.to);
                    // From where it shows now: moves never queue up.
                    placed.from = if manner.moves { travelled(placed, manner.style, now) } else { to };
                    placed.to = to;
                    placed.since = now;
                    placed.far = far;
                }
            }
            _ => {
                // Coming from another document is a jump there, though nothing
                // travels; an edit is not.
                let jumped = self.placed.as_ref().is_some_and(|last| last.within.pane == within.pane && last.within.text != within.text);
                self.placed = Some(Placed { within, from: to, to, since: now, far: jumped });
            }
        }
        let Some(placed) = &self.placed else { return Shown::still(at) };
        let age = (now - placed.since).max(0.0);
        let travels = moved(placed.from);
        let taken = if travels { duration(placed, manner.style) } else { 0.0 };
        let squash = manner.moves && manner.squash && travels && placed.far;
        let mut shown = Shown::still(at);

        if manner.ring && placed.far && age >= taken && age < taken + RING {
            let p = ((age - taken) / RING) as f32;
            shown.ring = Some((at.x + at.w * 0.5, at.y + at.h * 0.5, 4.0 + 18.0 * p, 1.0 - p));
            canvas.animate();
        }
        if age < taken {
            canvas.animate();
            let (x, y) = travelled(placed, manner.style, now);
            shown.caret = Rect::new(x, y, at.w, at.h);
            if manner.style == CaretMotionStyle::Trail && placed.far {
                // The head is there early; the tail leaves late and catches up.
                let p = (age / taken) as f32;
                let tail = between(placed.from, placed.to, p * p * p);
                shown.trail = Some(hull(shown.caret, Rect::new(tail.0, tail.1, at.w, at.h)));
            } else if squash {
                // Drawn out the way it goes, most in the middle of the flight.
                let speed = (std::f64::consts::PI * age / taken).sin() as f32;
                let across = (placed.to.0 - placed.from.0).abs() > (placed.to.1 - placed.from.1).abs();
                let (wide, high) = if across { (1.0 + 4.0 * speed, 1.0 - 0.3 * speed) } else { (1.0 - 0.3 * speed, 1.0 + 0.35 * speed) };
                shown.caret = shaped(shown.caret, at.w * wide, at.h * high);
            }
            return shown;
        }
        if squash && age < taken + SQUASH {
            // Flattened on landing, its foot staying where it is.
            let press = (std::f64::consts::PI * (age - taken) / SQUASH).sin() as f32;
            canvas.animate();
            shown.caret = shaped(at, at.w * (1.0 + 2.5 * press), at.h * (1.0 - 0.35 * press));
            return shown;
        }
        if !manner.blinks {
            return shown;
        }
        // The blink is counted from when it was sent.
        let rest = age;
        match manner.blink {
            CaretBlink::Off => {}
            CaretBlink::Blink => {
                let turns = (rest / BLINK).floor();
                if shown.ring.is_none() {
                    canvas.animate_every(Duration::from_secs_f64(((turns + 1.0) * BLINK - rest).max(0.001)));
                }
                shown.alpha = if turns as u64 % 2 == 0 { 1.0 } else { 0.0 };
            }
            CaretBlink::Breathe => {
                // Full for half a turn, then out and back.
                let turn = (rest / BLINK - 0.5).max(0.0);
                shown.alpha = (0.5 + 0.5 * (std::f64::consts::PI * turn).cos()) as f32;
                canvas.animate_every(Duration::from_millis(40));
            }
        }
        shown
    }
}

/// How long the way takes in a manner.
fn duration(placed: &Placed, style: CaretMotionStyle) -> f64 {
    match style {
        // Short moves stay quick in every manner.
        _ if !placed.far => GLIDE,
        CaretMotionStyle::Glide => GLIDE,
        CaretMotionStyle::Trail => 0.18,
        CaretMotionStyle::Spring => 0.26,
        CaretMotionStyle::Arc => 0.3,
    }
}

/// Where the caret is on its way at `now`.
fn travelled(placed: &Placed, style: CaretMotionStyle, now: f64) -> (f32, f32) {
    let p = ((now - placed.since) / duration(placed, style)).clamp(0.0, 1.0) as f32;
    let (from, to) = (placed.from, placed.to);
    match style {
        _ if !placed.far || p >= 1.0 => between(from, to, ease(p)),
        CaretMotionStyle::Glide => between(from, to, ease(p)),
        CaretMotionStyle::Trail => between(from, to, 1.0 - (1.0 - p).powi(3)),
        CaretMotionStyle::Spring => {
            // Past the place and back, never by more than a few letters.
            let back = p - 1.0;
            let along = 1.0 + 2.70158 * back.powi(3) + 1.70158 * back.powi(2);
            let (x, y) = between(from, to, along.min(1.0));
            let past = |from: f32, to: f32| ((to - from) * (along - 1.0).max(0.0)).clamp(-24.0, 24.0);
            (x + past(from.0, to.0), y + past(from.1, to.1))
        }
        CaretMotionStyle::Arc => {
            let eased = p * p * (3.0 - 2.0 * p);
            let (x, y) = between(from, to, eased);
            let far = (to.0 - from.0).hypot(to.1 - from.1);
            (x, y - (8.0 + far * 0.25).min(48.0) * 4.0 * eased * (1.0 - eased))
        }
    }
}

fn between(from: (f32, f32), to: (f32, f32), p: f32) -> (f32, f32) {
    (from.0 + (to.0 - from.0) * p, from.1 + (to.1 - from.1) * p)
}

/// `r` at another size, its foot and middle kept.
fn shaped(r: Rect, width: f32, height: f32) -> Rect {
    Rect::new(r.x + (r.w - width) * 0.5, r.y + r.h - height, width, height)
}

/// The outline around two boxes.
fn hull(a: Rect, b: Rect) -> Vec<(f32, f32)> {
    let mut points: Vec<(f32, f32)> = [a, b]
        .iter()
        .flat_map(|r| [(r.x, r.y), (r.x + r.w, r.y), (r.x + r.w, r.y + r.h), (r.x, r.y + r.h)])
        .collect();
    points.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let turns = |o: (f32, f32), a: (f32, f32), b: (f32, f32)| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let half = |points: &mut dyn Iterator<Item = (f32, f32)>| {
        let mut out: Vec<(f32, f32)> = Vec::new();
        for p in points {
            while out.len() >= 2 && turns(out[out.len() - 2], out[out.len() - 1], p) <= 0.0 {
                out.pop();
            }
            out.push(p);
        }
        out.pop();
        out
    };
    let mut outline = half(&mut points.iter().copied());
    outline.extend(half(&mut points.iter().rev().copied()));
    outline
}

/// The default CSS curve, `cubic-bezier(0.25, 0.1, 0.25, 1)`, which other
/// editors glide their caret with.
fn ease(progress: f32) -> f32 {
    if progress <= 0.0 || progress >= 1.0 {
        return progress.clamp(0.0, 1.0);
    }
    let bezier = |t: f32, a: f32, b: f32| {
        let rest = 1.0 - t;
        3.0 * rest * rest * t * a + 3.0 * rest * t * t * b + t * t * t
    };
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..16 {
        let t = (low + high) / 2.0;
        if bezier(t, 0.25, 0.25) < progress {
            low = t;
        } else {
            high = t;
        }
    }
    bezier((low + high) / 2.0, 0.1, 1.0)
}
