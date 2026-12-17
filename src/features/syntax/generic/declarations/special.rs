//! Declaration forms that need their own lookaround or state.

use super::{Context as ScannerContext, Scope, Word, assigned, words};
use crate::domain::language::declaration::Syntax;
use crate::features::highlighting::HighlightId as H;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Context {
    group: Option<(u8, H)>,
    typedef_depth: Option<u8>,
    make_text: bool,
    query: bool,
    label_line: bool,
    label_continues: bool,
}

impl Context {
    pub(super) fn end_parens(&mut self, parens: u8) {
        if self.group.is_some_and(|(depth, _)| depth == parens) {
            self.group = None;
        }
    }

    pub(super) fn end_statement(&mut self, depth: u8) {
        if self.typedef_depth == Some(depth) {
            self.typedef_depth = None;
        }
        self.query = false;
    }
}

impl Syntax {
    pub(super) fn begin_line(self, scanner: &mut ScannerContext, line: &str) -> bool {
        match self {
            Self::Dockerfile => {
                let instruction = line.split_whitespace().next().unwrap_or("");
                let state = &mut scanner.special;
                state.label_line =
                    state.label_continues || instruction.eq_ignore_ascii_case("label");
                state.label_continues = state.label_line && line.trim_end().ends_with('\\');
            }
            Self::Make => {
                let first = line.split_whitespace().next();
                if first == Some("endef") {
                    scanner.special.make_text = false;
                } else if scanner.special.make_text {
                    return false;
                } else if first == Some("define") {
                    scanner.special.make_text = true;
                }
            }
            Self::Java => {
                // An explicit single-type import is evidence for a static receiver.
                if let Some(name) = line
                    .trim()
                    .strip_prefix("import ")
                    .filter(|name| !name.starts_with("static "))
                    .and_then(|name| name.strip_suffix(';'))
                    .and_then(|name| name.rsplit('.').next())
                    .filter(|name| name.starts_with(char::is_uppercase))
                {
                    scanner.remember(name, H::TYPE);
                }
            }
            _ => {}
        }
        true
    }

    pub(super) fn constructor(self, word: &Word<'_>, after_params: Option<&str>) -> bool {
        word.upper
            && match self {
                Self::Cpp => words(word.head).last() == Some("explicit"),
                Self::Java => {
                    words(word.head).all(|word| matches!(word, "public" | "protected" | "private"))
                        && after_params.is_some_and(|after| {
                            after.starts_with('{') || after.starts_with("throws ")
                        })
                }
                _ => false,
            }
    }

    pub(super) fn implicit_return_type(self, before: &str) -> bool {
        matches!(self, Self::C | Self::Cpp) && before.ends_with("string_view")
    }

    pub(super) fn callable(self, word: &Word<'_>, after_params: Option<&str>) -> bool {
        match self {
            Self::Erlang => {
                word.head.is_empty()
                    && after_params
                        .is_some_and(|tail| tail.starts_with("->") || tail.starts_with("when "))
            }
            Self::Lua => word.head.starts_with("function "),
            Self::Julia => {
                after_params.is_some_and(|tail| tail.starts_with('='))
                    && (word.head.is_empty() || word.head.ends_with('.'))
            }
            _ => false,
        }
    }

    pub(super) fn binding(self, word: &Word<'_>, binding: &str, uppercase_name: bool) -> Option<H> {
        match self {
            Self::Java
                if binding == "static"
                    && uppercase_name
                    && words(word.head).any(|word| word == "final") =>
            {
                Some(H::CONSTANT)
            }
            Self::Zig
                if binding == "const"
                    && word.tail.strip_prefix('=').is_some_and(|rest| {
                        matches!(
                            words(rest).next(),
                            Some("struct" | "enum" | "union" | "opaque")
                        )
                    }) =>
            {
                Some(H::TYPE)
            }
            _ => None,
        }
    }

    pub(super) fn opens_enum(self, word: &Word<'_>) -> bool {
        match self {
            Self::ObjectiveC => matches!(word.token, "NS_ENUM" | "NS_OPTIONS"),
            Self::Zig => word.token == "error" && word.tail.starts_with('{'),
            _ => false,
        }
    }

    pub(super) fn record_declaration(self, word: &Word<'_>, scanner: &mut ScannerContext) {
        match self {
            Self::C if word.token == "typedef" => {
                scanner.special.typedef_depth = Some(scanner.depth)
            }
            Self::Go if word.tail.starts_with('(') => {
                let class = match word.token {
                    "const" => H::CONSTANT,
                    "var" => H::VARIABLE,
                    _ => return,
                };
                scanner.special.group = Some((scanner.parens.saturating_add(1), class));
            }
            _ => {}
        }
    }

    pub(super) fn record_role(
        self,
        word: &Word<'_>,
        role: Option<H>,
        scanner: &mut ScannerContext,
    ) {
        if self == Self::Csharp && word.token == "from" && role == Some(H::KEYWORD) {
            scanner.special.query = true;
        }
    }

    pub(super) fn keep_hint(self, word: &Word<'_>, scanner: &ScannerContext, class: H) -> bool {
        self == Self::Go && class == H::PROPERTY && scanner.scope() == Scope::Fields && word.first
    }

    pub(super) fn use_hint(self, word: &Word<'_>, class: H) -> bool {
        self == Self::Go && class == H::PROPERTY && word.prefix.ends_with('.')
    }

    pub(super) fn contextual_word(self, word: &Word<'_>, scanner: &ScannerContext) -> Option<H> {
        match self {
            Self::Java if word.token == "when" && word.line.starts_with("case ") => {
                Some(H::KEYWORD)
            }
            Self::Csharp if csharp_query(word, scanner.special.query) => Some(H::KEYWORD),
            Self::Julia
                if word.token == "type" && matches!(word.last, "abstract" | "primitive") =>
            {
                Some(H::KEYWORD)
            }
            Self::TypeScript if word.token == "type" && word.last == "import" => Some(H::KEYWORD),
            Self::Dockerfile if scanner.special.label_line && word.tail.starts_with('=') => {
                Some(H::PROPERTY)
            }
            _ => None,
        }
    }

    pub(super) fn before_binding(self, word: &Word<'_>) -> Option<H> {
        (self == Self::Julia && word.last == "macro").then_some(H::FUNCTION_MACRO)
    }

    pub(super) fn parameter(self, word: &Word<'_>) -> bool {
        match self {
            Self::Erlang => word.upper,
            Self::Julia => word.tail.starts_with("::"),
            _ => false,
        }
    }

    pub(super) fn classify(
        self,
        word: &Word<'_>,
        scanner: &ScannerContext,
        rules: &super::Rules,
        params: bool,
    ) -> Option<H> {
        match self {
            Self::C => c(word, scanner, rules),
            Self::Cpp => cpp(word),
            Self::Csharp => csharp(word, rules),
            Self::Go => go(word, scanner),
            Self::TypeScript => typescript(word, scanner, params),
            Self::Cmake => cmake(word),
            Self::Dockerfile => dockerfile(word),
            Self::Swift => swift(word),
            Self::ObjectiveC => objc(word),
            Self::Julia => julia(word, scanner),
            Self::Erlang => erlang(word),
            Self::Ocaml => ocaml(word),
            Self::Haskell => haskell(word),
            Self::Rust => rust(word),
            Self::Scala => scala(word),
            Self::Sql => sql(word, scanner),
            Self::R => r(word),
            Self::Elixir => elixir(word),
            Self::Dart => dart(word, scanner.expression),
            Self::Java => typed_binding(word, rules),
            Self::Lua
                if word.line.starts_with("local ")
                    && !word.prefix.contains('=')
                    && word.tail.starts_with([',', '=']) =>
            {
                Some(H::VARIABLE)
            }
            Self::Php
                if word.prefix.ends_with("::") && word.upper && !word.tail.starts_with('(') =>
            {
                Some(H::CONSTANT)
            }
            Self::Fish
                if ((words(word.head).next() == Some("set") && !word.before.contains('$'))
                    || word.last == "for" && words(word.head).next() == Some("for"))
                    && !word.tail.starts_with('-')
                    && !word.prefix.ends_with('-') =>
            {
                Some(H::VARIABLE)
            }
            _ => None,
        }
    }
}

fn csharp_query(word: &Word<'_>, query: bool) -> bool {
    word.token == "from"
        && (word.first || word.head.starts_with("return "))
        && word.tail.contains(" in ")
        || query
            && matches!(
                word.token,
                "orderby" | "select" | "descending" | "ascending"
            )
}

fn typed_binding(word: &Word<'_>, rules: &super::Rules) -> Option<H> {
    (!word.head.contains(['=', '(']) && rules.has(&rules.types, word.last) && assigned(word.tail))
        .then_some(H::VARIABLE)
}

fn arrow_member(word: &Word<'_>) -> bool {
    word.prefix.ends_with("->") && !word.tail.starts_with('(')
}

fn c(word: &Word<'_>, scanner: &ScannerContext, rules: &super::Rules) -> Option<H> {
    if arrow_member(word) {
        Some(H::PROPERTY)
    } else if scanner.special.typedef_depth == Some(scanner.depth)
        && word.prefix.ends_with('}')
        && word.tail.starts_with(';')
    {
        Some(H::TYPE)
    } else {
        typed_binding(word, rules)
    }
}

fn cpp(word: &Word<'_>) -> Option<H> {
    if arrow_member(word) {
        Some(H::PROPERTY)
    } else if word.prefix.ends_with("[[") {
        Some(H::ATTRIBUTE)
    } else if word.prefix.ends_with("::")
        && !word.head.starts_with("using ")
        && word
            .tail
            .starts_with(|ch: char| ch.is_alphabetic() || ch == '_')
    {
        Some(H::TYPE)
    } else {
        None
    }
}

fn csharp(word: &Word<'_>, rules: &super::Rules) -> Option<H> {
    if word.prefix.ends_with("[[") || word.prefix == "[" && word.tail.starts_with([']', '(']) {
        Some(H::ATTRIBUTE)
    } else {
        (word.tail.starts_with("=>") && rules.has(&rules.types, word.last)).then_some(H::PROPERTY)
    }
}

fn go(word: &Word<'_>, scanner: &ScannerContext) -> Option<H> {
    if word.first
        && let Some((depth, role)) = scanner.special.group
        && depth == scanner.parens
    {
        return Some(role);
    }
    if word.tail.starts_with(":=") {
        return Some(H::VARIABLE);
    }
    let type_parameter = word.prefix.ends_with(['[', ','])
        && (word.head.starts_with("func ") || word.head.starts_with("type "))
        && word
            .head
            .rfind('[')
            .is_some_and(|open| !word.head[open..].contains(']'))
        && word
            .tail
            .split(']')
            .next()
            .is_some_and(|bound| !bound.contains(['{', '(']));
    (type_parameter || word.prefix.ends_with("[]") && word.tail.starts_with('[')).then_some(H::TYPE)
}

fn typescript(word: &Word<'_>, scanner: &ScannerContext, params: bool) -> Option<H> {
    if word.tail.starts_with("?:") && scanner.scope() == Scope::Interface && !params {
        Some(H::PROPERTY)
    } else {
        (word.tail.starts_with('=')
            && word
                .head
                .rfind('<')
                .is_some_and(|open| !word.head[open..].contains('>')))
        .then_some(H::TYPE)
    }
}

fn cmake(word: &Word<'_>) -> Option<H> {
    let start = word.line.split([' ', '(']).next().unwrap_or("");
    if word.tail.starts_with('(')
        || matches!(start, "function" | "macro") && word.prefix.ends_with('(')
    {
        Some(H::FUNCTION)
    } else {
        (matches!(start, "set" | "option") && word.prefix.ends_with('(')).then_some(H::VARIABLE)
    }
}

fn dockerfile(word: &Word<'_>) -> Option<H> {
    let start = word.line.split([' ', '(']).next().unwrap_or("");
    (matches!(start, "ENV" | "ARG") && start == word.last).then_some(H::VARIABLE)
}

fn swift(word: &Word<'_>) -> Option<H> {
    if word.upper && word.tail.starts_with('(') {
        Some(H::CONSTRUCTOR)
    } else {
        (word.upper
            && (word.prefix.ends_with(':')
                || word.prefix.ends_with('[') && word.head.contains(':')))
        .then_some(H::TYPE)
    }
}

fn objc(word: &Word<'_>) -> Option<H> {
    if word.line.starts_with("@property") && word.tail.starts_with(';') {
        Some(H::PROPERTY)
    } else if (word.line.starts_with("+ (") || word.line.starts_with("- ("))
        && word.prefix.ends_with(')')
        || word.key
            && word
                .prefix
                .rfind(']')
                .zip(word.prefix.rfind('['))
                .is_some_and(|(close, open)| close > open)
    {
        Some(H::FUNCTION_METHOD)
    } else {
        None
    }
}

fn julia(word: &Word<'_>, scanner: &ScannerContext) -> Option<H> {
    if word.prefix.ends_with("::") {
        Some(H::TYPE)
    } else {
        (word.tail.starts_with("::") && !word.upper).then_some(if scanner.parens > 0 {
            H::VARIABLE_PARAMETER
        } else {
            H::PROPERTY
        })
    }
}

fn erlang(word: &Word<'_>) -> Option<H> {
    if word.line.starts_with("-module(") && word.prefix.ends_with('(') {
        Some(H::MODULE)
    } else if word.line.starts_with("-export(") && word.tail.starts_with('/') {
        Some(H::FUNCTION)
    } else {
        (word.line.starts_with("-type ") && word.last == "type").then_some(H::TYPE)
    }
}

fn r(word: &Word<'_>) -> Option<H> {
    if word.tail.strip_prefix("<-").is_some_and(|rest| {
        let body = rest.trim_start();
        body.starts_with("function") || body.starts_with("\\(")
    }) {
        Some(H::FUNCTION)
    } else {
        word.prefix.ends_with('$').then_some(H::PROPERTY)
    }
}

fn sql(word: &Word<'_>, scanner: &ScannerContext) -> Option<H> {
    (word.last.eq_ignore_ascii_case("TYPE")
        && word.head.to_ascii_lowercase().starts_with("create type")
        || !word.first && scanner.known(word.token) == Some(H::TYPE))
    .then_some(H::TYPE)
}

fn ocaml(word: &Word<'_>) -> Option<H> {
    if word.prefix.trim_start().starts_with("type ") && word.tail.starts_with('=')
        || word.prefix.ends_with(':')
    {
        Some(H::TYPE)
    } else if word.upper
        && (word.prefix.ends_with('|')
            || word.line.starts_with("type ") && word.prefix.ends_with('='))
    {
        Some(H::CONSTRUCTOR)
    } else if word.key
        && !word.prefix.ends_with('(')
        && (word.first || word.prefix.ends_with("mutable"))
    {
        Some(H::PROPERTY)
    } else {
        (matches!(word.last, "let" | "rec") && !word.tail.starts_with('=')
            || word.last == "rec"
            || word.prefix.ends_with("->") && word.tail.starts_with('('))
        .then_some(H::FUNCTION)
    }
}

fn haskell(word: &Word<'_>) -> Option<H> {
    if word.upper && word.line.starts_with("data ") && word.prefix.ends_with('=') {
        Some(H::CONSTRUCTOR)
    } else if word.tail.starts_with("::") && word.prefix.ends_with(['{', ',']) {
        Some(H::PROPERTY)
    } else {
        let binding = matches!(
            words(word.line).next(),
            Some("data" | "newtype" | "type" | "module" | "import" | "class" | "instance")
        );
        (!word.upper
            && (word.prefix.ends_with('.') && word.tail.starts_with('(')
                || word.first
                    && !binding
                    && !word.tail.starts_with(['=', ':', ')'])
                    && word
                        .tail
                        .starts_with(|ch: char| ch.is_alphanumeric() || ch == '(')))
        .then_some(H::FUNCTION)
    }
}

fn rust(word: &Word<'_>) -> Option<H> {
    if word.last == "macro_rules" && word.prefix.ends_with('!') {
        Some(H::FUNCTION_MACRO)
    } else {
        (word.prefix.ends_with("::") && word.upper && word.tail.starts_with('('))
            .then_some(H::CONSTRUCTOR)
    }
}

fn scala(word: &Word<'_>) -> Option<H> {
    (word.key
        && word.head.starts_with("def ")
        && word
            .prefix
            .rfind('(')
            .is_some_and(|open| !word.prefix[open..].contains(')')))
    .then_some(H::VARIABLE_PARAMETER)
}

fn elixir(word: &Word<'_>) -> Option<H> {
    if matches!(word.last, "type" | "typep" | "opaque") && word.line.starts_with('@') {
        Some(H::TYPE)
    } else {
        (word.key && word.prefix.contains('{')).then_some(H::PROPERTY)
    }
}

fn dart(word: &Word<'_>, expression: bool) -> Option<H> {
    if word.head.starts_with("factory ") && word.prefix.ends_with('.') {
        Some(H::CONSTRUCTOR)
    } else {
        (expression
            && !word.upper
            && !word.prefix.ends_with('.')
            && !word.tail.starts_with(['(', ':']))
        .then_some(H::VARIABLE)
    }
}
