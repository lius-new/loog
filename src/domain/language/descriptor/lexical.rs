use crate::domain::language::descriptor::plain_char;
use serde::Deserialize;

/// Rules for token boundaries and literal delimiters in the code scanner.
#[derive(Debug, Default, Deserialize, Clone, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Lexical {
    /// Additional punctuation allowed inside a name. `$` may also start a name.
    pub identifier_char: Option<char>,
    /// A single trailing name marker, provided it is not part of an operator.
    pub identifier_suffixes: Vec<char>,
    /// Complete lines that mark the end of code.
    pub end_of_code: Vec<String>,
    /// Additional comment characters, only at the start of a line or after whitespace.
    pub spaced_line_comments: Vec<char>,
    /// Documentation markers after the line comment introducer and optional whitespace.
    pub doc_line_markers: Vec<char>,
    pub string_continuation: Option<StringContinuation>,
    pub raw_quotes: Option<RawQuotes>,
    pub named_raw_string: Option<NamedRawString>,
    /// Doubled-quote strings where three quotes or a quote pair before a dollar
    /// sign or backslash escape the closer.
    pub escaped_indented_string: bool,
    pub delimited_literals: Option<DelimitedLiterals>,
    /// A fixed prefix that makes the rest of the line a string.
    pub line_string: Option<String>,
    /// A string surrounded by equally long runs of backticks.
    pub backtick_runs: bool,
    pub single_quote_interpolation: bool,
    /// Bare heredoc names of any case with a closer occupying its own line.
    pub whole_line_heredoc: bool,
    pub number: NumberSyntax,
    /// An apostrophe-prefixed name such as 'a is a type variable.
    pub quoted_type_variables: bool,
    /// Numbered $0 names are positional parameters.
    pub numbered_parameters: bool,
    pub private_field: Option<char>,
    pub spread_operator: Option<String>,
    /// Classify names before a colon in context, including at the start of a line.
    pub contextual_keys: bool,
    /// Options prefixed by a hyphen that are operators.
    pub option_operators: Vec<String>,
    /// The same, including c and i prefixes for case variants.
    pub case_variant_operators: Vec<String>,
    /// Directives in which a tilde or tilde-asterisk introduces a regular expression.
    pub regex_directives: Vec<String>,
    /// Unquoted path and host arguments stay plain in directive files.
    pub bare_path_arguments: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StringContinuation {
    Backslash,
    /// Backslash at the end and a backslash after the next line's indentation.
    Gap,
    /// Also accepts a backslash and z followed by optional whitespace.
    BackslashOrWhitespaceEscape,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RawQuotes {
    pub prefixes: Vec<String>,
    pub regex_prefixes: Vec<String>,
    pub hashes: RawQuoteHashes,
    pub single_quotes: bool,
    pub triple_quotes: bool,
    pub escape: RawQuoteEscape,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RawQuoteHashes {
    #[default]
    None,
    Optional,
    Required,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RawQuoteEscape {
    #[default]
    None,
    Backslash,
    BackslashWithHashes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NamedRawString {
    /// R"name(...)name", with optional encoding prefix.
    Parenthesized,
    /// {name|...|name}.
    BarDelimited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DelimitedLiterals {
    /// A tilde, sigil name, delimited body and trailing flags.
    TildeSigils,
    /// qr, m and s before regex delimiters.
    MatchOperators,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NumberSyntax {
    pub leading_decimal: bool,
    pub trailing_decimal: bool,
    pub digit_separator: Option<char>,
    /// Separator between a numeric radix and its digits, as in 16#FF.
    pub radix_separator: Option<char>,
    /// Keep digits in an unquoted hyphenated value such as utf-8.
    pub hyphenated_words: bool,
}

impl Lexical {
    pub(super) fn validate(&self) -> Result<(), String> {
        if self
            .identifier_char
            .is_some_and(|ch| !matches!(ch, '.' | '$'))
        {
            return Err("highlight lexical identifier_char must be `.` or `$`".into());
        }
        if self.identifier_suffixes.len() > 2
            || self
                .identifier_suffixes
                .iter()
                .any(|ch| !matches!(ch, '!' | '?'))
        {
            return Err("highlight lexical identifier_suffixes must use `!` or `?`".into());
        }
        for (what, chars) in [
            ("spaced_line_comments", self.spaced_line_comments.as_slice()),
            ("doc_line_markers", self.doc_line_markers.as_slice()),
            ("private_field", self.private_field.as_slice()),
            (
                "number digit_separator",
                self.number.digit_separator.as_slice(),
            ),
            (
                "number radix_separator",
                self.number.radix_separator.as_slice(),
            ),
        ] {
            if chars.len() > 8 || !chars.iter().all(|c| c.is_ascii() && plain_char(*c)) {
                return Err(format!(
                    "highlight lexical {what} must be ASCII punctuation"
                ));
            }
        }
        for (what, marker) in [
            ("line_string", &self.line_string),
            ("spread_operator", &self.spread_operator),
        ] {
            if let Some(marker) = marker
                && (marker.is_empty()
                    || marker.len() > 8
                    || !marker.chars().all(|c| c.is_ascii() && plain_char(c)))
            {
                return Err(format!(
                    "highlight lexical {what} must be 1–8 ASCII punctuation characters"
                ));
            }
        }
        if let Some(raw) = &self.raw_quotes {
            let prefixes = raw.prefixes.iter().chain(&raw.regex_prefixes);
            if !(1..=8).contains(&prefixes.clone().count())
                || !prefixes
                    .clone()
                    .all(|p| p.len() <= 8 && p.bytes().all(|b| b.is_ascii_alphabetic()))
                || raw.hashes != RawQuoteHashes::Required && prefixes.clone().any(String::is_empty)
            {
                return Err("highlight lexical raw_quotes needs 1–8 alphabetic prefixes; an empty prefix requires hashes".into());
            }
        }
        Ok(())
    }
}
