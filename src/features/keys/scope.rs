//! The focus path: where the keyboard focus is, as the application reports it.
//!
//! A path is a list of scopes from the outermost to the focused one, plus
//! global facts. The key engine reads it and knows nothing else about the
//! application.

use std::fmt;

/// One place the focus is in, with the facts that describe it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scope {
    pub name: String,
    pub facts: Vec<(String, String)>,
}

impl Scope {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            facts: Vec::new(),
        }
    }

    pub fn with(mut self, fact: &str, value: &str) -> Self {
        self.facts.push((fact.to_owned(), value.to_owned()));
        self
    }

    fn fact(&self, name: &str) -> Option<&str> {
        self.facts
            .iter()
            .find(|(fact, _)| fact == name)
            .map(|(_, value)| value.as_str())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FocusPath {
    globals: Vec<(String, String)>,
    scopes: Vec<Scope>,
}

impl FocusPath {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn global(mut self, name: &str, value: &str) -> Self {
        self.globals.push((name.to_owned(), value.to_owned()));
        self
    }

    pub fn push(&mut self, scope: Scope) {
        self.scopes.push(scope);
    }

    pub fn scopes(&self) -> &[Scope] {
        &self.scopes
    }

    /// The position of `name` on the path, outermost first.
    pub fn depth_of(&self, name: &str) -> Option<usize> {
        self.scopes.iter().position(|scope| scope.name == name)
    }

    /// The value a condition sees for `name`: `scope.fact`, a global fact, or
    /// for a bare scope name `true` while that scope is on the path.
    pub fn lookup(&self, name: &str) -> Option<&str> {
        if let Some((scope, fact)) = name.split_once('.') {
            return self
                .scopes
                .iter()
                .find(|candidate| candidate.name == scope)
                .and_then(|candidate| candidate.fact(fact));
        }
        if self.depth_of(name).is_some() {
            return Some("true");
        }
        self.globals
            .iter()
            .find(|(global, _)| global == name)
            .map(|(_, value)| value.as_str())
    }
}

impl fmt::Display for FocusPath {
    /// `workspace(os=windows, surface=editor) > editor(extension=rs)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, scope) in self.scopes.iter().enumerate() {
            if index > 0 {
                f.write_str(" > ")?;
            }
            f.write_str(&scope.name)?;
            let mut facts: Vec<String> = Vec::new();
            if index == 0 {
                facts.extend(self.globals.iter().map(|(n, v)| format!("{n}={v}")));
            }
            facts.extend(scope.facts.iter().map(|(n, v)| format!("{n}={v}")));
            if !facts.is_empty() {
                write!(f, "({})", facts.join(", "))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path() -> FocusPath {
        let mut path = FocusPath::new().global("os", "windows");
        path.push(Scope::new("workspace"));
        path.push(Scope::new("editor").with("extension", "rs"));
        path.push(Scope::new("input_mode").with("name", "normal"));
        path
    }

    #[test]
    fn lookups_find_scopes_scope_facts_and_globals() {
        let path = path();
        assert_eq!(path.lookup("editor"), Some("true"));
        assert_eq!(path.lookup("terminal"), None);
        assert_eq!(path.lookup("input_mode.name"), Some("normal"));
        assert_eq!(path.lookup("editor.extension"), Some("rs"));
        assert_eq!(path.lookup("os"), Some("windows"));
        assert_eq!(path.lookup("input_mode.missing"), None);
        assert_eq!(path.lookup("terminal.mode"), None);
    }

    #[test]
    fn depth_follows_the_path_order() {
        let path = path();
        assert_eq!(path.depth_of("workspace"), Some(0));
        assert_eq!(path.depth_of("input_mode"), Some(2));
        assert_eq!(path.depth_of("popup"), None);
    }

    #[test]
    fn a_path_describes_itself() {
        assert_eq!(
            path().to_string(),
            "workspace(os=windows) > editor(extension=rs) > input_mode(name=normal)"
        );
    }
}
