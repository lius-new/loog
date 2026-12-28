//! Rows, columns and scrolling.

use loog_render::Rect;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Size {
    /// This many points.
    Fixed(f32),
    /// A share, by weight, of what the fixed ones leave.
    Flex(f32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Axis {
    Row,
    Column,
}

/// Places items one after another along `axis`, `gap` apart, filling `area`
/// across.
pub fn flex(area: Rect, axis: Axis, gap: f32, items: &[Size]) -> Vec<Rect> {
    let along = if axis == Axis::Row { area.w } else { area.h };
    let (mut fixed, mut weights) = (gap * items.len().saturating_sub(1) as f32, 0.0);
    for item in items {
        match *item {
            Size::Fixed(v) => fixed += v,
            Size::Flex(w) => weights += w,
        }
    }
    let spare = (along - fixed).max(0.0);
    let mut at = 0.0;
    items
        .iter()
        .map(|item| {
            let length = match *item {
                Size::Fixed(v) => v,
                Size::Flex(w) => spare * w / weights,
            };
            let r = match axis {
                Axis::Row => Rect::new(area.x + at, area.y, length, area.h),
                Axis::Column => Rect::new(area.x, area.y + at, area.w, length),
            };
            at += length + gap;
            r
        })
        .collect()
}

/// Places items of their own sizes left to right, starting a new line when the
/// next does not fit. A line is as tall as its tallest item.
pub struct Flow {
    area: Rect,
    gap: f32,
    x: f32,
    y: f32,
    line: f32,
}

impl Flow {
    pub fn new(area: Rect, gap: f32) -> Flow {
        Flow { area, gap, x: 0.0, y: 0.0, line: 0.0 }
    }

    /// Where the next item of `w` by `h` goes.
    pub fn take(&mut self, w: f32, h: f32) -> Rect {
        if self.x > 0.0 && self.x + w > self.area.w {
            self.next_line(self.gap);
        }
        let r = Rect::new(self.area.x + self.x, self.area.y + self.y, w, h);
        self.x += w + self.gap;
        self.line = self.line.max(h);
        r
    }

    /// Starts a new line, `gap` below the one there is.
    pub fn next_line(&mut self, gap: f32) {
        if self.line > 0.0 {
            self.y += self.line + gap;
        }
        (self.x, self.line) = (0.0, 0.0);
    }

    /// How far down the content reaches.
    pub fn height(&self) -> f32 {
        self.y + self.line
    }
}

/// How far a view has moved down content taller than itself.
#[derive(Clone, Copy, Default, Debug)]
pub struct Scroll {
    pub offset: f32,
}

impl Scroll {
    /// Returns `true` if the view moved.
    pub fn by(&mut self, delta: f32, content: f32, view: f32) -> bool {
        let old = self.offset;
        self.offset = (old + delta).clamp(0.0, (content - view).max(0.0));
        self.offset != old
    }

    /// Moves as little as it takes to show `from..to`.
    pub fn reveal(&mut self, from: f32, to: f32, content: f32, view: f32) -> bool {
        let delta = if from < self.offset {
            from - self.offset
        } else {
            (to - self.offset - view).max(0.0).min(from - self.offset)
        };
        self.by(delta, content, view)
    }

    /// The rows of height `row` that show, out of `count`.
    pub fn visible(&self, row: f32, view: f32, count: usize) -> std::ops::Range<usize> {
        let first = (self.offset / row) as usize;
        let last = ((self.offset + view) / row).ceil() as usize;
        first.min(count)..last.min(count)
    }

    /// The scrollbar thumb inside `track`, or `None` if everything fits.
    pub fn thumb(&self, track: Rect, content: f32) -> Option<Rect> {
        if content <= track.h {
            return None;
        }
        let h = (track.h * track.h / content).max(24.0);
        let y = track.y + (track.h - h) * self.offset / (content - track.h);
        Some(Rect::new(track.x, y, track.w, h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goal_a05_flex_shares_what_is_left() {
        let area = Rect::new(10.0, 0.0, 320.0, 40.0);
        let items = [Size::Fixed(100.0), Size::Flex(1.0), Size::Flex(3.0)];
        let r = flex(area, Axis::Row, 10.0, &items);
        assert_eq!((r[0].x, r[0].w, r[1].x, r[1].w, r[2].w), (10.0, 100.0, 120.0, 50.0, 150.0));
        assert_eq!(r[2].x + r[2].w, area.x + area.w);
        let c = flex(area, Axis::Column, 0.0, &[Size::Flex(1.0), Size::Flex(1.0)]);
        assert_eq!((c[1].y, c[1].h, c[1].w), (20.0, 20.0, 320.0));
    }

    #[test]
    fn goal_a05_flow_wraps_and_lines_take_their_tallest() {
        let mut flow = Flow::new(Rect::new(10.0, 20.0, 100.0, 500.0), 10.0);
        let a = flow.take(60.0, 20.0);
        let b = flow.take(30.0, 40.0);
        let c = flow.take(30.0, 20.0);
        assert_eq!((a.x, a.y, b.x, b.y), (10.0, 20.0, 80.0, 20.0));
        assert_eq!((c.x, c.y), (10.0, 70.0), "below the taller one");
        assert_eq!(flow.height(), 70.0);
        flow.next_line(5.0);
        assert_eq!(flow.take(200.0, 10.0).y, 95.0, "too wide for any line still gets one");
    }

    #[test]
    fn scrolling_clamps_reveals_and_virtualises() {
        let mut s = Scroll::default();
        assert!(!s.by(-5.0, 1000.0, 100.0));
        assert!(s.by(5000.0, 1000.0, 100.0));
        assert_eq!(s.offset, 900.0);
        s.reveal(100.0, 120.0, 1000.0, 100.0);
        assert_eq!(s.offset, 100.0);
        s.reveal(250.0, 270.0, 1000.0, 100.0);
        assert_eq!(s.offset, 170.0);
        assert_eq!(s.visible(20.0, 100.0, 50), 8..14);
        let thumb = s.thumb(Rect::new(0.0, 0.0, 4.0, 100.0), 1000.0).unwrap();
        assert!(thumb.y > 0.0 && thumb.y + thumb.h < 100.0);
        assert!(s.thumb(Rect::new(0.0, 0.0, 4.0, 100.0), 80.0).is_none());
    }
}
