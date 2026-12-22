//! One row of a list, a tree or a tab strip: how it is filled and what it is to a screen
//! reader. What the row shows and what a press does stay with the view.

use lgui::core::{SemanticRole, Semantics};
use lgui::prelude::VisualStyle;

use crate::ui::theme;

/// What the row is a row of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    List,
    /// One of the views a strip switches between.
    Tab,
    /// A branch says whether it is open; a leaf has nothing to open.
    Tree {
        expanded: Option<bool>,
    },
}

/// The fill of a row: the chosen one over the one under the pointer.
pub(crate) fn fill(selected: bool, hovered: bool) -> VisualStyle {
    if selected {
        VisualStyle::filled(theme::c().active_line)
    } else if hovered {
        VisualStyle::filled(theme::c().surface)
    } else {
        VisualStyle::default()
    }
}

/// What a screen reader is told about a row.
pub(crate) fn semantics(kind: Kind, name: impl Into<String>, selected: bool) -> Semantics {
    let (role, expanded) = match kind {
        Kind::List => (SemanticRole::ListItem, None),
        Kind::Tab => (SemanticRole::Tab, None),
        Kind::Tree { expanded } => (SemanticRole::TreeItem, expanded),
    };
    let mut semantics = Semantics::new(role).name(name.into());
    semantics.state.selected = selected;
    semantics.state.expanded = expanded;
    semantics
}
