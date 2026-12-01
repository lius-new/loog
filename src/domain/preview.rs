//! Immutable state shared between a preview session and its editor view.
use std::sync::Arc;

pub(crate) const MAX_EDGE: u32 = 2048;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Viewport {
    pub width: u32,
    pub height: u32,
}

impl Viewport {
    pub(crate) fn byte_len(self) -> Option<usize> {
        ((1..=MAX_EDGE).contains(&self.width) && (1..=MAX_EDGE).contains(&self.height))
            .then(|| self.width as usize * self.height as usize * 4)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Owner {
    pub id: String,
    pub digest: String,
}

#[derive(Clone)]
pub(crate) struct Frame {
    pub viewport: Viewport,
    pub bgra: Arc<[u8]>,
}

#[derive(Clone, Debug)]
pub(crate) enum Event {
    Resize(Viewport),
    Pointer {
        x: f32,
        y: f32,
        button: Option<&'static str>,
        phase: &'static str,
    },
    Wheel {
        x: f32,
        y: f32,
    },
    Key {
        key: String,
        ctrl: bool,
        shift: bool,
        alt: bool,
        meta: bool,
    },
}
