//! `when` expressions: a small, bounded condition language over context keys.
//!
//! An expression is data in a manifest. It is parsed and validated once, evaluated by
//! the host against a lookup of key values, and never calls back into an extension.
//!
//! Grammar, loosest binding first:
//!
//! ```text
//! expr    := and ( "||" and )*
//! and     := compare ( "&&" compare )*
//! compare := unary ( ( "==" | "!=" | "in" ) unary )?
//! unary   := "!" unary | "(" expr ")" | literal | key
//! literal := "true" | "false" | number | 'text' | "text"
//! key     := [A-Za-z_][A-Za-z0-9_.-]*
//! ```
//!
//! A key that has no value is *undefined*. An undefined key is false, is equal to
//! nothing, and is not in anything. Numbers are false at zero, text is false when empty.
//! `a in b` is true when `b` is text and `a`, as text, is one of the items of `b` split
//! at commas.

/// Longest expression accepted, in bytes.
pub const MAX_LENGTH: usize = 256;
/// Deepest nesting of `!` and parentheses accepted.
pub const MAX_DEPTH: usize = 16;
/// Most operators and operands in one expression.
pub const MAX_NODES: usize = 64;

/// The value of a context key.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Number(f64),
    Text(String),
}

impl Value {
    fn truthy(&self) -> bool {
        match self {
            Self::Bool(value) => *value,
            Self::Number(value) => *value != 0.0,
            Self::Text(value) => !value.is_empty(),
        }
    }

    fn as_text(&self) -> String {
        match self {
            Self::Bool(value) => value.to_string(),
            Self::Number(value) => value.to_string(),
            Self::Text(value) => value.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Literal(Value),
    Key(String),
    Not(Box<Node>),
    And(Box<Node>, Box<Node>),
    Or(Box<Node>, Box<Node>),
    Equal(Box<Node>, Box<Node>),
    NotEqual(Box<Node>, Box<Node>),
    In(Box<Node>, Box<Node>),
}

/// A validated expression.
#[derive(Clone, Debug, PartialEq)]
pub struct When {
    root: Node,
}

impl When {
    /// Parse and validate `source`, or say why it is refused.
    pub fn parse(source: &str) -> Result<Self, String> {
        if source.len() > MAX_LENGTH {
            return Err(format!("a when expression is at most {MAX_LENGTH} bytes"));
        }
        let mut parser = Parser {
            tokens: tokenize(source)?,
            at: 0,
            nodes: 0,
        };
        if parser.tokens.is_empty() {
            return Err("a when expression is empty".into());
        }
        let root = parser.expression(0)?;
        if parser.at != parser.tokens.len() {
            return Err("unexpected text after the end of the expression".into());
        }
        Ok(Self { root })
    }

    /// Evaluate against `lookup`, which returns the value of a key or `None` when it
    /// has none.
    pub fn eval(&self, lookup: &dyn Fn(&str) -> Option<Value>) -> bool {
        truth(value_of(&self.root, lookup))
    }

    /// The keys the expression reads, sorted and without repeats.
    pub fn keys(&self) -> Vec<String> {
        fn walk(node: &Node, keys: &mut Vec<String>) {
            match node {
                Node::Literal(_) => {}
                Node::Key(key) => keys.push(key.clone()),
                Node::Not(inner) => walk(inner, keys),
                Node::And(a, b)
                | Node::Or(a, b)
                | Node::Equal(a, b)
                | Node::NotEqual(a, b)
                | Node::In(a, b) => {
                    walk(a, keys);
                    walk(b, keys);
                }
            }
        }
        let mut keys = Vec::new();
        walk(&self.root, &mut keys);
        keys.sort();
        keys.dedup();
        keys
    }
}

/// `None` is undefined.
fn value_of(node: &Node, lookup: &dyn Fn(&str) -> Option<Value>) -> Option<Value> {
    match node {
        Node::Literal(value) => Some(value.clone()),
        Node::Key(key) => lookup(key),
        Node::Not(inner) => Some(Value::Bool(!truth(value_of(inner, lookup)))),
        Node::And(a, b) => Some(Value::Bool(
            truth(value_of(a, lookup)) && truth(value_of(b, lookup)),
        )),
        Node::Or(a, b) => Some(Value::Bool(
            truth(value_of(a, lookup)) || truth(value_of(b, lookup)),
        )),
        Node::Equal(a, b) => Some(Value::Bool(equal(value_of(a, lookup), value_of(b, lookup)))),
        Node::NotEqual(a, b) => Some(Value::Bool(!equal(
            value_of(a, lookup),
            value_of(b, lookup),
        ))),
        Node::In(a, b) => {
            let (Some(item), Some(Value::Text(list))) = (value_of(a, lookup), value_of(b, lookup))
            else {
                return Some(Value::Bool(false));
            };
            let item = item.as_text();
            Some(Value::Bool(list.split(',').any(|part| part == item)))
        }
    }
}

fn truth(value: Option<Value>) -> bool {
    value.is_some_and(|value| value.truthy())
}

fn equal(a: Option<Value>, b: Option<Value>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => match (&a, &b) {
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            _ => a.as_text() == b.as_text(),
        },
        _ => false,
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Not,
    And,
    Or,
    Equal,
    NotEqual,
    In,
    Open,
    Close,
    Literal(Value),
    Key(String),
}

fn tokenize(source: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        match c {
            c if c.is_whitespace() => at += 1,
            '(' => {
                tokens.push(Token::Open);
                at += 1;
            }
            ')' => {
                tokens.push(Token::Close);
                at += 1;
            }
            '!' if next == Some('=') => {
                tokens.push(Token::NotEqual);
                at += 2;
            }
            '!' => {
                tokens.push(Token::Not);
                at += 1;
            }
            '&' if next == Some('&') => {
                tokens.push(Token::And);
                at += 2;
            }
            '|' if next == Some('|') => {
                tokens.push(Token::Or);
                at += 2;
            }
            '=' if next == Some('=') => {
                tokens.push(Token::Equal);
                at += 2;
            }
            '\'' | '"' => {
                let end = chars[at + 1..]
                    .iter()
                    .position(|other| *other == c)
                    .ok_or("a text literal is not closed")?;
                let text: String = chars[at + 1..at + 1 + end].iter().collect();
                tokens.push(Token::Literal(Value::Text(text)));
                at += end + 2;
            }
            c if c.is_ascii_digit() => {
                let end = chars[at..]
                    .iter()
                    .position(|other| !(other.is_ascii_digit() || *other == '.'))
                    .map_or(chars.len(), |offset| at + offset);
                let text: String = chars[at..end].iter().collect();
                let number = text
                    .parse::<f64>()
                    .map_err(|_| format!("`{text}` is not a number"))?;
                tokens.push(Token::Literal(Value::Number(number)));
                at = end;
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let end = chars[at..]
                    .iter()
                    .position(|other| {
                        !(other.is_ascii_alphanumeric() || matches!(other, '_' | '.' | '-'))
                    })
                    .map_or(chars.len(), |offset| at + offset);
                let word: String = chars[at..end].iter().collect();
                tokens.push(match word.as_str() {
                    "true" => Token::Literal(Value::Bool(true)),
                    "false" => Token::Literal(Value::Bool(false)),
                    "in" => Token::In,
                    _ => Token::Key(word),
                });
                at = end;
            }
            other => return Err(format!("unexpected `{other}` in a when expression")),
        }
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    nodes: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn count(&mut self) -> Result<(), String> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(format!(
                "a when expression has at most {MAX_NODES} operators and operands"
            ));
        }
        Ok(())
    }

    fn expression(&mut self, depth: usize) -> Result<Node, String> {
        let mut left = self.and(depth)?;
        while self.peek() == Some(&Token::Or) {
            self.at += 1;
            self.count()?;
            left = Node::Or(Box::new(left), Box::new(self.and(depth)?));
        }
        Ok(left)
    }

    fn and(&mut self, depth: usize) -> Result<Node, String> {
        let mut left = self.compare(depth)?;
        while self.peek() == Some(&Token::And) {
            self.at += 1;
            self.count()?;
            left = Node::And(Box::new(left), Box::new(self.compare(depth)?));
        }
        Ok(left)
    }

    fn compare(&mut self, depth: usize) -> Result<Node, String> {
        let left = self.unary(depth)?;
        let make: fn(Box<Node>, Box<Node>) -> Node = match self.peek() {
            Some(Token::Equal) => Node::Equal,
            Some(Token::NotEqual) => Node::NotEqual,
            Some(Token::In) => Node::In,
            _ => return Ok(left),
        };
        self.at += 1;
        self.count()?;
        let right = self.unary(depth)?;
        Ok(make(Box::new(left), Box::new(right)))
    }

    fn unary(&mut self, depth: usize) -> Result<Node, String> {
        if depth >= MAX_DEPTH {
            return Err(format!("a when expression nests at most {MAX_DEPTH} deep"));
        }
        self.count()?;
        let token = self
            .peek()
            .cloned()
            .ok_or("the expression ends where a value is expected")?;
        self.at += 1;
        match token {
            Token::Not => Ok(Node::Not(Box::new(self.unary(depth + 1)?))),
            Token::Open => {
                let inner = self.expression(depth + 1)?;
                if self.peek() != Some(&Token::Close) {
                    return Err("a parenthesis is not closed".into());
                }
                self.at += 1;
                Ok(inner)
            }
            Token::Literal(value) => Ok(Node::Literal(value)),
            Token::Key(key) => Ok(Node::Key(key)),
            _ => Err("an operator appears where a value is expected".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(source: &str, keys: &[(&str, Value)]) -> bool {
        When::parse(source).unwrap().eval(&|name| {
            keys.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.clone())
        })
    }

    #[test]
    fn operators_bind_not_tighter_than_compare_tighter_than_and_than_or() {
        let keys = [
            ("a", Value::Bool(true)),
            ("b", Value::Bool(false)),
            ("lang", Value::Text("rust".into())),
            ("n", Value::Number(3.0)),
        ];
        assert!(eval("a || b && b", &keys), "&& binds tighter than ||");
        assert!(!eval("(a || b) && b", &keys));
        assert!(eval("!b && lang == 'rust'", &keys));
        assert!(eval("lang != \"go\" && n == 3", &keys));
        assert!(!eval("!a", &keys));
        assert!(eval("a && true && !false", &keys));
    }

    #[test]
    fn an_undefined_key_is_false_equal_to_nothing_and_in_nothing() {
        assert!(!eval("missing", &[]));
        assert!(eval("!missing", &[]));
        assert!(!eval("missing == 'x'", &[]));
        assert!(eval("missing != 'x'", &[]));
        assert!(!eval("missing == missing", &[]));
        assert!(!eval("'x' in missing", &[]));
    }

    #[test]
    fn in_tests_an_item_of_a_comma_separated_text() {
        let keys = [("langs", Value::Text("rust,go,c".into()))];
        assert!(eval("'go' in langs", &keys));
        assert!(!eval("'g' in langs", &keys));
        assert!(
            !eval("langs in langs", &keys),
            "the whole list is not an item"
        );
    }

    #[test]
    fn keys_are_listed_sorted_and_once() {
        let when = When::parse("host.b && (a.x || host.b) && c == 'a.x'").unwrap();
        assert_eq!(when.keys(), ["a.x", "c", "host.b"]);
    }

    #[test]
    fn bad_and_oversized_expressions_are_refused_with_a_reason() {
        for bad in [
            "",
            "a &&",
            "a b",
            "(a",
            "a ==",
            "a & b",
            "'open",
            "a == == b",
            "#",
        ] {
            assert!(When::parse(bad).is_err(), "{bad:?} must be refused");
        }
        assert!(When::parse(&"a".repeat(MAX_LENGTH + 1)).is_err());
        let deep = format!(
            "{}a{}",
            "(".repeat(MAX_DEPTH + 1),
            ")".repeat(MAX_DEPTH + 1)
        );
        assert!(When::parse(&deep).is_err());
        let wide = vec!["a"; MAX_NODES].join(" || ");
        assert!(When::parse(&wide).is_err());
        assert!(When::parse(&"!".repeat(MAX_DEPTH + 1)).is_err());
    }
}
