//! What a language description says, compiled for the scan, and the state a
//! scan carries from one line to the next.
use super::declarations;
use crate::domain::language::declaration::Declaration;
use crate::domain::language::{AtName, Comments, Descriptor, Family, Highlight, Lexical, Sigil};
use crate::features::highlighting::HighlightId as H;
use std::collections::HashSet;
use std::sync::{Arc, LazyLock};

/// Words that rarely appear in prose, so they are safe to colour in code.
pub(crate) const KEYWORDS: &[&str] = &[
    "if",
    "else",
    "elif",
    "for",
    "while",
    "do",
    "return",
    "break",
    "continue",
    "switch",
    "case",
    "match",
    "fn",
    "func",
    "function",
    "def",
    "lambda",
    "class",
    "struct",
    "enum",
    "impl",
    "trait",
    "interface",
    "let",
    "const",
    "var",
    "static",
    "pub",
    "public",
    "private",
    "protected",
    "import",
    "export",
    "use",
    "mod",
    "namespace",
    "async",
    "await",
    "yield",
    "try",
    "catch",
    "finally",
    "throw",
    "throws",
    "raise",
];
pub(crate) const CONSTANTS: &[&str] = &[
    "true",
    "false",
    "null",
    "nil",
    "None",
    "True",
    "False",
    "undefined",
];
pub(crate) const QUOTES: [char; 3] = ['"', '\'', '`'];

/// Words after which the name that follows is a type, in any language.
pub(crate) const TYPE_INTRODUCERS: &[&str] = &[
    "class",
    "struct",
    "enum",
    "interface",
    "trait",
    "type",
    "union",
    "protocol",
    "object",
    "record",
    "impl",
    "typealias",
    "actor",
    "extension",
    "newtype",
    "data",
    "typedef",
    "abstract",
    "message",
    "service",
    "module",
];

/// Languages whose words are data or prose, not keywords.
///
/// COMPAT(generic-highlight-name-list): descriptions written before the
/// `family` field existed name data languages without saying so; for these
/// names a description that lists no words gets none, as it always did.
/// Retained because installed extension descriptions may still rely on it;
/// replaced by `family` and explicit word lists; no removal version is
/// scheduled.
const WITHOUT_WORDS: &[&str] = &[
    "markdown", "json", "jsonc", "toml", "yaml", "ini", "html", "css", "xml",
];

pub(super) type Set = HashSet<String>;

/// A description compiled for scanning.
#[derive(Debug)]
pub(crate) struct Rules {
    pub family: Family,
    pub declaration: Declaration,
    pub lexical: Lexical,
    pub line_comment: Option<String>,
    pub block_comment: Option<(String, String)>,
    pub nested: bool,
    pub docs: Vec<String>,
    pub quotes: Vec<char>,
    pub multi: Vec<char>,
    pub triple: bool,
    pub long: Vec<(String, String)>,
    pub interpolation: Vec<String>,
    pub interpolation_prefix: Vec<char>,
    pub numbers: bool,
    pub ci: bool,
    pub keywords: Set,
    pub constants: Set,
    pub types: Set,
    pub functions: Set,
    pub selves: Set,
    pub declares: Set,
    pub modules: Set,
    pub at: Option<AtName>,
    pub sigils: Vec<Sigil>,
    pub macros: bool,
    pub attributes: bool,
    pub lifetimes: bool,
    pub bare_functions: bool,
    pub keys: bool,
    pub directives: bool,
    pub scalars: bool,
    pub labels: bool,
    pub upper_variables: bool,
    pub dashed_names: bool,
    pub plain_words: bool,
    pub heredocs: bool,
    pub percent_literals: bool,
    pub pod: bool,
    pub raw_single: bool,
    pub raw_strings: Vec<char>,
    pub quoted_keys: bool,
    pub statement_keys: bool,
    pub capital_types: bool,
    pub java_type_positions: bool,
    pub options: bool,
    pub line_attribute: Option<char>,
    pub backslash_commands: bool,
    pub hash_commands: bool,
    pub equals_headings: bool,
    pub preprocessor: bool,
    pub regex: bool,
    pub symbols: bool,
}

fn set(given: &Option<Vec<String>>, ci: bool, builtin: &[&str], off: bool) -> Set {
    let fold = |w: &str| if ci { w.to_lowercase() } else { w.to_owned() };
    match given {
        Some(list) => list.iter().map(|w| fold(w)).collect(),
        None if off => Set::new(),
        None => builtin.iter().map(|w| fold(w)).collect(),
    }
}

impl Rules {
    /// Whether a string opened by `quote` has no backslash escapes.
    pub(crate) fn raw_quote(&self, quote: char) -> bool {
        (quote == '\'' && self.raw_single) || self.raw_strings.contains(&quote)
    }

    pub(crate) fn new(name: &str, comments: &Comments, hl: &Highlight) -> Self {
        let ci = hl.case_insensitive.unwrap_or(false);
        let family = hl.family;
        let words_off = family != Family::Code || WITHOUT_WORDS.contains(&name);
        let none = |list: &Option<Vec<String>>| set(list, ci, &[], true);
        Self {
            family,
            declaration: hl.declaration.clone(),
            lexical: hl.lexical.clone(),
            line_comment: comments.line.clone(),
            block_comment: comments.block.clone().map(|[open, close]| (open, close)),
            nested: hl.nested_comments.unwrap_or(false),
            docs: hl.doc_comments.clone().unwrap_or_default(),
            quotes: hl.strings.clone().unwrap_or_else(|| QUOTES.to_vec()),
            multi: hl.multiline_strings.clone().unwrap_or_default(),
            triple: hl.triple_quotes.unwrap_or(false),
            long: hl
                .long_strings
                .iter()
                .flatten()
                .map(|[open, close]| (open.clone(), close.clone()))
                .collect(),
            interpolation: hl.interpolation.clone().unwrap_or_default(),
            interpolation_prefix: hl.interpolation_prefix.clone().unwrap_or_default(),
            numbers: hl.numbers.unwrap_or(true),
            ci,
            keywords: set(&hl.keywords, ci, KEYWORDS, words_off),
            constants: set(&hl.constants, ci, CONSTANTS, words_off),
            types: none(&hl.types),
            functions: none(&hl.functions),
            selves: none(&hl.selves),
            declares: none(&hl.declares),
            modules: none(&hl.modules),
            at: hl.at,
            sigils: hl.sigils.clone().unwrap_or_default(),
            macros: hl.macros.unwrap_or(false),
            attributes: hl.attributes.unwrap_or(false),
            lifetimes: hl.lifetimes.unwrap_or(false),
            bare_functions: hl.bare_functions.unwrap_or(false),
            keys: hl.keys.unwrap_or(false),
            directives: hl.directives.unwrap_or(false),
            scalars: hl.scalars.unwrap_or(false),
            labels: hl.labels.unwrap_or(false),
            upper_variables: hl.upper_variables.unwrap_or(false),
            dashed_names: hl.dashed_names.unwrap_or(false),
            plain_words: hl.plain_words.unwrap_or(false),
            heredocs: hl.heredocs.unwrap_or(false),
            percent_literals: hl.percent_literals.unwrap_or(false),
            pod: hl.pod.unwrap_or(false),
            raw_single: hl.raw_single_quotes.unwrap_or(false),
            raw_strings: hl.raw_strings.clone().unwrap_or_default(),
            quoted_keys: hl.quoted_keys.unwrap_or(false),
            statement_keys: hl.statement_keys.unwrap_or(false),
            capital_types: hl.capital_types.unwrap_or(true),
            java_type_positions: hl.java_type_positions.unwrap_or(false),
            options: hl.options.unwrap_or(false),
            line_attribute: hl.line_attribute,
            backslash_commands: hl.backslash_commands.unwrap_or(false),
            hash_commands: hl.hash_commands.unwrap_or(false),
            equals_headings: hl.equals_headings.unwrap_or(false),
            preprocessor: hl.preprocessor.unwrap_or(false),
            regex: hl.regex.unwrap_or(false),
            symbols: hl.symbols.unwrap_or(true),
        }
    }

    pub(super) fn has(&self, words: &Set, word: &str) -> bool {
        if self.ci {
            words.contains(&word.to_lowercase())
        } else {
            words.contains(word)
        }
    }
}

/// The built-in descriptions, compiled once: `(names, rules)`.
static BUILTIN: LazyLock<Vec<(Vec<String>, Arc<Rules>)>> = LazyLock::new(|| {
    crate::domain::language::fallback::DESCRIPTIONS
        .iter()
        .filter_map(|(_, json)| Descriptor::parse(json).ok())
        .map(|d| {
            let mut names = vec![d.name.clone()];
            names.extend(d.aliases.iter().cloned());
            names.extend(d.highlight.embedded_aliases.iter().flatten().cloned());
            (
                names,
                Arc::new(Rules::new(&d.name, &d.comments, &d.highlight)),
            )
        })
        .collect()
});

/// The rules of a built-in language by name or alias, for code embedded in
/// another language (a script in HTML, a fenced block in Markdown).
pub(super) fn builtin(name: &str) -> Option<Arc<Rules>> {
    let name = name.to_ascii_lowercase();
    BUILTIN
        .iter()
        .find(|(names, _)| names.iter().any(|n| *n == name))
        .map(|(_, rules)| rules.clone())
}

/// Index of a built-in language, as the state remembers it.
pub(super) fn builtin_index(name: &str) -> Option<u16> {
    let name = name.to_ascii_lowercase();
    BUILTIN
        .iter()
        .position(|(names, _)| names.iter().any(|n| *n == name))
        .map(|i| i as u16)
}

pub(super) fn builtin_at(index: u16) -> Option<Arc<Rules>> {
    BUILTIN.get(index as usize).map(|(_, rules)| rules.clone())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RawDelimiter {
    HashQuote { quote: char, copies: u8 },
    Named { lead: char, tail: char },
}

/// Where a code scan stands inside a construct that spans lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Inner {
    #[default]
    Normal,
    Comment {
        depth: u8,
        doc: bool,
    },
    Str {
        quote: char,
        triple: bool,
        interpolate: bool,
    },
    Long(u8),
    /// A YAML block scalar: lines indented deeper than this are text.
    Scalar(u16),
    /// Perl's documentation lines, until one starting with `=cut`.
    Pod,
    /// Literal text beyond Perl's end-of-program marker.
    PlainData,
    NixString,
    RawString {
        delimiter: RawDelimiter,
        hash: u32,
        len: u8,
        class: H,
    },
    /// A here-document: the word that ends it (a hash and its length), whether
    /// the closing line may be indented, and whether `$name` and `#{}` expand.
    Heredoc {
        hash: u32,
        len: u8,
        indented: bool,
        expands: bool,
    },
}

/// Where a language's own structure stands across lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Outer {
    #[default]
    Plain,
    /// Inside `<!-- -->`.
    Comment,
    /// Inside a tag whose `>` has not come yet.
    Tag(super::markup::Tag),
    Embedded(super::markup::Embedded),
    Cdata,
    Doctype {
        subset: bool,
    },
    /// Inside a fenced code block; `lang` is a built-in language plus one.
    Fence {
        ch: char,
        len: u8,
        lang: u16,
    },
    RstDirective {
        indent: u16,
        lang: u16,
        options: bool,
        content: u16,
    },
    RstComment(u16),
    LatexCode {
        minted: bool,
        lang: u16,
    },
    DiffPrelude,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct State {
    pub outer: Outer,
    pub embedded_outer: Outer,
    pub inner: Inner,
    pub code: declarations::Context,
    /// Depth of the parentheses of a declaration's parameters.
    pub params: u8,
    /// Depth of braces in a stylesheet, and which of them hold declarations.
    pub depth: u8,
    pub kinds: u8,
}

impl State {
    /// The state at the first byte of a document. A Markdown document may open
    /// with front matter, which `kinds == 1` announces until its first line is read.
    pub fn start(family: Family) -> State {
        State {
            kinds: u8::from(family == Family::Markdown),
            ..State::default()
        }
    }
}
