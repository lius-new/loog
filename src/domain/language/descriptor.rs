//! The on-disk shape of a language description, and the rules a description must
//! satisfy before it can be registered. Parsing is strict: an unknown or
//! misspelled field anywhere is an error.
use serde::Deserialize;
pub(crate) mod declaration;
mod lexical;

pub(crate) use self::lexical::{
    DelimitedLiterals, Lexical, NamedRawString, RawQuoteEscape, RawQuoteHashes, RawQuotes,
    StringContinuation,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Descriptor {
    pub name: String,
    pub display_name: String,
    pub badge: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub comments: Comments,
    #[serde(default)]
    pub highlight: Highlight,
    #[serde(default)]
    pub editor: EditorDefaults,
    pub variants: Vec<VariantDescriptor>,
    #[serde(default)]
    pub files: Vec<FileRuleDescriptor>,
}

/// Editing markers only; they never replace a grammar's own rules.
#[derive(Debug, Default, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Comments {
    pub line: Option<String>,
    pub block: Option<[String; 2]>,
}

/// Editing defaults a language asks for. They rank above the global editor
/// settings and below the user's, project's and per-document choices. A field
/// left out inherits.
#[derive(Debug, Default, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EditorDefaults {
    pub soft_wrap: Option<bool>,
}

/// How the generic highlighter reads a language. `code` covers the languages
/// written as statements and expressions; the others are families with their own
/// structure.
#[derive(Debug, Default, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    #[default]
    Code,
    /// Tags, attributes, entities, and embedded script and style.
    Html,
    Xml,
    /// HTML with `{{ }}` expressions.
    Vue,
    /// HTML with `{ }` blocks and expressions.
    Svelte,
    Css,
    /// CSS with `//` comments, `$variables` and nesting.
    Scss,
    /// CSS with `@variables`, interpolation and mixins.
    Less,
    Markdown,
    Rst,
    Diff,
    /// A Git commit message.
    Commit,
    /// A `.gitignore`-style list of patterns.
    Ignore,
    /// A `.gitattributes`-style list of patterns and attributes.
    Attributes,
    /// TeX commands and code-listing environments.
    Latex,
    /// Typst text, code, math and fenced raw blocks.
    Typst,
}

/// What `@name` is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AtName {
    /// An annotation or decorator.
    Attribute,
    Keyword,
    Macro,
    /// A compiler intrinsic.
    Builtin,
}

/// What a sigil-prefixed name such as `$name` is drawn as.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SigilName {
    #[default]
    Variable,
    Builtin,
    Parameter,
    Property,
    Constant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sigil {
    pub char: char,
    #[serde(default)]
    pub name: SigilName,
    /// Also takes `$(...)` and the one-character forms `$@`, `$<` and `$^`.
    #[serde(default)]
    pub paren: bool,
}

/// Rules for the generic highlighter, which colours a language that no grammar
/// covers. A list given here replaces the built-in one; a field left out keeps
/// it, so a few lines of data are enough to colour a language. The highlighter
/// guesses from shape, so it can be wrong where a grammar would not be: a name
/// followed by `(` is a function, a capitalised name a type.
#[derive(Debug, Default, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Highlight {
    #[serde(default)]
    pub family: Family,
    #[serde(default)]
    pub lexical: Lexical,
    #[serde(default)]
    pub(crate) declaration: declaration::Declaration,
    /// Extra labels for embedded blocks, without changing language resolution.
    pub embedded_aliases: Option<Vec<String>>,
    pub keywords: Option<Vec<String>>,
    /// Words like `true` and `null`, drawn as built-in constants.
    pub constants: Option<Vec<String>>,
    /// Characters that open a string ending on the same line.
    pub strings: Option<Vec<char>>,
    pub numbers: Option<bool>,
    /// Words are matched without regard to case.
    pub case_insensitive: Option<bool>,
    /// Built-in type names such as `int`.
    pub types: Option<Vec<String>>,
    /// Built-in functions, drawn when called.
    pub functions: Option<Vec<String>>,
    /// `self`, `this` and the like.
    pub selves: Option<Vec<String>>,
    /// Words that introduce a function (`def`, `fn`): the name after them is
    /// a function and the names in the parentheses after that are parameters.
    pub declares: Option<Vec<String>>,
    /// Words after which a module name follows (`import`, `use`).
    pub modules: Option<Vec<String>>,
    /// Start markers of documentation comments (`///`, `/**`).
    pub doc_comments: Option<Vec<String>>,
    /// Characters that open a string that may run over several lines.
    pub multiline_strings: Option<Vec<char>>,
    /// `"""` and `'''` strings.
    pub triple_quotes: Option<bool>,
    /// Block comments nest, as in Rust and Haskell.
    pub nested_comments: Option<bool>,
    /// Strings that open and close with these pairs and may run over lines.
    pub long_strings: Option<Vec<[String; 2]>>,
    /// What opens an expression inside a string: `${`, `#{`, `{` or `$`.
    pub interpolation: Option<Vec<String>>,
    /// With `{` only: the string prefixes that turn interpolation on (`f`).
    pub interpolation_prefix: Option<Vec<char>>,
    pub at: Option<AtName>,
    /// Characters that start a variable name, and what the name is drawn as.
    pub sigils: Option<Vec<Sigil>>,
    /// `/pattern/` is a regular expression where a value can start.
    pub regex: Option<bool>,
    /// A line ending in `|` or `>` after a key opens a block of text.
    pub scalars: Option<bool>,
    /// The first word of a statement is a directive (`listen 80;`).
    pub directives: Option<bool>,
    /// `-x` and `--long` after a space are options.
    pub options: Option<bool>,
    /// Punctuation and operators are coloured; off for prose-like languages.
    pub symbols: Option<bool>,
    /// `name!` is a macro call.
    pub macros: Option<bool>,
    /// `#[...]` attributes.
    pub attributes: Option<bool>,
    /// `'a` is a lifetime and `'x'` a character.
    pub lifetimes: Option<bool>,
    /// Functions in `functions` are drawn without a call, as shell commands are.
    pub bare_functions: Option<bool>,
    /// A name before `:` or `=` at the start of a line or after `{` or `,` is
    /// a key, and `[name]` a section.
    pub keys: Option<bool>,
    /// A name followed by `:` at the start of a line declares a function.
    pub labels: Option<bool>,
    /// Capitalised names are variables, as in Erlang.
    pub upper_variables: Option<bool>,
    /// Names like `Get-ChildItem` are functions.
    pub dashed_names: Option<bool>,
    /// Words that are not listed keywords or constants stay plain, with no
    /// guess at types, properties or calls (INI values).
    pub plain_words: Option<bool>,
    /// `<<WORD`, `<<-WORD`, `<<~WORD`, `<<'WORD'` and `<<<WORD` open a text
    /// that runs until a line holding the word again.
    pub heredocs: Option<bool>,
    /// `%w[a b]`, `%r{x}i` and `%(text)` are strings (Ruby).
    pub percent_literals: Option<bool>,
    /// Lines from one that starts with `=` and a word (`=pod`, `=head1`) to
    /// `=cut` are documentation, as a comment (Perl).
    pub pod: Option<bool>,
    /// A `'` string has no backslash escapes (TOML and YAML literals, shell, SQL).
    pub raw_single_quotes: Option<bool>,
    /// Strings opened by these characters have no backslash escapes, so a
    /// trailing `\` does not swallow the closing quote (Go backtick strings).
    pub raw_strings: Option<Vec<char>>,
    /// With `keys`, a quoted `"name":` is a property too (data formats). Left
    /// out, quoted keys stay strings, as in a Python or JavaScript dictionary.
    pub quoted_keys: Option<bool>,
    /// With `keys`, `name = value` at the start of a statement is a key
    /// (settings files). Left out, it is a variable and stays plain.
    pub statement_keys: Option<bool>,
    /// A capitalised name is a type (the default). Off, it is a type only where
    /// one stands (after a name, after `*` or `[]`, before `{`, after a `.`),
    /// because capitals mean "exported" and not "type" (Go).
    pub capital_types: Option<bool>,
    /// Java declarations and type arguments can use all-capital type names.
    pub java_type_positions: Option<bool>,
    /// A line starting with this character and a name is an attribute.
    pub line_attribute: Option<char>,
    /// `\name` is a command.
    pub backslash_commands: Option<bool>,
    /// `#name` is a command.
    pub hash_commands: Option<bool>,
    /// A line starting with `=` and a space is a heading.
    pub equals_headings: Option<bool>,
    /// `#include` and similar lines at the start of a line.
    pub preprocessor: Option<bool>,
}

pub(crate) const MAX_WORDS: usize = 512;
const MAX_WORD_CHARS: usize = 40;

fn plain_char(c: char) -> bool {
    !(c.is_alphanumeric() || c.is_whitespace() || c.is_control())
}

impl Highlight {
    fn validate(&self) -> Result<(), String> {
        if let Some(aliases) = &self.embedded_aliases
            && (aliases.len() > 8
                || aliases.iter().any(|alias| {
                    alias.is_empty()
                        || alias.len() > MAX_WORD_CHARS
                        || !alias.bytes().all(|b| {
                            b.is_ascii_lowercase() || b.is_ascii_digit() || b"+#_-".contains(&b)
                        })
                }))
        {
            return Err(
                "highlight embedded_aliases are at most 8 short, lowercase code labels".into(),
            );
        }
        for (what, words) in [
            ("keywords", self.keywords.as_deref().unwrap_or_default()),
            ("constants", self.constants.as_deref().unwrap_or_default()),
            ("types", self.types.as_deref().unwrap_or_default()),
            ("functions", self.functions.as_deref().unwrap_or_default()),
            ("selves", self.selves.as_deref().unwrap_or_default()),
            ("declares", self.declares.as_deref().unwrap_or_default()),
            ("modules", self.modules.as_deref().unwrap_or_default()),
            ("lexical end_of_code", self.lexical.end_of_code.as_slice()),
            (
                "lexical option_operators",
                self.lexical.option_operators.as_slice(),
            ),
            (
                "lexical case_variant_operators",
                self.lexical.case_variant_operators.as_slice(),
            ),
            (
                "lexical regex_directives",
                self.lexical.regex_directives.as_slice(),
            ),
        ] {
            if words.len() > MAX_WORDS {
                return Err(format!(
                    "highlight {what} may list at most {MAX_WORDS} words"
                ));
            }
            for word in words {
                let usable = !word.is_empty()
                    && word.chars().count() <= MAX_WORD_CHARS
                    && word.chars().all(|c| c.is_alphanumeric() || c == '_');
                if !usable {
                    return Err(format!("highlight {what}: `{word}` is not a plain word"));
                }
            }
        }
        for (what, chars) in [
            ("strings", &self.strings),
            ("multiline_strings", &self.multiline_strings),
            ("raw_strings", &self.raw_strings),
        ] {
            if let Some(chars) = chars
                && (chars.len() > 8 || !chars.iter().all(|c| plain_char(*c)))
            {
                return Err(format!(
                    "highlight {what} must be at most 8 punctuation characters"
                ));
            }
        }
        if let Some(pairs) = &self.long_strings
            && (pairs.len() > 4
                || pairs.iter().any(|[open, close]| {
                    open.is_empty()
                        || close.is_empty()
                        || open.chars().count() > 4
                        || close.chars().count() > 4
                        || open.contains(['\n', '\r'])
                        || close.contains(['\n', '\r'])
                }))
        {
            return Err("highlight long_strings are at most 4 non-empty pairs".into());
        }
        if let Some(markers) = &self.interpolation
            && !markers
                .iter()
                .all(|m| matches!(m.as_str(), "${" | "#{" | "{" | "$"))
        {
            return Err("highlight interpolation markers are `${`, `#{`, `{` and `$`".into());
        }
        if let Some(markers) = &self.doc_comments {
            let usable =
                |m: &String| !m.is_empty() && m.chars().count() <= 8 && m.chars().all(plain_char);
            if markers.len() > 8 || !markers.iter().all(usable) {
                return Err("highlight doc_comments are at most 8 markers of punctuation".into());
            }
        }
        for c in self
            .sigils
            .iter()
            .flatten()
            .map(|s| Some(s.char))
            .chain([self.line_attribute])
            .flatten()
        {
            if !plain_char(c) {
                return Err(
                    "highlight sigils and line_attribute are punctuation characters".into(),
                );
            }
        }
        if self.sigils.as_ref().is_some_and(|s| s.len() > 4) {
            return Err("highlight sigils may list at most 4 characters".into());
        }
        self.declaration.validate()?;
        self.lexical.validate()
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VariantDescriptor {
    pub id: String,
    pub grammar: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileRuleDescriptor {
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub names: Vec<String>,
    /// Tree-sitter file-types are filename suffixes, including compound ones.
    #[serde(default)]
    pub suffixes: Vec<String>,
    pub variant: String,
}

pub(crate) fn is_canonical_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// A file extension as rules and lookups compare it: lowercase, no dot.
pub(crate) fn normalize_extension(extension: &str) -> Result<String, String> {
    let bad = extension.is_empty()
        || extension.starts_with('.')
        || extension
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | '*' | '?'));
    if bad {
        return Err(format!("invalid file extension {extension:?}"));
    }
    Ok(extension.to_ascii_lowercase())
}

/// An exact file name as rules and lookups compare it: lowercase, no separators.
pub(crate) fn normalize_file_name(name: &str) -> Result<String, String> {
    let bad = name.trim().is_empty()
        || name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\'));
    if bad {
        return Err(format!("invalid file name {name:?}"));
    }
    Ok(name.to_ascii_lowercase())
}

pub(crate) fn normalize_suffix(suffix: &str) -> Result<String, String> {
    if suffix.contains(['*', '?', ':']) {
        return Err(format!("invalid file suffix {suffix:?}"));
    }
    normalize_file_name(suffix)
}

impl Descriptor {
    pub fn parse(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|error| error.to_string())
    }

    /// Checks one description on its own; clashes between descriptions are the
    /// registry's job. `file_stem` is the description's file name without
    /// `.json`, which must equal its `name`.
    pub fn validate(&self, file_stem: &str) -> Result<(), String> {
        if !is_canonical_name(&self.name) {
            return Err(format!("`{}` is not a canonical lowercase name", self.name));
        }
        if self.name != file_stem {
            return Err(format!(
                "name `{}` must match the file name `{file_stem}.json`",
                self.name
            ));
        }
        if self.display_name.trim().is_empty() || self.display_name != self.display_name.trim() {
            return Err("display_name must be non-empty text without outer spaces".into());
        }
        let badge_len = self.badge.chars().count();
        if !(1..=4).contains(&badge_len)
            || self
                .badge
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(format!(
                "badge {:?} must be 1 to 4 visible characters",
                self.badge
            ));
        }
        for (index, alias) in self.aliases.iter().enumerate() {
            if !is_canonical_name(alias) {
                return Err(format!("alias `{alias}` is not a canonical lowercase name"));
            }
            if alias == &self.name || self.aliases[..index].contains(alias) {
                return Err(format!("alias `{alias}` is repeated"));
            }
        }
        for marker in [&self.comments.line].into_iter().flatten() {
            if marker.is_empty() || marker.contains(['\n', '\r']) {
                return Err("the line comment marker must be one line of text".into());
            }
        }
        if let Some([open, close]) = &self.comments.block
            && (open.is_empty() || close.is_empty())
        {
            return Err("block comment markers must both be non-empty".into());
        }
        self.highlight.validate()?;
        if self.variants.is_empty() {
            return Err("at least one variant is required".into());
        }
        for (index, variant) in self.variants.iter().enumerate() {
            if !is_canonical_name(&variant.id) {
                return Err(format!("variant `{}` is not a canonical name", variant.id));
            }
            if self.variants[..index].iter().any(|v| v.id == variant.id) {
                return Err(format!("variant `{}` is repeated", variant.id));
            }
            if let Some(grammar) = &variant.grammar
                && !is_canonical_name(grammar)
            {
                return Err(format!("grammar `{grammar}` is not a canonical name"));
            }
        }
        for rule in &self.files {
            if rule.extensions.is_empty() && rule.names.is_empty() && rule.suffixes.is_empty() {
                return Err("a file rule needs at least one extension or name".into());
            }
            if !self.variants.iter().any(|v| v.id == rule.variant) {
                return Err(format!(
                    "file rule names unknown variant `{}`",
                    rule.variant
                ));
            }
            for extension in &rule.extensions {
                normalize_extension(extension)?;
            }
            for name in &rule.names {
                normalize_file_name(name)?;
            }
            for suffix in &rule.suffixes {
                normalize_suffix(suffix)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::domain::language::descriptor::*;

    const GOOD: &str = r##"{
        "name": "demo", "display_name": "Demo", "badge": "DM",
        "aliases": ["dm"],
        "comments": { "line": "#", "block": ["<!--", "-->"] },
        "variants": [{ "id": "demo", "grammar": "rust" }, { "id": "demo_x" }],
        "files": [{ "extensions": ["demo"], "names": ["Demofile"], "variant": "demo" }]
    }"##;

    fn check(json: &str) -> Result<(), String> {
        Descriptor::parse(json)?.validate("demo")
    }

    #[test]
    fn a_complete_description_is_accepted() {
        check(GOOD).unwrap();
    }

    #[test]
    fn highlight_rules_are_plain_words_and_punctuation() {
        let with = |rules: &str| {
            GOOD.replace(
                "\"aliases\"",
                &format!("\"highlight\": {rules}, \"aliases\""),
            )
        };
        let good = with(
            r#"{ "keywords": ["let", "fn_2"], "constants": [], "strings": ["\"", "'"], "numbers": false }"#,
        );
        let parsed = Descriptor::parse(&good).unwrap();
        parsed.validate("demo").unwrap();
        assert_eq!(
            parsed.highlight.keywords.as_deref().map(<[_]>::len),
            Some(2)
        );
        assert_eq!(parsed.highlight.strings, Some(vec!['"', '\'']));
        assert_eq!(
            Descriptor::parse(GOOD).unwrap().highlight,
            Highlight::default()
        );
        for bad in [
            with(r#"{ "keywords": ["two words"] }"#),
            with(r#"{ "constants": [""] }"#),
            with(r#"{ "strings": ["a"] }"#),
            with(r#"{ "strings": ["\"","'","`","<",">","(",")","[","]"] }"#),
        ] {
            assert!(check(&bad).is_err(), "{bad}");
        }
        assert!(Descriptor::parse(&with(r#"{ "colours": [] }"#)).is_err());
    }

    #[test]
    fn the_structure_fields_of_the_highlighter_are_parsed_and_bounded() {
        let with = |rules: &str| {
            GOOD.replace(
                "\"aliases\"",
                &format!("\"highlight\": {rules}, \"aliases\""),
            )
        };
        let good = with(
            r##"{ "family": "scss", "declares": ["def"], "modules": ["use"],
                 "embedded_aliases": ["c++", "c#"],
                 "doc_comments": ["///", "/**"], "long_strings": [["[[", "]]"]],
                 "interpolation": ["${", "#{"], "at": "attribute",
                 "sigils": [{ "char": "$", "name": "parameter" }, { "char": "@" }],
                 "line_attribute": "-", "keys": true }"##,
        );
        let parsed = Descriptor::parse(&good).unwrap();
        parsed.validate("demo").unwrap();
        assert_eq!(parsed.highlight.family, Family::Scss);
        assert_eq!(parsed.highlight.at, Some(AtName::Attribute));
        assert_eq!(parsed.highlight.sigils.as_deref().map(<[_]>::len), Some(2));
        for bad in [
            with(r#"{ "family": "latex-ish" }"#),
            with(r#"{ "embedded_aliases": ["with space"] }"#),
            with(r#"{ "interpolation": ["%{"] }"#),
            with(r#"{ "doc_comments": ["a b"] }"#),
            with(r#"{ "long_strings": [["", "]]"]] }"#),
            with(r#"{ "long_strings": [["a","b"],["a","b"],["a","b"],["a","b"],["a","b"]] }"#),
            with(r#"{ "sigils": [{ "char": "a" }] }"#),
            with(r#"{ "declares": ["not-a-word"] }"#),
        ] {
            assert!(check(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn editor_defaults_are_optional_and_strict() {
        let with = |editor: &str| {
            GOOD.replace("\"aliases\"", &format!("\"editor\": {editor}, \"aliases\""))
        };
        assert_eq!(
            Descriptor::parse(GOOD).unwrap().editor,
            EditorDefaults::default()
        );
        let wrapped = Descriptor::parse(&with(r#"{ "soft_wrap": true }"#)).unwrap();
        wrapped.validate("demo").unwrap();
        assert_eq!(wrapped.editor.soft_wrap, Some(true));
        assert!(Descriptor::parse(&with(r#"{ "wrap": true }"#)).is_err());
        assert!(Descriptor::parse(&with(r#"{ "soft_wrap": "yes" }"#)).is_err());
    }

    #[test]
    fn unknown_fields_fail_at_every_level() {
        let cases = [
            GOOD.replace("\"badge\"", "\"badges\""),
            GOOD.replace("\"line\": \"#\"", "\"line\": \"#\", \"extra\": 1"),
            GOOD.replace(
                "{ \"id\": \"demo_x\" }",
                "{ \"id\": \"demo_x\", \"server\": \"x\" }",
            ),
            GOOD.replace(
                "\"variant\": \"demo\" }]",
                "\"variant\": \"demo\", \"glob\": \"*\" }]",
            ),
        ];
        for case in cases {
            assert!(Descriptor::parse(&case).is_err(), "{case}");
        }
        assert!(
            Descriptor::parse("{ \"name\": \"demo\" }").is_err(),
            "missing fields"
        );
        assert!(Descriptor::parse("not json").is_err());
    }

    #[test]
    fn invalid_values_are_rejected_with_a_reason() {
        let cases: [(&str, String); 14] = [
            (
                "canonical",
                GOOD.replace("\"name\": \"demo\"", "\"name\": \"Demo\""),
            ),
            (
                "match the file name",
                GOOD.replace("\"name\": \"demo\"", "\"name\": \"other\""),
            ),
            ("display_name", GOOD.replace("\"Demo\"", "\" Demo\"")),
            ("display_name", GOOD.replace("\"Demo\"", "\"\"")),
            ("badge", GOOD.replace("\"DM\"", "\"\"")),
            ("badge", GOOD.replace("\"DM\"", "\"TOOLONG\"")),
            ("badge", GOOD.replace("\"DM\"", "\"D M\"")),
            ("alias", GOOD.replace("[\"dm\"]", "[\"dm\", \"dm\"]")),
            ("alias", GOOD.replace("[\"dm\"]", "[\"Dm\"]")),
            ("line comment", GOOD.replace("\"#\"", "\"\"")),
            (
                "block comment",
                GOOD.replace("[\"<!--\", \"-->\"]", "[\"<!--\", \"\"]"),
            ),
            (
                "variant `demo` is repeated",
                GOOD.replace("\"demo_x\"", "\"demo\""),
            ),
            (
                "unknown variant",
                GOOD.replace("\"variant\": \"demo\" }]", "\"variant\": \"nope\" }]"),
            ),
            (
                "at least one",
                GOOD.replace(
                    "\"extensions\": [\"demo\"], \"names\": [\"Demofile\"], ",
                    "",
                ),
            ),
        ];
        for (expected, case) in cases {
            let error = check(&case).unwrap_err();
            assert!(
                error.contains(expected),
                "expected {expected:?}, got {error:?}\n{case}"
            );
        }
        assert!(
            check(&GOOD.replace("\"variants\": [{ \"id\": \"demo\", \"grammar\": \"rust\" }, { \"id\": \"demo_x\" }]", "\"variants\": []"))
                .unwrap_err()
                .contains("at least one variant")
        );
    }

    #[test]
    fn extensions_and_names_are_validated_and_normalized() {
        assert_eq!(normalize_extension("TSX").unwrap(), "tsx");
        assert_eq!(normalize_file_name("Makefile").unwrap(), "makefile");
        for bad in ["", ".rs", "a/b", "a\\b", "a b", "a*", "a?", "t\tab"] {
            assert!(normalize_extension(bad).is_err(), "{bad:?}");
        }
        for bad in ["", "  ", "a/b", "a\\b", "a\nb"] {
            assert!(normalize_file_name(bad).is_err(), "{bad:?}");
        }
        assert!(normalize_file_name("Dockerfile.dev").is_ok());
    }
}
