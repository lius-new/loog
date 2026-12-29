//! How the text's caret is painted over time: it glides to where it was sent
//! and blinks while it rests. Editing and input methods use where it is, not
//! where it shows.

use crate::domain::identity::PaneId;
use loog_render::Canvas;
use std::time::Duration;

/// Seconds a caret takes to get where it was sent.
const GLIDE: f64 = 0.08;
/// Seconds a blinking caret stays shown, and then hidden.
const BLINK: f64 = 0.5;

/// What a caret is in. In another pane, another document or after an edit it
/// is placed at once, so that typing never leaves it behind the text.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Within {
    pub(crate) pane: PaneId,
    pub(crate) text: usize,
    pub(crate) version: u64,
}

struct Placed {
    within: Within,
    from: (f32, f32),
    to: (f32, f32),
    since: f64,
}

/// The one caret that has the keys. Set `now` and what it may do before drawing.
#[derive(Default)]
pub(crate) struct CaretMotion {
    pub(crate) now: f64,
    pub(crate) glides: bool,
    pub(crate) blinks: bool,
    placed: Option<Placed>,
}

impl CaretMotion {
    /// Forgets the caret, so that the next one is placed at once.
    pub(crate) fn lose(&mut self) {
        self.placed = None;
    }

    /// Where to paint the caret that is at `to` in the text's own space, and
    /// whether it shows in this frame. Asks for the frames that change that.
    pub(crate) fn place(&mut self, canvas: &mut Canvas<'_>, within: Within, to: (f32, f32)) -> ((f32, f32), bool) {
        let now = self.now;
        // Scrolling leaves rounding behind that is not a move.
        let moved = |from: (f32, f32)| (from.0 - to.0).abs() > 0.5 || (from.1 - to.1).abs() > 0.5;
        match &mut self.placed {
            Some(placed) if placed.within == within => {
                if moved(placed.to) {
                    // From where it shows now: moves never queue up.
                    placed.from = if self.glides { shown(placed, now) } else { to };
                    placed.to = to;
                    placed.since = now;
                }
            }
            _ => self.placed = Some(Placed { within, from: to, to, since: now }),
        }
        let Some(placed) = &self.placed else { return (to, true) };
        let age = (now - placed.since).max(0.0);
        if moved(placed.from) && age < GLIDE {
            canvas.animate();
            return (shown(placed, now), true);
        }
        if !self.blinks {
            return (to, true);
        }
        let turns = (age / BLINK).floor();
        canvas.animate_every(Duration::from_secs_f64(((turns + 1.0) * BLINK - age).max(0.001)));
        (to, turns as u64 % 2 == 0)
    }
}

fn shown(placed: &Placed, now: f64) -> (f32, f32) {
    let p = ease(((now - placed.since) / GLIDE).clamp(0.0, 1.0) as f32);
    let along = |from: f32, to: f32| from + (to - from) * p;
    (along(placed.from.0, placed.to.0), along(placed.from.1, placed.to.1))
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
