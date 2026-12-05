//! Source Control drawer.

use crate::features::highlighting::HighlightId;
use std::path::{Path, PathBuf};

use lgui::core::{
    CursorIcon, EventPolicy, PointerButton, SemanticRole, Semantics, UiElement, UiEventContext,
    UiEventKind, UiEventPayload, UiFocusHandle, UiId, WheelUnit, clip,
};
use lgui::prelude::{Element, UiRect, VisualStyle, panel, text};

use crate::features::git::commit_selection::{CheckState, CommitChoice};
use crate::features::git::model::{ExpandedCommit, GitHistory};
use crate::features::git::{
    ChangeKind, CommitSummary, ConflictSide, DiffTarget, FileState, RepositorySnapshot,
    RepositoryState, StashInfo, TagInfo, WorktreeInfo,
};
use crate::ui::components::input::{AccessInputOptions, InputBinding, InputState, InputStyle};
use crate::ui::components::scrollbar;
use crate::ui::git::commands::{Binding, Command, Snapshot};
use crate::ui::git::menu::{GitMenu, GitMenuTarget};
use crate::ui::git::state::{GitPanelState, GitUiState};
use crate::ui::git::tree_guides::TreeGuides;
use crate::ui::theme;

mod commit_changes;
use self::commit_changes::*;
mod history_rows;
pub(crate) use self::history_rows::*;
mod hover_card;
pub use self::hover_card::*;
mod scroll;
pub(crate) use self::scroll::*;
mod changes;
pub use self::changes::*;
mod composer;
pub use self::composer::*;
mod labels;
pub(crate) use self::labels::*;
mod rows;
pub(crate) use self::rows::*;
mod folder_row;
pub(crate) use self::folder_row::*;
mod history_list;
pub(crate) use self::history_list::*;
mod sections;
pub(crate) use self::sections::*;
mod file_row;
pub(crate) use self::file_row::*;
mod sticky;
pub(crate) use self::sticky::*;

pub(crate) const TOPLINE_H: f32 = 40.0;
/// The commit composer while idle: one quiet line.
pub(crate) const PROMPT_IDLE_H: f32 = 52.0;
/// The commit composer once it has focus or a message: the message box and its button.
pub(crate) const PROMPT_EXPANDED_H: f32 = 102.0;
/// The composer while an operation is unfinished: a title and one button.
pub(crate) const OPERATION_PROMPT_H: f32 = 84.0;
/// Opacity of the accent fill on a disabled commit button.
const DISABLED_ALPHA: u8 = 0x55;
pub(crate) const CHANGE_ROW_H: f32 = 24.0;
/// How far each folder level of a grouped change section is indented.
const TREE_INDENT: f32 = 14.0;
pub(crate) const SECTION_H: f32 = 26.0;
/// Space above the Changes header and between it and the first row.
const HEADER_TOP_PAD: f32 = 4.0;
const LIST_TOP_PAD: f32 = 2.0;
pub(crate) const ROW_H: f32 = 20.0;
