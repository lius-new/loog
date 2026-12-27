//! Outlines built from lines and curves, flattened to points as they are built.

/// One or more runs of connected points.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Path {
    pub parts: Vec<Vec<(f32, f32)>>,
}

/// Straight pieces per curve.
const STEPS: usize = 12;

impl Path {
    pub fn new() -> Path {
        Path::default()
    }

    pub fn move_to(mut self, x: f32, y: f32) -> Path {
        self.parts.push(vec![(x, y)]);
        self
    }

    fn end(&self) -> (f32, f32) {
        self.parts.last().and_then(|p| p.last()).copied().unwrap_or_default()
    }

    pub fn line_to(mut self, x: f32, y: f32) -> Path {
        match self.parts.last_mut() {
            Some(part) => part.push((x, y)),
            None => self.parts.push(vec![(x, y)]),
        }
        self
    }

    pub fn quad_to(self, cx: f32, cy: f32, x: f32, y: f32) -> Path {
        let (x0, y0) = self.end();
        let third = |a: f32, b: f32| a + (b - a) * 2.0 / 3.0;
        self.cubic_to((third(x0, cx), third(y0, cy)), (third(x, cx), third(y, cy)), (x, y))
    }

    pub fn cubic_to(mut self, a: (f32, f32), b: (f32, f32), to: (f32, f32)) -> Path {
        let from = self.end();
        for i in 1..=STEPS {
            let t = i as f32 / STEPS as f32;
            let u = 1.0 - t;
            let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let x = k[0] * from.0 + k[1] * a.0 + k[2] * b.0 + k[3] * to.0;
            let y = k[0] * from.1 + k[1] * a.1 + k[2] * b.1 + k[3] * to.1;
            self = self.line_to(x, y);
        }
        self
    }

    /// Part of a circle, from angle `from` to `to` in degrees, clockwise from
    /// three o'clock. Starts a new run.
    pub fn arc(mut self, cx: f32, cy: f32, r: f32, from: f32, to: f32) -> Path {
        let steps = (((to - from).abs() / 15.0).ceil() as usize).max(1);
        let at = |i: usize| {
            let a = (from + (to - from) * i as f32 / steps as f32).to_radians();
            (cx + r * a.cos(), cy + r * a.sin())
        };
        self.parts.push((0..=steps).map(at).collect());
        self
    }

    pub fn circle(self, cx: f32, cy: f32, r: f32) -> Path {
        self.arc(cx, cy, r, 0.0, 360.0)
    }

    pub fn close(mut self) -> Path {
        if let Some(part) = self.parts.last_mut() {
            if let Some(&first) = part.first() {
                part.push(first);
            }
        }
        self
    }

    /// Scaled by `s`, then moved by `(x, y)`.
    pub fn placed(&self, x: f32, y: f32, s: f32) -> Path {
        let map = |p: &(f32, f32)| (x + p.0 * s, y + p.1 * s);
        Path { parts: self.parts.iter().map(|part| part.iter().map(map).collect()).collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goal_a04_curves_and_arcs_flatten() {
        let p = Path::new().move_to(0.0, 0.0).quad_to(10.0, 0.0, 10.0, 10.0).close();
        assert_eq!(p.parts[0].len(), STEPS + 2);
        assert_eq!(p.parts[0][STEPS], (10.0, 10.0));
        assert_eq!(p.parts[0][STEPS + 1], (0.0, 0.0));
        let c = Path::new().circle(5.0, 5.0, 5.0);
        assert!(c.parts[0].iter().all(|&(x, y)| ((x - 5.0).hypot(y - 5.0) - 5.0).abs() < 1e-3));
        assert_eq!(c.placed(1.0, 2.0, 2.0).parts[0][0], (21.0, 12.0));
    }
}
