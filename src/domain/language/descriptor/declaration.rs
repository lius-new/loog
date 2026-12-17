//! Declarative shapes used by the fallback code scanner.

use crate::domain::language::descriptor::{MAX_WORD_CHARS, MAX_WORDS};
use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Declaration {
    pub binding: Binding,
    pub assignment: Assignment,
    pub enum_members: EnumMembers,
    pub fields: Fields,
    pub interface_signatures: bool,
    pub module_declarations: Vec<String>,
    pub callable: Callable,
    pub trailing_lambda: bool,
    /// Treat sigil-prefixed names in a declaration's parameter list as parameters.
    pub parameter_sigils: bool,
    /// Use the built-in type list after the scope operator.
    pub scoped_builtin_types: bool,
    pub syntax: Syntax,
}

impl Declaration {
    pub(super) fn validate(&self) -> Result<(), String> {
        if self.module_declarations.len() > MAX_WORDS
            || self.module_declarations.iter().any(|word| {
                word.is_empty()
                    || word.chars().count() > MAX_WORD_CHARS
                    || !word.chars().all(|ch| ch.is_alphanumeric() || ch == '_')
            })
        {
            return Err("highlight declaration module_declarations must list plain words".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Binding {
    #[default]
    Constants,
    Variables,
    /// Immutable bindings use variable style unless their name is all caps.
    UppercaseConstants,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Assignment {
    #[default]
    None,
    Variable,
    CapitalizedConstant,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EnumMembers {
    #[default]
    None,
    Delimited,
    SemicolonSeparated,
    LineCases,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Fields {
    #[default]
    None,
    LeadingName,
    Numbered,
    Annotated,
    Callable,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Callable {
    /// A return type can introduce a callable declaration.
    pub return_type: bool,
    /// A bare name followed by parameters and a body declares a function.
    pub bare_body: bool,
    /// An introducer can precede modifiers or type variables before the name.
    pub indirect_introducer: bool,
    pub bracket_type_arguments: bool,
}

/// Scanners for structured declaration forms beyond the shared shapes.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Syntax {
    #[default]
    None,
    C,
    Cpp,
    Csharp,
    Cmake,
    Dart,
    Dockerfile,
    Elixir,
    Erlang,
    Fish,
    Go,
    Haskell,
    Java,
    Julia,
    Lua,
    Make,
    ObjectiveC,
    Ocaml,
    Php,
    R,
    Rust,
    Scala,
    Sql,
    Swift,
    #[serde(rename = "typescript")]
    TypeScript,
    Zig,
}
