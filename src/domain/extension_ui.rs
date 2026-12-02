//! Framework-free UI contracts for plugin-owned controls.
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CursorStyle {
    #[default]
    Default,
    Text,
    Pointer,
    Move,
    NotAllowed,
    Crosshair,
    Wait,
    ResizeHorizontal,
    ResizeVertical,
    ResizeDiagonalTopLeftBottomRight,
    ResizeDiagonalTopRightBottomLeft,
    ResizeColumn,
    ResizeRow,
    ScrollAll,
}

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TextInputTarget {
    pub id: String,
    pub label: Option<String>,
    pub caret: Caret,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Caret {
    pub x: f32,
    pub y: f32,
    pub height: f32,
}

#[derive(serde::Deserialize)]
#[serde(tag = "state", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum TextInputUpdate {
    Active(TextInputTarget),
    Inactive,
}

impl TextInputUpdate {
    pub(crate) fn valid_in(&self, width: f32, height: f32) -> bool {
        match self {
            Self::Inactive => true,
            Self::Active(target) => {
                let Caret {
                    x,
                    y,
                    height: caret_height,
                } = target.caret;
                !target.id.is_empty()
                    && target.id.len() <= 48
                    && target
                        .id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
                    && target.label.as_ref().is_none_or(|label| {
                        label.len() <= 120 && !label.chars().any(char::is_control)
                    })
                    && (0.0..=width).contains(&x)
                    && (0.0..=height).contains(&y)
                    && (1.0..=height).contains(&caret_height)
                    && y + caret_height <= height
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TextEdit {
    Commit(String),
    Preedit {
        text: String,
        /// Byte offsets in the UTF-8 composition.
        cursor: Option<Range<usize>>,
    },
    Cancel,
}
