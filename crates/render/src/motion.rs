//! Transitions. A [`Tween`] is a value that moves towards its target over time
//! and asks for frames only while it is moving.

use crate::canvas::Canvas;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Ease {
    Linear,
    In,
    #[default]
    Out,
    InOut,
    /// Overshoots and settles.
    Back,
    Bounce,
    Elastic,
}

impl Ease {
    /// Maps progress 0..=1. `at(0) == 0` and `at(1) == 1` for every curve.
    pub fn at(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        if t == 0.0 || t == 1.0 {
            return t;
        }
        match self {
            Ease::Linear => t,
            Ease::In => t * t * t,
            Ease::Out => 1.0 - (1.0 - t).powi(3),
            Ease::InOut if t < 0.5 => 4.0 * t * t * t,
            Ease::InOut => 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0,
            Ease::Back => {
                let u = t - 1.0;
                1.0 + 2.70158 * u * u * u + 1.70158 * u * u
            }
            Ease::Bounce => {
                let (n, d) = (7.5625, 2.75);
                if t < 1.0 / d {
                    n * t * t
                } else if t < 2.0 / d {
                    let u = t - 1.5 / d;
                    n * u * u + 0.75
                } else if t < 2.5 / d {
                    let u = t - 2.25 / d;
                    n * u * u + 0.9375
                } else {
                    let u = t - 2.625 / d;
                    n * u * u + 0.984375
                }
            }
            Ease::Elastic => {
                let turn = std::f32::consts::TAU / 3.0;
                2.0f32.powf(-10.0 * t) * ((t * 10.0 - 0.75) * turn).sin() + 1.0
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Tween {
    from: f32,
    to: f32,
    start: f64,
    duration: f32,
    ease: Ease,
}

impl Tween {
    /// At rest at `value`.
    pub fn new(value: f32) -> Tween {
        Tween { from: value, to: value, ..Default::default() }
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    pub fn value(&self, now: f64) -> f32 {
        if !self.running(now) {
            return self.to;
        }
        let t = ((now - self.start) as f32 / self.duration).clamp(0.0, 1.0);
        self.from + (self.to - self.from) * self.ease.at(t)
    }

    pub fn running(&self, now: f64) -> bool {
        self.from != self.to && now - self.start < f64::from(self.duration)
    }

    /// Heads for `target`, starting from wherever the value is now.
    pub fn retarget(&mut self, target: f32, now: f64, seconds: f32, ease: Ease) {
        if target != self.to {
            *self = Tween { from: self.value(now), to: target, start: now, duration: seconds, ease };
        }
    }

    /// The draw-time form: retargets, returns the current value and requests
    /// another frame while still moving.
    pub fn follow(
        &mut self,
        canvas: &mut Canvas<'_>,
        now: f64,
        target: f32,
        seconds: f32,
        ease: Ease,
    ) -> f32 {
        self.retarget(target, now, seconds, ease);
        if self.running(now) {
            canvas.animate();
        }
        self.value(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_curve_starts_and_ends_in_place() {
        for e in [Ease::Linear, Ease::In, Ease::Out, Ease::InOut, Ease::Back, Ease::Bounce, Ease::Elastic] {
            assert_eq!((e.at(0.0), e.at(1.0)), (0.0, 1.0), "{e:?}");
        }
    }

    #[test]
    fn a_tween_arrives_and_rests() {
        let mut t = Tween::new(0.0);
        t.retarget(10.0, 1.0, 0.5, Ease::Linear);
        assert_eq!(t.value(1.25), 5.0);
        assert!(t.running(1.25));
        assert_eq!(t.value(2.0), 10.0);
        assert!(!t.running(2.0));
    }
}
