//! A reference to something the application can run, as plain data.
//!
//! Notifications carry these today; menus, the command palette or deep links can
//! carry the same type later. It holds no closure and no framework handle. How an
//! id is run is decided by resolvers composed by namespace in the application layer.

/// Longest label, in bytes.
pub const MAX_LABEL: usize = 32;
/// Largest `args`, in bytes. Loog carries the bytes and never interprets them.
pub const MAX_ARGS: usize = 4 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    /// The action Enter or the first link runs.
    Default,
    #[default]
    Secondary,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionRef {
    /// A stable, namespaced name such as `workspace::ReloadExtensions`.
    pub id: String,
    pub label: String,
    pub args: Vec<u8>,
    pub role: Role,
}

impl ActionRef {
    /// A secondary action. Over-long fields are cut, never rejected.
    pub fn new(id: impl Into<String>, label: impl AsRef<str>) -> Self {
        Self {
            id: id.into(),
            label: clip(label.as_ref(), MAX_LABEL),
            args: Vec::new(),
            role: Role::Secondary,
        }
    }

    pub fn with_args(mut self, args: impl Into<Vec<u8>>) -> Self {
        let mut args = args.into();
        args.truncate(MAX_ARGS);
        self.args = args;
        self
    }

    pub fn default_action(mut self) -> Self {
        self.role = Role::Default;
        self
    }

    /// The namespace of the id: the part before the first `::`, or the whole id.
    pub fn namespace(&self) -> &str {
        self.id.split("::").next().unwrap_or(&self.id)
    }
}

/// What a resolver answers for an action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution<H> {
    Run(H),
    /// Shown as a disabled action with this reason; never a toast or a silent no-op.
    Unavailable(String),
}

/// Cuts `text` to at most `max` bytes on a character boundary, marking the cut.
pub fn clip(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    const MARK: &str = "…";
    let mut end = max.saturating_sub(MARK.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{MARK}", &text[..end])
}

#[cfg(test)]
mod tests {
    use crate::domain::action::*;

    #[test]
    fn long_labels_are_cut_on_a_character_boundary() {
        let action = ActionRef::new("a::b", "界".repeat(40));
        assert!(action.label.len() <= MAX_LABEL);
        assert!(action.label.ends_with('…'));
    }

    #[test]
    fn short_text_is_kept() {
        assert_eq!(clip("Retry", MAX_LABEL), "Retry");
    }

    #[test]
    fn args_are_bounded_and_carried_unchanged() {
        let action = ActionRef::new("extension::Run", "Run").with_args(vec![7; MAX_ARGS + 10]);
        assert_eq!(action.args.len(), MAX_ARGS);
        let small = ActionRef::new("x::y", "Y").with_args(b"abc".to_vec());
        assert_eq!(small.args, b"abc");
    }

    #[test]
    fn the_namespace_is_the_part_before_the_first_separator() {
        assert_eq!(
            ActionRef::new("workspace::ToggleOutput", "x").namespace(),
            "workspace"
        );
        assert_eq!(ActionRef::new("plain", "x").namespace(), "plain");
    }

    #[test]
    fn a_role_defaults_to_secondary() {
        assert_eq!(Role::default(), Role::Secondary);
        assert_eq!(
            ActionRef::new("a::b", "B").default_action().role,
            Role::Default
        );
    }
}
