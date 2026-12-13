//! Keymap immutable frame, filter projection and semantic command port.
use crate::features::keymap::bindings::Keymap;
use crate::features::keymap::edit::Row;
use crate::features::keymap::recorder::Recorder;
use crate::ui::components::{input::InputState, state_access::StateAccess};
use std::sync::Arc;
/// A row that is being given a new keystroke, and what has been pressed so far.
#[derive(Clone)]
pub struct Editing {
    pub row: Row,
    pub recorder: Recorder,
}
#[derive(Clone, Default)]
pub struct KeymapUiState {
    pub search: InputState,
    /// Where the page's scrollbar thumb was grabbed while it is dragged.
    pub scrollbar_grab: Option<f32>,
    /// The search box records keystrokes instead of taking text.
    pub recording: bool,
    /// The keystrokes the search box recorded.
    pub recorder: Recorder,
    pub editing: Option<Editing>,
    /// The row under the pointer, which shows its tools.
    pub hover: Option<usize>,
}
#[derive(Clone)]
pub struct Frame {
    pub keymap: Arc<Keymap>,
    pub scroll: (f32, f32),
    pub location: String,
}
#[derive(Clone)]
pub enum Command {
    Scroll {
        delta: f32,
        max: f32,
    },
    /// Scrolls the page to an absolute offset, as dragging the scrollbar does.
    ScrollTo {
        offset: f32,
    },
    OpenUserFile,
    ClearSearch,
    /// Switches the search box between text and recording keystrokes.
    ToggleRecording,
    /// Starts recording a new keystroke for a row.
    Edit(Row),
    /// Takes the keystroke away from a row.
    Unbind(Row),
    /// Undoes the user's changes to a row's action.
    Reset(Row),
}
#[derive(Clone)]
pub struct Binding {
    pub ui: StateAccess<KeymapUiState>,
    read: Arc<dyn Fn() -> Frame + Send + Sync>,
    run: Arc<dyn Fn(Command) + Send + Sync>,
}
impl Binding {
    pub fn new(
        ui: StateAccess<KeymapUiState>,
        read: impl Fn() -> Frame + Send + Sync + 'static,
        run: impl Fn(Command) + Send + Sync + 'static,
    ) -> Self {
        Self {
            ui,
            read: Arc::new(read),
            run: Arc::new(run),
        }
    }
    pub fn frame(&self) -> Frame {
        (self.read)()
    }
    pub fn run(&self, c: Command) {
        (self.run)(c);
    }
}
