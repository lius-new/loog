//! Conditions: the `when` of a rule.
//!
//! ```text
//! expr  = or
//! or    = and { "||" and }
//! and   = unary { "&&" unary }
//! unary = "!" unary | "(" expr ")" | test
//! test  = name | name ("==" | "!=") value | name "in" "[" value { "," value } "]"
//! ```
//!
//! A name is a scope on the focus path, `scope.fact`, or a global fact.

use std::fmt;

use super::scope::FocusPath;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Test {
    /// A scope on the path, or a fact that is present and not false.
    Truthy(String),
    Equals(String, String),
    NotEquals(String, String),
    OneOf(String, Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum When {
    Test(Test),
    Not(Box<When>),
    And(Vec<When>),
    Or(Vec<When>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhenError {
    pub message: String,
    /// Character position in the source.
    pub position: usize,
}

impl fmt::Display for WhenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (at character {})", self.message, self.position + 1)
    }
}

impl std::error::Error for WhenError {}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Word(String),
    Quoted(String),
    And,
    Or,
    Not,
    Open,
    Close,
    OpenList,
    CloseList,
    Comma,
    Equals,
    NotEquals,
}

fn tokenize(source: &str) -> Result<Vec<(Token, usize)>, WhenError> {
    let characters: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        let next = characters.get(index + 1).copied();
        let start = index;
        let token = match (character, next) {
            (c, _) if c.is_whitespace() => {
                index += 1;
                continue;
            }
            ('&', Some('&')) => {
                index += 2;
                Token::And
            }
            ('|', Some('|')) => {
                index += 2;
                Token::Or
            }
            ('=', Some('=')) => {
                index += 2;
                Token::Equals
            }
            ('!', Some('=')) => {
                index += 2;
                Token::NotEquals
            }
            ('!', _) => {
                index += 1;
                Token::Not
            }
            ('(', _) => {
                index += 1;
                Token::Open
            }
            (')', _) => {
                index += 1;
                Token::Close
            }
            ('[', _) => {
                index += 1;
                Token::OpenList
            }
            (']', _) => {
                index += 1;
                Token::CloseList
            }
            (',', _) => {
                index += 1;
                Token::Comma
            }
            ('"' | '\'', _) => {
                let quote = character;
                index += 1;
                let mut text = String::new();
                loop {
                    match characters.get(index) {
                        Some(&c) if c == quote => {
                            index += 1;
                            break;
                        }
                        Some(&c) => {
                            text.push(c);
                            index += 1;
                        }
                        None => {
                            return Err(WhenError {
                                message: "a quoted value is not closed".to_owned(),
                                position: start,
                            });
                        }
                    }
                }
                Token::Quoted(text)
            }
            (c, _) if c.is_alphanumeric() || matches!(c, '_' | '.' | '-') => {
                let mut word = String::new();
                while let Some(&c) = characters.get(index) {
                    if c.is_alphanumeric() || matches!(c, '_' | '.' | '-') {
                        word.push(c);
                        index += 1;
                    } else {
                        break;
                    }
                }
                Token::Word(word)
            }
            (c, _) => {
                return Err(WhenError {
                    message: format!("unexpected `{c}`"),
                    position: start,
                });
            }
        };
        tokens.push((token, start));
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<(Token, usize)>,
    cursor: usize,
    end: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.cursor).map(|(token, _)| token)
    }

    fn position(&self) -> usize {
        self.tokens
            .get(self.cursor)
            .map_or(self.end, |(_, position)| *position)
    }

    fn fail<T>(&self, message: impl Into<String>) -> Result<T, WhenError> {
        Err(WhenError {
            message: message.into(),
            position: self.position(),
        })
    }

    fn take(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.cursor).map(|(token, _)| token.clone());
        if token.is_some() {
            self.cursor += 1;
        }
        token
    }

    fn eat(&mut self, token: &Token) -> bool {
        if self.peek() == Some(token) {
            self.cursor += 1;
            true
        } else {
            false
        }
    }

    fn or(&mut self) -> Result<When, WhenError> {
        let mut parts = vec![self.and()?];
        while self.eat(&Token::Or) {
            parts.push(self.and()?);
        }
        Ok(if parts.len() == 1 {
            parts.remove(0)
        } else {
            When::Or(parts)
        })
    }

    fn and(&mut self) -> Result<When, WhenError> {
        let mut parts = vec![self.unary()?];
        while self.eat(&Token::And) {
            parts.push(self.unary()?);
        }
        Ok(if parts.len() == 1 {
            parts.remove(0)
        } else {
            When::And(parts)
        })
    }

    fn unary(&mut self) -> Result<When, WhenError> {
        if self.eat(&Token::Not) {
            return Ok(When::Not(Box::new(self.unary()?)));
        }
        if self.eat(&Token::Open) {
            let inner = self.or()?;
            if !self.eat(&Token::Close) {
                return self.fail("expected `)`");
            }
            return Ok(inner);
        }
        self.test()
    }

    fn name(&mut self) -> Result<String, WhenError> {
        let position = self.position();
        match self.take() {
            Some(Token::Word(word)) if valid_name(&word) => Ok(word),
            Some(Token::Word(word)) => Err(WhenError {
                message: format!("`{word}` is not a name; names are words joined by `.`"),
                position,
            }),
            _ => Err(WhenError {
                message: "expected a name".to_owned(),
                position,
            }),
        }
    }

    fn value(&mut self) -> Result<String, WhenError> {
        let position = self.position();
        match self.take() {
            Some(Token::Word(word) | Token::Quoted(word)) => Ok(word),
            _ => Err(WhenError {
                message: "expected a value".to_owned(),
                position,
            }),
        }
    }

    fn test(&mut self) -> Result<When, WhenError> {
        let name = self.name()?;
        let test = match self.peek() {
            Some(Token::Equals) => {
                self.cursor += 1;
                Test::Equals(name, self.value()?)
            }
            Some(Token::NotEquals) => {
                self.cursor += 1;
                Test::NotEquals(name, self.value()?)
            }
            Some(Token::Word(word)) if word == "in" => {
                self.cursor += 1;
                if !self.eat(&Token::OpenList) {
                    return self.fail("expected `[` after `in`");
                }
                let mut values = vec![self.value()?];
                while self.eat(&Token::Comma) {
                    values.push(self.value()?);
                }
                if !self.eat(&Token::CloseList) {
                    return self.fail("expected `]`");
                }
                Test::OneOf(name, values)
            }
            _ => Test::Truthy(name),
        };
        Ok(When::Test(test))
    }
}

fn valid_name(word: &str) -> bool {
    word.split('.').all(|part| {
        let mut characters = part.chars();
        characters
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
            && characters.all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

impl When {
    pub fn parse(source: &str) -> Result<Self, WhenError> {
        let tokens = tokenize(source)?;
        if tokens.is_empty() {
            return Err(WhenError {
                message: "the condition is empty".to_owned(),
                position: 0,
            });
        }
        let mut parser = Parser {
            tokens,
            cursor: 0,
            end: source.chars().count(),
        };
        let when = parser.or()?;
        if parser.cursor < parser.tokens.len() {
            return parser.fail("unexpected input after the condition");
        }
        Ok(when)
    }

    pub fn eval(&self, path: &FocusPath) -> bool {
        match self {
            When::Test(test) => match test {
                Test::Truthy(name) => path
                    .lookup(name)
                    .is_some_and(|value| !matches!(value, "" | "false" | "0")),
                Test::Equals(name, value) => path.lookup(name) == Some(value.as_str()),
                Test::NotEquals(name, value) => path.lookup(name) != Some(value.as_str()),
                Test::OneOf(name, values) => path
                    .lookup(name)
                    .is_some_and(|found| values.iter().any(|value| value == found)),
            },
            When::Not(inner) => !inner.eval(path),
            When::And(parts) => parts.iter().all(|part| part.eval(path)),
            When::Or(parts) => parts.iter().any(|part| part.eval(path)),
        }
    }

    /// How many tests the condition has; more is more specific.
    pub fn specificity(&self) -> usize {
        match self {
            When::Test(_) => 1,
            When::Not(inner) => inner.specificity(),
            When::And(parts) | When::Or(parts) => parts.iter().map(When::specificity).sum(),
        }
    }

    /// Every name the condition reads.
    pub fn names(&self) -> Vec<&str> {
        match self {
            When::Test(
                Test::Truthy(name)
                | Test::Equals(name, _)
                | Test::NotEquals(name, _)
                | Test::OneOf(name, _),
            ) => vec![name.as_str()],
            When::Not(inner) => inner.names(),
            When::And(parts) | When::Or(parts) => parts.iter().flat_map(When::names).collect(),
        }
    }

    fn write(&self, f: &mut fmt::Formatter<'_>, nested: bool) -> fmt::Result {
        match self {
            When::Test(test) => match test {
                Test::Truthy(name) => f.write_str(name),
                Test::Equals(name, value) => write!(f, "{name} == {}", show(value)),
                Test::NotEquals(name, value) => write!(f, "{name} != {}", show(value)),
                Test::OneOf(name, values) => write!(
                    f,
                    "{name} in [{}]",
                    values
                        .iter()
                        .map(|v| show(v))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            },
            When::Not(inner) => {
                f.write_str("!")?;
                match **inner {
                    When::Test(Test::Truthy(_)) | When::Not(_) => inner.write(f, false),
                    _ => {
                        f.write_str("(")?;
                        inner.write(f, false)?;
                        f.write_str(")")
                    }
                }
            }
            When::And(parts) => {
                if nested {
                    f.write_str("(")?;
                }
                for (index, part) in parts.iter().enumerate() {
                    if index > 0 {
                        f.write_str(" && ")?;
                    }
                    part.write(f, matches!(part, When::Or(_)))?;
                }
                if nested {
                    f.write_str(")")?;
                }
                Ok(())
            }
            When::Or(parts) => {
                if nested {
                    f.write_str("(")?;
                }
                for (index, part) in parts.iter().enumerate() {
                    if index > 0 {
                        f.write_str(" || ")?;
                    }
                    part.write(f, false)?;
                }
                if nested {
                    f.write_str(")")?;
                }
                Ok(())
            }
        }
    }
}

fn show(value: &str) -> String {
    let plain = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-'));
    if plain {
        value.to_owned()
    } else {
        format!("\"{value}\"")
    }
}

impl fmt::Display for When {
    /// The normalized text: the same condition always reads the same.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write(f, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::keys::scope::Scope;

    fn path(mode: &str) -> FocusPath {
        let mut path = FocusPath::new().global("os", "windows");
        path.push(Scope::new("workspace"));
        path.push(Scope::new("editor").with("extension", "rs"));
        path.push(Scope::new("modal").with("mode", mode));
        path
    }

    fn holds(source: &str, path: &FocusPath) -> bool {
        When::parse(source).unwrap().eval(path)
    }

    #[test]
    fn scope_names_are_true_while_on_the_path() {
        let path = path("normal");
        assert!(holds("editor", &path));
        assert!(!holds("terminal", &path));
        assert!(holds("!terminal", &path));
        assert!(holds("editor && modal", &path));
    }

    #[test]
    fn comparisons_read_facts() {
        let normal = path("normal");
        assert!(holds("modal.mode == normal", &normal));
        assert!(holds("modal.mode != insert", &normal));
        assert!(holds("modal.mode in [normal, visual]", &normal));
        assert!(!holds("modal.mode in [insert, replace]", &normal));
        assert!(holds("os == windows", &normal));
        assert!(holds("editor.extension == \"rs\"", &normal));
    }

    #[test]
    fn a_missing_fact_is_not_equal_to_anything() {
        let path = path("normal");
        assert!(!holds("terminal.x == y", &path));
        assert!(holds("terminal.x != y", &path));
        assert!(!holds("terminal.x in [y]", &path));
        assert!(!holds("surface", &path));
    }

    #[test]
    fn operators_group_and_bind_in_the_usual_order() {
        let insert = path("insert");
        assert!(holds(
            "modal && (modal.mode == insert || modal.mode == replace)",
            &insert
        ));
        assert!(!holds("terminal && editor || popup", &insert));
        assert!(holds("terminal && editor || modal", &insert));
        assert!(holds("!(terminal || popup)", &insert));
        assert!(holds("!!editor", &insert));
    }

    #[test]
    fn specificity_counts_tests() {
        assert_eq!(When::parse("editor").unwrap().specificity(), 1);
        assert_eq!(When::parse("a && b == c && !d").unwrap().specificity(), 3);
    }

    #[test]
    fn errors_name_the_position() {
        for bad in [
            "", "a &&", "a == ", "(a", "a in b", "a in [b", "a $ b", "1a", "a b", "'x",
        ] {
            assert!(When::parse(bad).is_err(), "{bad:?} should not parse");
        }
        let error = When::parse("a && $").unwrap_err();
        assert_eq!(error.position, 5);
    }

    #[test]
    fn normalized_text_is_stable() {
        for (source, text) in [
            (
                "modal.mode!=insert&&modal.mode!=replace",
                "modal.mode != insert && modal.mode != replace",
            ),
            ("a||b&&c", "a || b && c"),
            ("(a||b)&&c", "(a || b) && c"),
            ("!(a&&b)", "!(a && b)"),
            ("x in ['a b', c]", "x in [\"a b\", c]"),
        ] {
            let when = When::parse(source).unwrap();
            assert_eq!(when.to_string(), text);
            assert_eq!(When::parse(text).unwrap(), when);
        }
    }

    #[test]
    fn names_lists_what_is_read() {
        let when = When::parse("a && b.c == d || !e").unwrap();
        assert_eq!(when.names(), vec!["a", "b.c", "e"]);
    }
}
