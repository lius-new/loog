//! What the application knows about input an extension owns.

/// The mode an extension announced and the keys of the rule that is running.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Input {
    /// `(extension id, mode name)`: the extension that sets the context key
    /// [`MODE_KEY`] to text, first by id when several do.
    pub mode: Option<(String, String)>,
    /// The hook of that extension which takes the editor's keys: its context key
    /// [`CAPTURE_KEY`], when it names a hook the extension declared.
    pub capture: Option<String>,
    /// How that extension wants the carets drawn: its context key [`CARET_KEY`].
    pub caret: CaretShape,
    /// The keys that matched the key rule being run, in key file notation.
    pub typed: String,
}

/// The context key through which an extension announces its input mode.
pub const MODE_KEY: &str = "input.mode";

/// The context key naming the hook that takes the editor's keys while it is set.
pub const CAPTURE_KEY: &str = "input.capture";

/// The context key naming the shape of the carets: `block` or `underline`.
pub const CARET_KEY: &str = "input.caret";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaretShape {
    /// A thin line before the character, as when nothing owns input.
    #[default]
    Line,
    Block,
    Underline,
}

impl CaretShape {
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "block" => Some(Self::Block),
            "underline" => Some(Self::Underline),
            _ => None,
        }
    }
}

/// A write an extension asked the window to make (`loog:editor/write`), after its grant
/// and the document's identity were checked.
#[derive(Clone)]
pub struct Write {
    pub extension: String,
    pub generation: u64,
    pub ticket: u64,
    pub file: crate::domain::identity::FileId,
    /// The load of the document the extension saw.
    pub incarnation: u64,
    pub version: u64,
    pub action: loog_extension_host::WriteAction,
}

/// The mode among the context keys of the running extensions, `(id, keys)`.
pub fn mode_of<'a>(
    keys: impl Iterator<Item = (&'a str, &'a [(String, loog_extension_host::ContextValue)])>,
) -> Option<(String, String)> {
    let mut found: Option<(String, String)> = None;
    for (id, keys) in keys {
        let Some(name) = keys.iter().find_map(|(key, value)| match value {
            loog_extension_host::ContextValue::Text(text)
                if key == MODE_KEY && !text.is_empty() =>
            {
                Some(text.clone())
            }
            _ => None,
        }) else {
            continue;
        };
        if found.as_ref().is_none_or(|(known, _)| id < known.as_str()) {
            found = Some((id.to_owned(), name));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use loog_extension_host::ContextValue::{Bool, Text};

    #[test]
    fn the_first_extension_by_id_that_announces_a_mode_owns_input() {
        let b = vec![(MODE_KEY.to_owned(), Text("normal".into()))];
        let a = vec![(MODE_KEY.to_owned(), Text("insert".into()))];
        let none = vec![("other".to_owned(), Bool(true))];
        let all = [
            ("b.ext", b.as_slice()),
            ("a.ext", a.as_slice()),
            ("c.ext", none.as_slice()),
        ];
        assert_eq!(
            mode_of(all.into_iter()),
            Some(("a.ext".to_owned(), "insert".to_owned()))
        );
        assert_eq!(mode_of([("x.ext", none.as_slice())].into_iter()), None);
    }
}
