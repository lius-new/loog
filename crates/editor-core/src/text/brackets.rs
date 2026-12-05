//! Bounded lexical bracket index. Incomplete code never produces crossed pairs.
use crate::lexical::Scan;

/// Which comment and string forms the language has.
#[derive(Clone, Copy)]
struct Syntax<'a> {
    language: &'a str,
    hash: bool,
    dash: bool,
    slash: bool,
}

impl<'a> Syntax<'a> {
    fn of(language: &'a str) -> Self {
        let hash = matches!(
            language,
            "python" | "ruby" | "shell" | "bash" | "toml" | "yaml"
        );
        let dash = matches!(language, "sql" | "lua" | "haskell");
        let slash = !hash && !matches!(language, "text" | "plain" | "plaintext" | "markdown" | "");
        Self {
            language,
            hash,
            dash,
            slash,
        }
    }
}

impl Scan {
    /// How many bytes to skip when `c` at `i` opens a comment, a string or a character literal.
    fn opens(&mut self, syntax: &Syntax, text: &str, i: usize, (c, n): (u8, u8)) -> Option<usize> {
        let Syntax {
            language,
            hash,
            dash,
            slash,
        } = *syntax;
        if hash && c == b'#' || dash && c == b'-' && n == b'-' || slash && c == b'/' && n == b'/' {
            self.line = true;
            return Some(1);
        }
        if slash && c == b'/' && n == b'*' {
            self.block = 1;
            return Some(2);
        }
        if c == b'\''
            && language == "rust"
            && let Some(end) = rust_char_literal_end(text, i, n)
        {
            return Some(end + 1 - i);
        }
        if (slash || hash || dash) && (c == b'"' || c == b'`' || c == b'\'' && language != "rust") {
            self.quote = c;
            return Some(1);
        }
        None
    }
}

/// Records the bracket `c` at `i`: opening ones are stacked, closing ones pair with the top.
fn bracket(stack: &mut Vec<(usize, u8)>, pairs: &mut Vec<(usize, usize)>, i: usize, c: u8) {
    if matches!(c, b'(' | b'[' | b'{') {
        stack.push((i, c));
    } else if matches!(c, b')' | b']' | b'}')
        && let Some((at, open)) = stack.pop()
    {
        if matches!((open, c), (b'(', b')') | (b'[', b']') | (b'{', b'}')) {
            pairs.push((at, i));
            pairs.push((i, at));
        } else {
            stack.clear();
        }
    }
}

pub(super) fn index(text: &str, language: &str) -> Vec<(usize, usize)> {
    if text.len() > 128 * 1024 {
        return Vec::new();
    }
    let bytes = text.as_bytes();
    let mut stack = Vec::new();
    let mut pairs = Vec::new();
    let syntax = Syntax::of(language);
    let mut scan = Scan::default();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        let n = bytes.get(i + 1).copied().unwrap_or(0);
        if let Some(step) = scan.inside(c, n) {
            i += step;
            continue;
        }
        if let Some(step) = scan.opens(&syntax, text, i, (c, n)) {
            i += step;
            continue;
        }
        bracket(&mut stack, &mut pairs, i, c);
        if pairs.len() > 64 * 1024 {
            return Vec::new();
        }
        i += 1;
    }
    pairs.sort_unstable();
    pairs
}

/// The closing quote of a Rust character literal opening at `quote`, so `'('` is not a bracket.
/// `next` is the byte after the opening quote. Lifetimes (`'a`) have no closing quote.
fn rust_char_literal_end(text: &str, quote: usize, next: u8) -> Option<usize> {
    let bytes = text.as_bytes();
    let start = quote + 1;
    if next == b'\\' {
        bytes[start + 1..]
            .iter()
            .take(12)
            .position(|&b| b == b'\'')
            .map(|p| start + 1 + p)
    } else {
        text.get(start..)
            .and_then(|s| s.chars().next())
            .map(|c| start + c.len_utf8())
            .filter(|&end| bytes.get(end) == Some(&b'\''))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nesting_incomplete_code_comments_strings_and_rust_characters_are_safe() {
        let source = "fn f<'a>() { let c = '{'; let s=\"[x]\"; /* { */ foo([x]); // }\n}";
        let pairs = index(source, "rust");
        let open = source.find("{ let").unwrap();
        let close = source.rfind('}').unwrap();
        assert!(pairs.contains(&(open, close)));
        assert!(
            !pairs
                .iter()
                .any(|&(at, _)| at == source.find("'{").unwrap() + 1)
        );
        assert!(index("{(}", "rust").is_empty());
        assert_eq!(index("{([])", "rust").len(), 4);
        assert_eq!(index("# (\n[x]", "python"), vec![(4, 6), (6, 4)]);
        assert!(index(&"()".repeat(100_000), "rust").is_empty());
    }
}
