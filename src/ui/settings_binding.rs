//! Settings value frame, projected drafts and semantic command port.
use super::settings::FontTarget;
use crate::features::settings::registry::Area;
use crate::features::settings::rules::Settings;
use crate::ui::components::{input::InputState, state_access::StateAccess};
use std::sync::Arc;
#[derive(Clone, Default)]
pub struct SettingsUiState {
    /// The font stack whose "Add font" list is open.
    pub font_picker: Option<FontTarget>,
    /// Narrows the open list to families containing this text.
    pub font_filter: InputState,
    /// First visible row of the open list, and the filter text it was set
    /// for; a different filter starts again from the top.
    pub font_scroll: (usize, String),
    /// The terminal edits its own stack even while that stack is empty, which
    /// the saved settings cannot tell apart from following the editor.
    pub terminal_custom: bool,
    /// Where the page's scrollbar thumb was grabbed while it is dragged.
    pub scrollbar_grab: Option<f32>,
    /// The text of the search box.
    pub query: InputState,
    /// The area shown, or the front page.
    pub area: Option<Area>,
    /// Areas whose rarely changed settings are listed.
    pub more: Vec<Area>,
    /// Keys of the settings changed here, newest first.
    pub recent: Vec<&'static str>,
    /// The choice setting whose options are listed.
    pub select: Option<&'static str>,
    /// The pattern and the language typed for a new file association.
    pub assoc_pattern: InputState,
    pub assoc_language: InputState,
    /// Why the last association was refused.
    pub assoc_error: Option<String>,
}
/// The parts of `SettingsUiState` the font stacks are drawn from.
#[derive(Clone, Default)]
pub struct FontView {
    pub picker: Option<FontTarget>,
    pub filter: String,
    pub scroll: usize,
    pub terminal_custom: bool,
}
#[derive(Clone)]
pub struct Frame {
    pub fonts: FontView,
    pub prefs: Settings,
    pub scroll: (f32, f32),
    pub profile: crate::ui::terminal::settings_binding::Frame,
    pub terminal_ui: crate::ui::terminal::state::TerminalUiState,
    pub about: crate::features::update::About,
    pub query: String,
    pub area: Option<Area>,
    pub more: Vec<Area>,
    pub recent: Vec<&'static str>,
    pub select: Option<&'static str>,
    pub assoc_error: Option<String>,
}
pub enum Command {
    /// Writes one registered setting, by its `settings.json` path.
    Set(&'static str, crate::features::settings::registry::Value),
    /// Returns one registered setting to its default.
    Reset(&'static str),
    /// Shows one area of the page, or its front page for `None`.
    OpenArea(Option<Area>),
    /// Shows or hides an area's rarely changed settings.
    ToggleMore(Area),
    /// Replaces the search text, as the filter hints do.
    SetQuery(String),
    ClearQuery,
    /// Lists, or hides, the options of a choice setting.
    ToggleSelect(&'static str),
    CloseSelect,
    /// Moves an entry of a list setting one place up (`true`) or down.
    ListMove(&'static str, usize, bool),
    ListRemove(&'static str, usize),
    /// Appends an encoding, by its stored id, to the encodings to try.
    AddEncoding(String),
    /// Appends the typed pattern and language to the file associations.
    AddAssociation,
    UiScaleStep(bool),
    UiScaleReset,
    /// Appends a family to a font stack.
    FontAdd(FontTarget, String),
    /// Adds the first family of the open list, or the typed name when none
    /// matches.
    FontAddTyped(FontTarget),
    FontRemove(FontTarget, usize),
    /// Moves a family one place up (`true`) or down.
    FontMove(FontTarget, usize, bool),
    FontReset(FontTarget),
    /// Opens or closes the "Add font" list of a stack.
    FontPicker(FontTarget),
    /// Scrolls the open list to a row.
    FontPickerScrollTo(usize),
    /// Scrolls the open list by that many rows (negative is up).
    FontPickerScroll(i32),
    /// Makes the terminal follow the editor's stack, or edit its own.
    FontFollow(bool),
    /// A text field of the page took the keyboard away from the terminal.
    FontFocus,
    Scroll {
        delta: f32,
        max: f32,
    },
    /// Scrolls the page to an absolute offset, as dragging the scrollbar does.
    ScrollTo {
        offset: f32,
    },
}
#[derive(Clone)]
pub struct Binding {
    pub ui: StateAccess<SettingsUiState>,
    pub profile: crate::ui::terminal::settings_binding::Binding,
    read: Arc<dyn Fn() -> Frame + Send + Sync>,
    run: Arc<dyn Fn(Command) + Send + Sync>,
    update: Arc<dyn Fn() -> bool + Send + Sync>,
}
impl Binding {
    pub fn new(
        ui: StateAccess<SettingsUiState>,
        profile: crate::ui::terminal::settings_binding::Binding,
        read: impl Fn() -> Frame + Send + Sync + 'static,
        run: impl Fn(Command) + Send + Sync + 'static,
        update: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            ui,
            profile,
            read: Arc::new(read),
            run: Arc::new(run),
            update: Arc::new(update),
        }
    }
    pub fn frame(&self) -> Frame {
        (self.read)()
    }
    pub fn run(&self, c: Command) {
        (self.run)(c);
    }
    /// Run the Version row's update action; true asks to close the window
    /// so the installer can run.
    pub fn activate_update(&self) -> bool {
        (self.update)()
    }
}
