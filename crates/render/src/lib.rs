//! A small 2D GPU renderer and window host built around one rule: do no work
//! that does not change a pixel.
//!
//! * One 32-byte instance per primitive, one scene pipeline, one atlas.
//! * A frame is rebuilt only when an event or timer asks for it.
//! * The rebuilt frame is diffed per screen tile; only changed tiles are
//!   redrawn and presented. If nothing changed, the GPU is not touched.
//! * Off-screen layers, blur and backdrops cost nothing until they are used.

pub mod access;
pub mod access_text;
pub mod atlas;
pub mod canvas;
pub mod damage;
pub mod edit;
pub mod engine;
pub mod image;
pub mod input;
pub mod line;
pub mod motion;
pub mod path;
pub mod platform;
mod preferences;
pub mod desktop;
pub mod scene;
pub mod style;
pub mod text;
pub mod vector;

pub use access::{to_json, AccessNode, AccessText, Action, Role};
pub use preferences::{Contrast, Preferences};
pub use atlas::{ColorGlyph, Font, GlyphMetrics, Rasterizer};
pub use canvas::Canvas;
pub use edit::TextEdit;
pub use engine::{Command, Engine, FrameInfo, Plan, Stats};
pub use image::Image;
pub use input::{Button, Event, Key, Modifiers, RawKey, Waker};
pub use line::Line;
pub use motion::{Ease, Tween};
pub use path::Path;
pub use vector::Svg;
pub use text::Align;
pub use style::{
    BackdropStyle, Blend, Color, Cursor, EdgeFade, Filter, Fit, ImageStyle, LayerStyle, Paint, Pattern, Rect,
    Shadow, Stops, Transform, Wave,
};

use std::time::Duration;

/// What an application implements. The same code runs on every backend.
pub trait App {
    /// Called once, before the first frame. Keep the waker to hand to threads
    /// whose results should show up without polling.
    fn start(&mut self, _waker: Waker) {}

    /// A key went down or up, before anything else is made of it. Returns
    /// `true` if something visible changed.
    fn raw_key(&mut self, _key: RawKey) -> bool {
        false
    }

    /// The window lost the keyboard: keys held now will not be seen released.
    fn keys_lost(&mut self) -> bool {
        false
    }

    /// The text an input method is composing and has not committed yet, to be
    /// shown where the caret is; empty when composing ends. `caret` counts
    /// characters. Returns `true` if something visible changed.
    fn compose(&mut self, _text: &str, _caret: usize) -> bool {
        false
    }

    /// Whether one of the clipboard's key combinations is bound to something
    /// else where the keys are now. It then arrives as [`Event::Key`], and
    /// nothing is copied or pasted.
    fn claims_chord(&mut self, _key: Key, _mods: Modifiers) -> bool {
        false
    }

    /// The user asked to copy (Ctrl+C), or with `cut` to cut (Ctrl+X). Return
    /// what goes on the clipboard, having removed it if cutting. With `None`
    /// the key press arrives as [`Event::Key`] instead.
    fn copy(&mut self, _cut: bool) -> Option<String> {
        None
    }

    /// The user pasted `text`, whose lines end with `\n`. Returns `true` if
    /// something visible changed.
    fn paste(&mut self, _text: &str) -> bool {
        false
    }

    /// The clipboard's text, asked for with [`desktop::Request::ReadClipboard`]; lines
    /// end with `\n`, and it is empty when there is none. Returns `true` if something
    /// visible changed.
    fn clipboard_read(&mut self, _text: &str) -> bool {
        false
    }

    /// The files chosen in a dialog asked for with this tag; none if it was
    /// cancelled. Returns `true` if something visible changed.
    fn files(&mut self, _tag: u32, _files: Vec<desktop::File>) -> bool {
        false
    }

    /// The end of a save asked for with this tag: the name it got, or `None` if
    /// cancelled or it could not be written.
    fn saved(&mut self, _tag: u32, _name: Option<String>) -> bool {
        false
    }

    /// Files dropped on the window at a point.
    fn dropped(&mut self, _x: f32, _y: f32, _files: Vec<desktop::File>) -> bool {
        false
    }

    /// The paths chosen in a dialog asked for with this tag; none if it was
    /// cancelled. Returns `true` if something visible changed.
    fn paths(&mut self, _tag: u32, _paths: Vec<std::path::PathBuf>) -> bool {
        false
    }

    /// Files and folders dropped on the window, by path. `true` if they were
    /// taken, so that they are not also read and passed to [`App::dropped`].
    fn dropped_paths(&mut self, _x: f32, _y: f32, _paths: &[std::path::PathBuf]) -> bool {
        false
    }

    /// Whether a point of a frameless window drags it, as a title bar does.
    fn caption(&self, _x: f32, _y: f32) -> bool {
        false
    }

    /// Whether a point of a frameless window is on its maximize button. The
    /// system is told, and offers its window layouts to a pointer resting
    /// there; the pointer's events arrive as anywhere else.
    fn maximize_button(&self, _x: f32, _y: f32) -> bool {
        false
    }

    /// An item of the tray menu was chosen.
    fn menu(&mut self, _id: u32) -> bool {
        false
    }

    /// The controls on screen, for assistive technology.
    fn access(&self, _out: &mut Vec<AccessNode>) {}

    /// Assistive technology asks a control to act. Returns `true` if something
    /// visible changed.
    fn act(&mut self, _id: u64, _action: Action) -> bool {
        false
    }

    /// The window was asked to close. `false` keeps it open, and the next
    /// frame can say why.
    fn close(&mut self) -> bool {
        true
    }

    /// Returns `true` only if the event changed something visible.
    fn event(&mut self, event: Event) -> bool;

    /// Describes the whole scene. The engine works out what actually changed.
    fn draw(&mut self, canvas: &mut Canvas<'_>, info: &FrameInfo<'_>);

    /// When the app next needs to run without input.
    fn wake(&self) -> Wake {
        Wake::Idle
    }

    /// Opaque clear colour.
    fn background(&self) -> Color {
        Color::rgb(0x000000)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wake {
    /// Sleep until the next input event.
    Idle,
    /// Render again on the next vertical blank.
    NextFrame,
    /// Deliver [`Event::Tick`] after this delay.
    After(Duration),
}
