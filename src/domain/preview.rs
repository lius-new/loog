//! Immutable state shared between a preview session and its editor view.
use crate::domain::extension_ui::{CursorStyle, TextEdit, TextInputUpdate};
use std::path::PathBuf;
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

/// Resolved host colors for a preview's interface, each packed as 0xRRGGBB.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(test, derive(Default))]
pub(crate) struct ThemeSnapshot {
    pub background: u32,
    pub panel: u32,
    pub surface: u32,
    pub foreground: u32,
    pub muted_foreground: u32,
    pub border: u32,
    pub hover: u32,
    pub selection: u32,
    pub selection_foreground: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub on_accent: u32,
    pub scrollbar: u32,
    pub warning: u32,
    pub error: u32,
}

/// The file a preview reads, by path. The host never reads it: the extension opens the
/// file itself and takes only the parts it needs, so a file of any size can be previewed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Source {
    pub path: PathBuf,
    pub length: u64,
    /// Last modification in nanoseconds since the Unix epoch, when the file system has one.
    /// The extension refuses a file that no longer has this length and time.
    pub modified: Option<u128>,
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

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Status {
    pub gap: f32,
    pub items: Vec<StatusItem>,
}

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StatusItem {
    pub id: String,
    pub kind: StatusKind,
    pub text: Option<String>,
    pub icon: Option<String>,
    pub label: Option<String>,
    pub width: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum StatusKind {
    Text,
    Button,
    Icon,
}

impl Status {
    pub(crate) fn valid(&self) -> bool {
        let mut ids = std::collections::HashSet::new();
        (0.0..=24.0).contains(&self.gap)
            && self.items.len() <= 16
            && self.items.iter().all(|item| {
                !item.id.is_empty()
                    && item.id.len() <= 48
                    && item
                        .id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
                    && ids.insert(&item.id)
                    && item
                        .width
                        .is_none_or(|width| (12.0..=300.0).contains(&width))
                    && [&item.text, &item.label, &item.icon]
                        .into_iter()
                        .all(|value| {
                            value.as_ref().is_none_or(|text| {
                                text.len() <= 256 && !text.chars().any(char::is_control)
                            })
                        })
            })
    }
}

pub(crate) struct Reply {
    pub frame: Option<Frame>,
    pub status: Option<Status>,
    pub text_input: Option<TextInputUpdate>,
    pub cursor: Option<CursorStyle>,
    /// Ask for one `tick` if no other event reaches the session within this time.
    pub wake: Option<std::time::Duration>,
    /// Text for the system clipboard.
    pub copy: Option<String>,
    /// Ask for the clipboard's text, as many characters of it as this: the next event is a
    /// paste.
    pub paste: Option<u32>,
    /// Where the view now is, as the view names it; empty means nowhere in particular.
    /// Only a view that declared `deeplinks` may send it.
    pub location: Option<String>,
    /// The view asks for a link to its current place to be copied.
    pub copy_link: bool,
}

/// The longest `target` or `location`, in bytes.
pub(crate) const MAX_LOCATION: usize = 1024;

/// The keyboard modifiers held while a pointer event happens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Held {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum Event {
    Resize(Viewport),
    Theme(ThemeSnapshot),
    Pointer {
        x: f32,
        y: f32,
        button: Option<&'static str>,
        phase: &'static str,
        held: Held,
    },
    Wheel {
        x: f32,
        y: f32,
        ctrl: bool,
        meta: bool,
    },
    Key {
        key: String,
        ctrl: bool,
        shift: bool,
        alt: bool,
        meta: bool,
    },
    UiClick(String),
    Text {
        id: String,
        edit: TextEdit,
    },
    /// A link named a place in the file: the view's own name for it, passed on untouched.
    Navigate(String),
    /// The `wake` delay of the last reply elapsed without another event.
    Tick,
    /// Text from the system clipboard, for a view that takes text and was asked to paste.
    Paste(String),
}
