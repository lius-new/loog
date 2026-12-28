//! How things move from one look to the next. Every transition is kept by the
//! control it belongs to, asks for frames only while it is under way, and jumps
//! straight to its end when motion is to be reduced.

use std::collections::HashMap;

use loog_render::{Canvas, Ease, Rect, Tween};

use crate::core::{Id, Ui};

/// Seconds a fill takes to follow the pointer.
pub const HOVER: f32 = 0.12;
/// A press, which has to be felt at once.
pub const PRESS: f32 = 0.08;
/// Marks, thumbs and what pops up next to a control.
pub const MOVE: f32 = 0.16;
/// Things that travel: panels, slides and pages.
pub const PANEL: f32 = 0.24;

/// Which of a control's transitions is meant.
pub mod channel {
    pub const HOVER: u8 = 0;
    pub const PRESS: u8 = 1;
    pub const VALUE: u8 = 2;
    pub const SHOW: u8 = 3;
    pub const X: u8 = 4;
    pub const Y: u8 = 5;
    pub const W: u8 = 6;
    pub const FOCUS: u8 = 7;
    pub const SIZE: u8 = 8;
    pub const CHANGE: u8 = 9;
    pub const SWEEP: u8 = 10;
}

#[derive(Default)]
pub(crate) struct Motions {
    tweens: HashMap<(Id, u8), (Tween, u32)>,
    /// What [`Ui::changed`] last saw, and which way it went.
    seen: HashMap<Id, (f32, f32, u32)>,
    frame: u32,
    pub(crate) moving: bool,
}

impl Motions {
    /// Where a transition is, without moving it on; 0 if there is none.
    pub(crate) fn peek(&self, id: Id, channel: u8, now: f64) -> f32 {
        self.tweens.get(&(id, channel)).map_or(0.0, |t| t.0.value(now))
    }

    pub(crate) fn begin(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        self.moving = false;
    }

    /// Forgets what was not asked for in this frame, so that it starts afresh.
    pub(crate) fn end(&mut self) {
        let frame = self.frame;
        self.tweens.retain(|_, v| v.1 == frame);
        self.seen.retain(|_, v| v.2 == frame);
    }
}

impl Ui {
    fn tween(&mut self, key: (Id, u8), from: f32, target: f32, seconds: f32) -> f32 {
        let (now, frame) = (self.time, self.motion.frame);
        let still = self.reduced_motion;
        let entry = self.motion.tweens.entry(key).or_insert((Tween::new(from), frame));
        entry.1 = frame;
        if still {
            entry.0 = Tween::new(target);
            return target;
        }
        // A frame drawn only to look at keeps everything where it is.
        if !self.ghost {
            entry.0.retarget(target, now, seconds, Ease::Out);
        }
        self.motion.moving |= entry.0.running(now);
        entry.0.value(now)
    }

    /// `target`, moved to over `seconds`. The first time it is asked for, it is
    /// there already.
    pub fn ease(&mut self, id: Id, channel: u8, target: f32, seconds: f32) -> f32 {
        self.tween((id, channel), target, target, seconds)
    }

    /// 0 to 1, at an even pace, from the first time it is asked for.
    pub fn once(&mut self, id: Id, channel: u8, seconds: f32) -> f32 {
        let (now, frame) = (self.time, self.motion.frame);
        let entry = self.motion.tweens.entry((id, channel)).or_insert((Tween::new(0.0), frame));
        entry.1 = frame;
        if !self.ghost {
            entry.0.retarget(1.0, now, seconds, Ease::Linear);
        }
        self.motion.moving |= entry.0.running(now);
        entry.0.value(now)
    }

    /// 0 to 1 as `on` comes and goes, starting from off. Nothing is kept for
    /// what is off and at rest.
    pub fn fade(&mut self, id: Id, channel: u8, on: bool, seconds: f32) -> f32 {
        let key = (id, channel);
        if !on {
            let now = self.time;
            match self.motion.tweens.get(&key) {
                None => return 0.0,
                Some(t) if t.0.target() == 0.0 && !t.0.running(now) => {
                    self.motion.tweens.remove(&key);
                    return 0.0;
                }
                _ => {}
            }
        }
        self.tween(key, 0.0, f32::from(u8::from(on)), seconds)
    }

    /// 0 to 1 since `value` last became something else, and whether it went up
    /// (1) or down (-1). The first value seen is already there.
    pub fn changed(&mut self, id: Id, value: f32, seconds: f32) -> (f32, f32) {
        let frame = self.motion.frame;
        let seen = self.motion.seen.entry(id).or_insert((value, 0.0, frame));
        seen.2 = frame;
        let key = (id, channel::CHANGE);
        if seen.0 != value {
            seen.1 = (value - seen.0).signum();
            seen.0 = value;
            self.motion.tweens.insert(key, (Tween::new(0.0), frame));
        }
        let way = seen.1;
        if !self.motion.tweens.contains_key(&key) {
            return (1.0, way);
        }
        (self.tween(key, 0.0, 1.0, seconds), way)
    }

    /// Whether a popup still has to be drawn: it is open, or on its way out.
    pub fn showing(&self, popup: Id) -> bool {
        if self.reduced_motion {
            return self.is_open(popup);
        }
        self.is_open(popup)
            || self.motion.tweens.get(&(popup, channel::SHOW)).is_some_and(|t| t.0.running(self.time) || t.0.target() != 0.0)
    }

    /// How far in a popup is, 0 to 1, taking `seconds` to come and go.
    pub fn shown(&mut self, popup: Id, seconds: f32) -> f32 {
        let open = self.is_open(popup);
        self.fade(popup, channel::SHOW, open, seconds)
    }

    /// Draws `f` as it arrives or leaves: faded by `p` and `(dx, dy)` short of
    /// its place.
    pub fn arriving(
        &mut self,
        c: &mut Canvas<'_>,
        p: f32,
        dx: f32,
        dy: f32,
        f: impl FnOnce(&mut Ui, &mut Canvas<'_>),
    ) {
        if p >= 1.0 {
            return f(self, c);
        }
        let left = 1.0 - p;
        c.opacity(p, |c| c.shifted(dx * left, dy * left, |c| f(self, c)));
    }

    /// The part of `r` a fold has opened so far, `p` of the way.
    pub fn unfolded(r: Rect, p: f32) -> Rect {
        Rect::new(r.x - 4.0, r.y, r.w + 8.0, r.h * p)
    }
}
