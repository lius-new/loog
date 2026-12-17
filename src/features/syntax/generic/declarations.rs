//! Local declaration context for the grammar-free scanner.
//!
//! These rules use the shape of a declaration and a small record of names
//! already declared in the text. Unresolved expressions still use the
//! ordinary lexical rules.

mod special;

use super::rules::Rules;
use crate::domain::language::declaration::{Assignment, Binding, EnumMembers, Fields};
use crate::features::highlighting::HighlightId as H;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Scope {
    #[default]
    Body,
    Fields,
    Interface,
    Enum,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hint {
    hash: u64,
    class: H,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Context {
    scopes: [Scope; 12],
    depth: u8,
    pending: Scope,
    parens: u8,
    hints: [Option<Hint>; 24],
    hint_next: u8,
    special: special::Context,
    pub expression: bool,
}

fn name_hash(word: &str) -> u64 {
    word.bytes().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    })
}

impl Context {
    fn scope(&self) -> Scope {
        self.depth
            .checked_sub(1)
            .and_then(|index| self.scopes.get(usize::from(index)).copied())
            .unwrap_or_default()
    }

    pub(super) fn begin_line(&mut self, rules: &Rules, line: &str) -> bool {
        rules.declaration.syntax.begin_line(self, line)
    }

    pub(super) fn punctuation(&mut self, ch: char) {
        match ch {
            '{' => {
                if let Some(scope) = self.scopes.get_mut(usize::from(self.depth)) {
                    *scope = self.pending;
                }
                self.depth = self.depth.saturating_add(1);
                self.pending = Scope::Body;
            }
            '}' => self.depth = self.depth.saturating_sub(1),
            '(' => self.parens = self.parens.saturating_add(1),
            ')' => {
                self.special.end_parens(self.parens);
                self.parens = self.parens.saturating_sub(1);
            }
            ';' => {
                self.special.end_statement(self.depth);
                self.pending = Scope::Body;
            }
            _ => {}
        }
    }

    pub(super) fn remember(&mut self, word: &str, class: H) {
        let hash = name_hash(word);
        if let Some(hint) = self
            .hints
            .iter_mut()
            .flatten()
            .find(|hint| hint.hash == hash)
        {
            hint.class = class;
            return;
        }
        self.hints[usize::from(self.hint_next)] = Some(Hint { hash, class });
        self.hint_next = (self.hint_next + 1) % self.hints.len() as u8;
    }

    fn known(&self, word: &str) -> Option<H> {
        let hash = name_hash(word);
        self.hints
            .iter()
            .flatten()
            .find(|hint| hint.hash == hash)
            .map(|hint| hint.class)
    }
}

fn words(source: &str) -> impl DoubleEndedIterator<Item = &str> {
    source
        .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
        .filter(|word| !word.is_empty())
}

fn statement(prefix: &str) -> &str {
    prefix.rsplit([';', '{', '}']).next().unwrap_or("").trim()
}

struct Word<'a> {
    line: &'a str,
    before: &'a str,
    prefix: &'a str,
    token: &'a str,
    tail: &'a str,
    last: &'a str,
    head: &'a str,
    upper: bool,
    key: bool,
    first: bool,
}

fn callable_declaration(word: &Word<'_>, rules: &Rules) -> Option<H> {
    let syntax = rules.declaration.syntax;
    let callable = rules.declaration.callable;
    let before = word.head;
    let tail = word.tail;
    if !tail.starts_with('(')
        && !(tail.starts_with('<') && tail.contains('('))
        && !(callable.bracket_type_arguments && tail.starts_with('[') && tail.contains('('))
    {
        return None;
    }
    let params = if tail.starts_with('(') {
        tail
    } else {
        &tail[tail.find('(').unwrap_or(0)..]
    };
    let after_params = params
        .char_indices()
        .scan(0_u16, |depth, (at, ch)| {
            if ch == '(' {
                *depth = depth.saturating_add(1);
            }
            if ch == ')' {
                *depth = depth.saturating_sub(1);
            }
            Some((at, ch, *depth))
        })
        .find(|&(_, ch, level)| ch == ')' && level == 0)
        .map(|(at, _, _)| params[at + 1..].trim_start());
    let last = words(before).next_back().unwrap_or("");
    if rules.has(&rules.declares, last) || matches!(last, "fun" | "def" | "func" | "function") {
        return Some(H::FUNCTION);
    }
    if callable.indirect_introducer
        && !before.contains(['=', '('])
        && words(before).any(|word| matches!(word, "fun" | "def" | "function"))
    {
        return Some(H::FUNCTION);
    }
    if syntax.constructor(word, after_params) {
        return Some(H::CONSTRUCTOR);
    }
    if callable.bare_body && before.is_empty() {
        return after_params
            .is_some_and(|tail| tail.starts_with(['{', ':']) || tail.starts_with("async"))
            .then_some(H::FUNCTION);
    }
    if callable.return_type {
        let typed = !before.contains(['=', ';', '(', ')'])
            && !before.starts_with("return ")
            && !before.starts_with("new ")
            && !before.ends_with("::")
            && !before.ends_with('.')
            && !before.is_empty()
            && (rules.has(&rules.types, last)
                || last.ends_with("_t")
                || before.ends_with(['>', '*', ']', '&', '?'])
                || last.chars().next().is_some_and(char::is_uppercase)
                || syntax.implicit_return_type(before));
        return typed.then_some(H::FUNCTION);
    }
    syntax.callable(word, after_params).then_some(H::FUNCTION)
}

fn assigned(after: &str) -> bool {
    let tail = after.trim_start();
    tail.starts_with(":=")
        || tail.starts_with("<-")
        || tail
            .strip_prefix('=')
            .is_some_and(|after| !after.starts_with(['=', '>']))
        || (tail.starts_with(':')
            && !tail.starts_with("::")
            && tail.contains('=')
            && !tail.contains("=>"))
}

fn binding_role(word: &Word<'_>, rules: &Rules) -> Option<H> {
    let prefix = word.head;
    let tail = word.tail;
    if !assigned(tail) && !tail.starts_with(';') || word.prefix.ends_with('.') {
        return None;
    }
    if prefix.contains(['=', '(', ')', ',', '['])
        || prefix.split("::").any(|part| part.contains(':'))
    {
        return None;
    }
    let binding = words(prefix)
        .filter(|&word| {
            matches!(
                word,
                "const" | "constexpr" | "static" | "let" | "var" | "val" | "local"
            )
        })
        .min_by_key(|word| !matches!(*word, "const" | "constexpr"))?;
    let uppercase_name = word.token.chars().any(char::is_uppercase)
        && word
            .token
            .chars()
            .all(|ch| ch.is_uppercase() || ch.is_ascii_digit() || ch == '_');
    if let Some(class) = rules
        .declaration
        .syntax
        .binding(word, binding, uppercase_name)
    {
        return Some(class);
    }
    match (rules.declaration.binding, binding) {
        (Binding::UppercaseConstants, "static") => None,
        (Binding::UppercaseConstants, "const") if !uppercase_name => Some(H::VARIABLE),
        (_, "constexpr" | "const") => Some(H::CONSTANT),
        (Binding::Variables | Binding::UppercaseConstants, _) => Some(H::VARIABLE),
        _ => None,
    }
}

fn enum_member(word: &Word<'_>, context: &Context, rules: &Rules) -> bool {
    let style = rules.declaration.enum_members;
    if style == EnumMembers::None || context.scope() != Scope::Enum {
        return false;
    }
    if style == EnumMembers::LineCases && word.last == "case" && word.tail.is_empty() {
        return true;
    }
    context.parens == 0
        && !rules.has(&rules.keywords, word.token)
        && (word.first
            || word.prefix.ends_with(['{', ','])
            || word.last == "case"
            || style == EnumMembers::SemicolonSeparated && word.prefix.ends_with(';'))
        && word.tail.starts_with(['(', '=', ',', ';', '}'])
}

fn field(word: &Word<'_>, context: &Context, params: bool, rules: &Rules) -> bool {
    if rules.declaration.fields == Fields::Callable {
        return word.first
            && word.tail.starts_with('(')
            && (matches!(context.scope(), Scope::Fields | Scope::Interface)
                || word
                    .tail
                    .rsplit_once(')')
                    .is_some_and(|(_, tail)| tail.trim_start().starts_with(':')));
    }
    if context.scope() != Scope::Fields {
        return false;
    }
    match rules.declaration.fields {
        Fields::LeadingName | Fields::Numbered => {
            !params
                && !rules.has(&rules.types, word.token)
                && if rules.declaration.fields == Fields::Numbered {
                    word.tail.starts_with('=')
                } else {
                    word.first && !word.tail.is_empty()
                }
        }
        Fields::Annotated => word.key && (word.first || word.last == "pub"),
        Fields::None | Fields::Callable => false,
    }
}

/// Classifies a lexical word only where the source gives a declaration cue.
pub(super) fn word(
    source: &str,
    at: usize,
    end: usize,
    rules: &Rules,
    context: &mut Context,
    params: bool,
) -> (Option<H>, bool) {
    let before = &source[..at];
    let token = &source[at..end];
    let prefix = before.trim_end();
    let tail = source[end..].trim_start();
    let word = Word {
        line: source.trim_start(),
        before,
        prefix,
        token,
        tail,
        last: words(prefix).next_back().unwrap_or(""),
        head: statement(before),
        upper: token.starts_with(char::is_uppercase),
        key: tail.starts_with(':') && !tail.starts_with("::"),
        first: prefix.is_empty(),
    };
    let syntax = rules.declaration.syntax;
    let call = callable_declaration(&word, rules);
    let role = role(&word, rules, context, params, call);
    if token == "enum" && rules.has(&rules.keywords, token) || syntax.opens_enum(&word) {
        context.pending = Scope::Enum;
    } else if matches!(token, "struct" | "message" | "oneof") && rules.has(&rules.keywords, token) {
        context.pending = Scope::Fields;
    } else if token == "interface" && rules.declaration.interface_signatures {
        context.pending = Scope::Interface;
    } else {
        syntax.record_declaration(&word, context);
    }
    syntax.record_role(&word, role, context);
    if let Some(class) = role
        && (class == H::CONSTANT && context.scope() == Scope::Enum
            || class == H::TYPE && matches!(word.last, "type" | "TYPE")
            || syntax.keep_hint(&word, context, class))
    {
        context.remember(token, class);
    }
    (
        role,
        call.is_some() || context.scope() == Scope::Interface && tail.starts_with('('),
    )
}

fn role(
    word: &Word<'_>,
    rules: &Rules,
    context: &Context,
    params: bool,
    declaration: Option<H>,
) -> Option<H> {
    let syntax = rules.declaration.syntax;
    if declaration == Some(H::CONSTRUCTOR) {
        return declaration;
    }
    if enum_member(word, context, rules) {
        return Some(H::CONSTANT);
    }
    if let Some(class) = syntax.contextual_word(word, context) {
        return Some(class);
    }
    if rules.has(&rules.keywords, word.token) {
        return None;
    }
    if let Some(class) = context.known(word.token)
        && (class == H::TYPE && word.tail.starts_with(['.', '['])
            || class == H::CONSTANT && !word.prefix.ends_with('.')
            || syntax.use_hint(word, class))
    {
        return Some(class);
    }
    if let Some(class) = syntax.before_binding(word).or(declaration) {
        return Some(class);
    }
    if !params && let Some(binding) = binding_role(word, rules) {
        return Some(binding);
    }
    if rules
        .declaration
        .module_declarations
        .iter()
        .any(|introducer| introducer == word.last)
    {
        return Some(H::MODULE);
    }
    if field(word, context, params, rules) {
        return Some(H::PROPERTY);
    }
    let assignment = rules.declaration.assignment;
    if assignment != Assignment::None && word.first && assigned(word.tail) {
        return Some(
            if assignment == Assignment::CapitalizedConstant && word.upper {
                H::CONSTANT
            } else {
                H::VARIABLE
            },
        );
    }
    if rules.declaration.trailing_lambda
        && (word.last == "def" || word.tail.starts_with('{') && word.prefix.ends_with(['=', '(']))
    {
        return Some(H::FUNCTION);
    }
    if let Some(class) = syntax.classify(word, context, rules, params) {
        return Some(class);
    }
    (params && (word.key && !word.upper || syntax.parameter(word))).then_some(H::VARIABLE_PARAMETER)
}
