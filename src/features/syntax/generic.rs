//! The built-in highlighter, for text no grammar covers.
//!
//! It needs no parse, no language pack and no download, so every language the
//! application describes has colour from the first frame. It reads a line at a
//! time, carrying only a small state from one line to the next (inside a block
//! comment, a multi-line string, a tag, a fenced block), and decides from the
//! shape of the text, guided by the lists in the language's description. It is
//! right far more often than not and wrong now and then where a grammar would
//! not be; whatever provides real syntax (Tree-sitter, an extension) replaces
//! it for the languages it covers.
//!
//! It produces the same `TokenSpan`s a grammar does, so themes and the display
//! do not know which one made them.
mod code;
mod markup;
mod prose;
mod rules;
mod style;

use super::TokenSpan;
use crate::domain::language::{Comments, Family, Highlight, LanguageDefinition};
use crate::features::highlighting::HighlightId;
use rules::{Rules, State};
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError, Weak};

/// Longer lines (minified code, data dumps) are left plain.
pub(crate) const MAX_LINE_BYTES: usize = 4096;

/// How far back from a window the state is rebuilt when nothing nearer is known.
const MAX_SCAN: usize = 4 << 20;
/// Distance between remembered states.
const MARK_EVERY: usize = 16 << 10;
/// Texts whose states are remembered.
const TEXTS: usize = 6;

/// What a description says, as the cache compares it.
struct Key {
    name: Arc<str>,
    comments: Comments,
    highlight: Highlight,
}

impl Key {
    fn matches(&self, definition: &LanguageDefinition) -> bool {
        self.name == definition.name
            && self.comments == definition.comments
            && self.highlight == definition.highlight
    }
}

/// The states the scan was in at some line starts of one text.
struct Entry {
    text: Weak<String>,
    key: Key,
    rules: Arc<Rules>,
    /// Sorted by offset; the first is the start of the text.
    marks: Vec<(usize, State)>,
}

static CACHE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

/// Spans that tile `window` exactly, which lies inside `line` of `text`.
pub(crate) fn highlight(
    text: &Arc<String>,
    line: &Range<usize>,
    window: &Range<usize>,
    definition: &LanguageDefinition,
) -> Vec<TokenSpan> {
    if window.is_empty() {
        return Vec::new();
    }
    let plain = || {
        vec![TokenSpan {
            range: window.clone(),
            class: None,
        }]
    };
    if !(line.start <= window.start && window.end <= line.end) || line.end > text.len() {
        return plain();
    }
    let Some(source) = text.get(line.clone()).filter(|l| l.len() <= MAX_LINE_BYTES) else {
        return plain();
    };
    let (rules, state) = state_at(text, line.start, definition);
    spans(text, line, window, source, &rules, state)
}

/// The compiled rules and the scan state at the start of the line at `start`.
fn state_at(text: &Arc<String>, start: usize, definition: &LanguageDefinition) -> (Arc<Rules>, State) {
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    cache.retain(|e| e.text.strong_count() > 0);
    let me = Arc::downgrade(text);
    let found = cache.iter().position(|e| Weak::ptr_eq(&e.text, &me));
    let mut entry = match found {
        Some(i) => cache.remove(i),
        None => {
            let rules = compile(definition);
            Entry {
                text: me,
                key: key_of(definition),
                marks: vec![(0, State::start(rules.family))],
                rules,
            }
        }
    };
    if !entry.key.matches(definition) {
        entry.key = key_of(definition);
        entry.rules = compile(definition);
        entry.marks = vec![(0, State::start(entry.rules.family))];
    }
    let state = advance(text, start, &mut entry);
    let rules = entry.rules.clone();
    cache.insert(0, entry);
    cache.truncate(TEXTS);
    (rules, state)
}

fn key_of(definition: &LanguageDefinition) -> Key {
    Key {
        name: definition.name.clone(),
        comments: definition.comments.clone(),
        highlight: definition.highlight.clone(),
    }
}

fn compile(definition: &LanguageDefinition) -> Arc<Rules> {
    Arc::new(Rules::new(
        &definition.name,
        &definition.comments,
        &definition.highlight,
    ))
}

/// The line after the one that ends at `eol`.
fn next_line(text: &str, eol: usize) -> &str {
    let from = (eol + 1).min(text.len());
    let rest = &text[from..];
    &rest[..rest.find('\n').unwrap_or(rest.len())]
}

/// Scans forward from the nearest remembered state to `start`, remembering more.
fn advance(text: &str, start: usize, entry: &mut Entry) -> State {
    let nearest = entry.marks.partition_point(|(at, _)| *at <= start);
    let (mut pos, mut state) = entry.marks[nearest.saturating_sub(1)];
    if start - pos > MAX_SCAN {
        // Too far to read it all: start at a line near, with nothing carried in.
        let mut from = start - MAX_SCAN;
        while !text.is_char_boundary(from) {
            from += 1;
        }
        pos = text[from..].find('\n').map_or(start, |i| from + i + 1);
        state = State::default();
        let at = entry.marks.partition_point(|(m, _)| *m < pos);
        entry.marks.insert(at, (pos, state));
    }
    let mut last = pos;
    while pos < start {
        let eol = text[pos..].find('\n').map_or(text.len(), |i| pos + i);
        let line = text[pos..eol].trim_end_matches('\r');
        if line.len() <= MAX_LINE_BYTES {
            scan_line(line, next_line(text, eol), &entry.rules, &mut state, &mut |_, _| {});
        }
        pos = (eol + 1).min(text.len());
        if pos - last >= MARK_EVERY && pos <= start {
            let at = entry.marks.partition_point(|(m, _)| *m < pos);
            if entry.marks.get(at).is_none_or(|(m, _)| *m != pos) {
                entry.marks.insert(at, (pos, state));
            }
            last = pos;
        }
        if eol >= text.len() {
            break;
        }
    }
    state
}

fn scan_line(
    line: &str,
    next: &str,
    rules: &Rules,
    state: &mut State,
    emit: &mut code::Emit,
) {
    match rules.family {
        Family::Code => code::run(line, 0, rules, state, emit),
        Family::Html | Family::Xml | Family::Vue | Family::Svelte => {
            markup::line(line, rules, state, emit);
        }
        Family::Css | Family::Scss => style::run(line, 0, rules, state, emit),
        Family::Markdown
        | Family::Rst
        | Family::Diff
        | Family::Commit
        | Family::Ignore
        | Family::Attributes => prose::line(line, next, rules, state, emit),
    }
}

/// The spans of one line, clipped to `window` and tiling it.
fn spans(
    text: &str,
    line: &Range<usize>,
    window: &Range<usize>,
    source: &str,
    rules: &Rules,
    mut state: State,
) -> Vec<TokenSpan> {
    let mut found: Vec<(Range<usize>, HighlightId)> = Vec::new();
    let next = next_line(text, line.end);
    scan_line(source.trim_end_matches('\r'), next, rules, &mut state, &mut |range, class| {
        if range.start < range.end && range.end <= source.len() {
            found.push((range, class));
        }
    });
    found.sort_by_key(|(range, _)| range.start);
    let mut out: Vec<TokenSpan> = Vec::new();
    let mut cursor = window.start;
    let mut add = |range: Range<usize>, class: Option<HighlightId>| {
        if range.is_empty() {
            return;
        }
        match out.last_mut() {
            Some(last) if last.class == class && last.range.end == range.start => {
                last.range.end = range.end;
            }
            _ => out.push(TokenSpan { range, class }),
        }
    };
    for (token, class) in found {
        let start = (token.start + line.start).max(cursor);
        let end = (token.end + line.start).min(window.end);
        if start >= end {
            continue;
        }
        add(cursor..start, None);
        add(start..end, Some(class));
        cursor = end;
    }
    add(cursor..window.end, None);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::language::Descriptor;

    type H = HighlightId;

    /// The classes of every line of `text`, as `(text, class)` pairs per line.
    fn lines<'a>(name: &str, text: &'a str) -> Vec<Vec<(&'a str, Option<H>)>> {
        let json = crate::domain::language::fallback::DESCRIPTIONS
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("no built-in description `{name}`"))
            .1;
        let d = Descriptor::parse(json).unwrap();
        let rules = Rules::new(&d.name, &d.comments, &d.highlight);
        let mut state = State::start(rules.family);
        let mut out = Vec::new();
        let mut pos = 0;
        while pos <= text.len() {
            let eol = text[pos..].find('\n').map_or(text.len(), |i| pos + i);
            let line = pos..eol;
            let carried = state;
            let tokens = spans(text, &line, &line, &text[line.clone()], &rules, carried);
            scan_line(&text[line.clone()], next_line(text, eol), &rules, &mut state, &mut |_, _| {});
            out.push(
                tokens
                    .into_iter()
                    .map(|t| (&text[t.range], t.class))
                    .collect(),
            );
            if eol >= text.len() {
                break;
            }
            pos = eol + 1;
        }
        out
    }

    fn class_of<'a>(line: &[(&'a str, Option<H>)], word: &str) -> Option<H> {
        line.iter().find(|(t, _)| t.trim() == word).and_then(|(_, c)| *c)
    }

    #[test]
    fn every_built_in_description_loads_and_compiles() {
        for (name, json) in crate::domain::language::fallback::DESCRIPTIONS {
            let d = Descriptor::parse(json).unwrap_or_else(|e| panic!("{name}: {e}"));
            d.validate(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    #[test]
    fn a_docstring_and_a_block_comment_carry_across_lines() {
        let l = lines("python", "x = \"\"\"a\nlet\n\"\"\" + 1\n");
        assert_eq!(class_of(&l[1], "let"), Some(H::STRING));
        assert_eq!(l[2].last().and_then(|t| t.1), Some(H::NUMBER));
        let l = lines("rust", "/* a /* b */ still\nlet */ let");
        assert_eq!(l[1][0].1, Some(H::COMMENT));
        assert_eq!(class_of(&l[1], "let"), Some(H::KEYWORD));
    }

    #[test]
    fn declarations_calls_and_types_are_told_apart() {
        let l = lines("python", "def area(self, w: int) -> Shape:\n    return area(w)\n");
        assert_eq!(class_of(&l[0], "area"), Some(H::FUNCTION));
        assert_eq!(class_of(&l[0], "self"), Some(H::VARIABLE_BUILTIN));
        assert_eq!(class_of(&l[0], "Shape"), Some(H::TYPE));
        assert_eq!(class_of(&l[1], "area"), Some(H::FUNCTION));
    }

    #[test]
    fn a_script_in_html_and_a_fence_in_markdown_use_the_embedded_language() {
        let l = lines("html", "<script>\nlet x = 1;\n</script>\n");
        assert_eq!(class_of(&l[1], "let"), Some(H::KEYWORD));
        let l = lines("markdown", "```rust\nfn x() {}\n```\n");
        assert_eq!(class_of(&l[1], "fn"), Some(H::KEYWORD));
    }

    #[test]
    fn braces_open_declarations_in_css() {
        let l = lines("css", ".a:hover {\n  color: #fff;\n}\n");
        assert_eq!(class_of(&l[0], ".a"), Some(H::TYPE));
        assert_eq!(class_of(&l[1], "color"), Some(H::PROPERTY));
        assert_eq!(class_of(&l[1], "#fff"), Some(H::NUMBER));
    }

    /// Whatever the text, every built-in language returns spans that tile the
    /// line on character boundaries, and none of them panics.
    #[test]
    fn arbitrary_text_never_panics_and_always_tiles() {
        let alphabet: Vec<&str> = vec![
            "a", "Z", "_", "é", "日", "😀", "0", "9", ".", ",", ";", ":", "(", ")", "[", "]", "{",
            "}", "<", ">", "=", "+", "-", "*", "/", "\\", "'", "\"", "`", "#", "$", "@", "%", "&",
            "!", "?", "|", "~", "^", " ", " ", "\t", "\n", "\n", "\r\n", "//", "/*", "*/", "<!--",
            "-->", "\"\"\"", "```", "${", "#{", "{{", "}}", "::", "->", "=>", "0x", "1e-", "--",
            "<?", "?>", "</", "/>", "&amp;", "end", "let", "def", "fn", "if",
        ];
        let mut sources = vec![(
            "plaintext",
            r#"{"name":"plaintext","display_name":"Plain Text","badge":"TXT","variants":[{"id":"plaintext"}]}"#,
        )];
        sources.extend(crate::domain::language::fallback::DESCRIPTIONS.iter().copied());
        let registry = crate::domain::language::Registry::from_sources(&sources, &[]).unwrap();
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for (name, _) in crate::domain::language::fallback::DESCRIPTIONS {
            let definition = registry.definition(registry.language_by_name(name).unwrap());
            for _ in 0..400 {
                let mut text = String::new();
                for _ in 0..(next() % 90) {
                    text.push_str(alphabet[(next() % alphabet.len() as u64) as usize]);
                }
                let text = Arc::new(text);
                let mut start = 0;
                for raw in text.split_inclusive('\n') {
                    let line = start..start + raw.trim_end_matches(['\n', '\r']).len();
                    // The whole line, then a window inside it.
                    let mut windows = vec![line.clone()];
                    if line.len() > 2 {
                        let a = (line.start + 1..line.end)
                            .find(|i| text.is_char_boundary(*i))
                            .unwrap_or(line.end);
                        windows.push(a..line.end);
                    }
                    for window in windows {
                        let spans = highlight(&text, &line, &window, definition);
                        let mut at = window.start;
                        for span in &spans {
                            assert_eq!(span.range.start, at, "{name}: gap in {text:?}");
                            assert!(span.range.end > span.range.start, "{name}: empty span");
                            let _ = &text[span.range.clone()];
                            at = span.range.end;
                        }
                        assert_eq!(at, window.end, "{name}: short of the window in {text:?}");
                    }
                    start += raw.len();
                }
            }
        }
    }

    /// A large file is coloured window by window without scanning it again:
    /// the first window pays for the checkpoints, later ones reuse them.
    #[test]
    fn windows_of_a_large_file_reuse_the_checkpoints() {
        let mut sources = vec![(
            "plaintext",
            r#"{"name":"plaintext","display_name":"Plain Text","badge":"TXT","variants":[{"id":"plaintext"}]}"#,
        )];
        sources.extend(crate::domain::language::fallback::DESCRIPTIONS.iter().copied());
        let registry = crate::domain::language::Registry::from_sources(&sources, &[]).unwrap();
        let definition = registry.definition(registry.language_by_name("rust").unwrap());
        let mut source = String::new();
        while source.len() < 3 << 20 {
            source.push_str("fn demo(x: u32) -> u32 { /* c */ x + 1 } // tail\n");
        }
        let text = Arc::new(source);
        let tail = text.len() - 200;
        let line_start = text[..tail].rfind('\n').map_or(0, |i| i + 1);
        let line = line_start..text[line_start..].find('\n').map_or(text.len(), |i| line_start + i);
        let began = std::time::Instant::now();
        let first = highlight(&text, &line, &line, definition);
        let cold = began.elapsed();
        let began = std::time::Instant::now();
        let second = highlight(&text, &line, &line, definition);
        let warm = began.elapsed();
        assert_eq!(first, second);
        assert!(!first.is_empty());
        assert!(
            cold < std::time::Duration::from_secs(5) && warm < std::time::Duration::from_millis(50),
            "cold {cold:?}, warm {warm:?}"
        );
    }

    #[test]
    fn a_receiver_is_not_the_name_and_parameters_are_parameters() {
        let l = lines("go", "func (c *Cart) Add(item Item) error {");
        assert_eq!(class_of(&l[0], "c"), Some(H::VARIABLE_PARAMETER));
        assert_eq!(class_of(&l[0], "Add"), Some(H::FUNCTION));
        assert_eq!(class_of(&l[0], "item"), Some(H::VARIABLE_PARAMETER));
    }

    #[test]
    fn an_assignment_is_not_a_command_in_shell() {
        let l = lines("shell", "APP=\"x\"\nls -la\n");
        assert_eq!(class_of(&l[0], "APP"), Some(H::PROPERTY));
        assert_eq!(class_of(&l[1], "ls"), Some(H::FUNCTION));
        assert_eq!(class_of(&l[1], "-la"), Some(H::ATTRIBUTE));
    }

    #[test]
    fn a_here_document_is_text_until_its_word_comes_back() {
        let l = lines("shell", "cat <<EOF\nUsage: x $V\nEOF\nls\n");
        assert_eq!(class_of(&l[0], "EOF"), Some(H::CONSTANT));
        assert_eq!(l[1][0].1, Some(H::STRING));
        assert_eq!(class_of(&l[1], "$V"), Some(H::VARIABLE_PARAMETER));
        assert_eq!(class_of(&l[2], "EOF"), Some(H::CONSTANT));
        assert_eq!(class_of(&l[3], "ls"), Some(H::FUNCTION));

        // A quoted word means nothing inside expands; `~` lets the end be indented.
        let l = lines("ruby", "x = <<~'T'\n  a #{b}\n  T\ny = 1 << 2\n");
        assert_eq!(l[1].len(), 1);
        assert_eq!(l[1][0].1, Some(H::STRING));
        assert_eq!(class_of(&l[2], "T"), Some(H::CONSTANT));
        assert_eq!(class_of(&l[3], "1"), Some(H::NUMBER));
    }

    #[test]
    fn a_comment_with_a_colon_is_not_a_key() {
        let l = lines("lua", "-- Note: see below\n--[[ Block: one\ntwo and ]] x = 1\n");
        assert!(l[0].iter().all(|t| t.1 == Some(H::COMMENT)));
        assert!(l[1].iter().all(|t| t.1 == Some(H::COMMENT)));
        assert_eq!(l[2][0].1, Some(H::COMMENT));
        assert_eq!(class_of(&l[2], "1"), Some(H::NUMBER));
    }

    #[test]
    fn front_matter_is_yaml_and_not_a_heading_underline() {
        let l = lines("markdown", "---\ntitle: x\ndraft: false\n---\n# Head\n");
        assert_eq!(class_of(&l[2], "false"), Some(H::CONSTANT_BUILTIN));
        assert_eq!(class_of(&l[2], "draft"), class_of(&l[1], "title"));
        assert_eq!(l[3][0].1, Some(H::PUNCTUATION));
        assert_eq!(class_of(&l[4], "Head"), Some(H::FUNCTION));
        // Only the first line opens it: later on, text and `---` is a heading.
        let l = lines("markdown", "intro\n---\nkeep: this\n---\n");
        assert_eq!(l[0][0].1, Some(H::FUNCTION));
        assert_ne!(class_of(&l[2], "keep"), class_of(&l[1], "---"));
    }

    #[test]
    fn a_capital_in_go_is_a_type_only_where_a_type_stands() {
        let src = "const (\n\tMaxItems = 1 << 10\n\ttaxRate = 0.2\n)\nvar ErrFull = fmt.Errorf(\"x\", MaxItems)\nvar s Server\nvar p *Server\nvar l []Item\nx := Item{}\nd := time.Second\nn := 5 * MaxItems\ns := NewServer(1)\n";
        let l = lines("go", src);
        assert_eq!(class_of(&l[1], "MaxItems"), None);
        assert_eq!(class_of(&l[4], "ErrFull"), None);
        assert_eq!(class_of(&l[4], "MaxItems"), None);
        assert_eq!(class_of(&l[5], "Server"), Some(H::TYPE));
        assert_eq!(class_of(&l[6], "Server"), Some(H::TYPE));
        assert_eq!(class_of(&l[7], "Item"), Some(H::TYPE));
        assert_eq!(class_of(&l[8], "Item"), Some(H::TYPE));
        assert_eq!(class_of(&l[9], "Second"), Some(H::TYPE));
        assert_eq!(class_of(&l[10], "MaxItems"), None);
        assert_eq!(class_of(&l[11], "NewServer"), Some(H::FUNCTION));
        // Other languages keep reading a capital as a type.
        let l = lines("java", "Foo x = new Foo();\n");
        assert_eq!(class_of(&l[0], "Foo"), Some(H::TYPE));
    }

    #[test]
    fn java_uppercase_names_use_type_context_before_constant_spelling() {
        let l = lines(
            "java",
            "private final Map<UUID, List<URL>> orders = new LinkedHashMap<>();\n\
             UUID id();\n\
             record Buy(UUID id, long cents, String buyer) {}\n\
             void save(java.net.URL endpoint, UUID... ids) {}\n\
             API[] pending;\n\
             static final int MAX_ORDERS = 10_000;\n\
             return MAX_ORDERS;\n\
             if (count < MAX_ORDERS) ship();\n\
             if (HIGH < MAX_ORDERS && count > 0) ship();\n\
             return Limits.MAX_ORDERS;\n",
        );
        for (line, name) in [
            (0, "UUID"),
            (0, "URL"),
            (1, "UUID"),
            (2, "UUID"),
            (3, "URL"),
            (3, "UUID"),
            (4, "API"),
        ] {
            assert_eq!(
                class_of(&l[line], name),
                Some(H::TYPE),
                "line {line}, {name}"
            );
        }
        for line in &l[5..=9] {
            assert_eq!(class_of(line, "MAX_ORDERS"), Some(H::CONSTANT));
        }
        assert_eq!(class_of(&l[5], "10_000"), Some(H::NUMBER));
    }

    #[test]
    fn a_call_with_type_arguments_is_a_call() {
        let l = lines("typescript", "a = ref<Todo[]>(x)\nb = ref<'a' | 'b'>('a')\nc = reactive({})\nd = x < y\ne = i<n && n>(m)\n");
        for i in 0..3 {
            assert_eq!(class_of(&l[i], "ref").or(class_of(&l[i], "reactive")), Some(H::FUNCTION), "line {i}");
        }
        assert_eq!(class_of(&l[3], "x"), None);
        // `;`, braces and `=` inside the brackets are not type arguments.
        assert_eq!(class_of(&l[4], "i"), None);
    }

    #[test]
    fn an_assignment_is_a_key_in_a_settings_file_and_a_variable_in_code() {
        for name in ["python", "javascript", "ruby", "lua"] {
            let l = lines(name, "x = 2\n");
            assert_eq!(class_of(&l[0], "x"), None, "{name}");
        }
        for name in ["toml", "ini", "makefile"] {
            let l = lines(name, "x = 2\n");
            assert_eq!(class_of(&l[0], "x"), Some(H::PROPERTY), "{name}");
        }
        // After a comma or an opening parenthesis it is still a key.
        let l = lines("lua", "t = { x = 1, y = 2 }\n");
        assert_eq!(class_of(&l[0], "y"), Some(H::PROPERTY));
        let l = lines("kotlin", "f(a = 1)\n");
        assert_eq!(class_of(&l[0], "a"), Some(H::PROPERTY));
    }

    #[test]
    fn a_quoted_key_is_a_property_in_data_and_a_string_in_code() {
        let l = lines("json", "{\"a\": 1}\n");
        assert_eq!(class_of(&l[0], "\"a\""), Some(H::PROPERTY));
        for name in ["python", "javascript", "typescript"] {
            let l = lines(name, "d = {\"a\": 1, 'b': 2, c: 3}\n");
            assert_eq!(class_of(&l[0], "\"a\""), Some(H::STRING), "{name}");
            assert_eq!(class_of(&l[0], "'b'"), Some(H::STRING), "{name}");
        }
        // A name without quotes stays a key where the language has them.
        let l = lines("javascript", "d = {c: 3}\n");
        assert_eq!(class_of(&l[0], "c"), Some(H::PROPERTY));
    }

    #[test]
    fn single_quotes_have_no_escapes_where_the_language_says_so() {
        let l = lines("toml", "a = 'C:\\new\\table'\nb = \"x\\ty\"\n");
        assert!(l[0].iter().all(|t| t.1 != Some(H::STRING_ESCAPE)), "{:?}", l[0]);
        assert!(l[1].iter().any(|t| t.1 == Some(H::STRING_ESCAPE)));
        // Where escapes exist in single quotes, they stay.
        let l = lines("python", "a = 'x\\ty'\n");
        assert!(l[0].iter().any(|t| t.1 == Some(H::STRING_ESCAPE)));
    }

    #[test]
    fn an_escaped_dollar_in_typst_does_not_open_math() {
        let l = lines("typst", "a \\$5 and \\#x then $x^2$ end\n");
        assert_eq!(class_of(&l[0], "\\$"), Some(H::STRING_ESCAPE));
        assert_eq!(class_of(&l[0], "\\#"), Some(H::STRING_ESCAPE));
        assert_eq!(class_of(&l[0], "end"), None);
    }

    #[test]
    fn perl_documentation_is_a_comment_until_cut() {
        let l = lines("perl", "my $a = 1;\n=pod\n\nuse and my\n=cut\nmy $b = $a;\n$x = 3\n=1;\n");
        assert_eq!(class_of(&l[0], "my"), Some(H::KEYWORD));
        for line in &l[1..5] {
            assert!(line.iter().all(|t| t.1 == Some(H::COMMENT)), "{line:?}");
        }
        assert_eq!(class_of(&l[5], "my"), Some(H::KEYWORD));
        // An equals sign inside a statement is not a heading.
        assert_ne!(l[7][0].1, Some(H::COMMENT));
    }

    #[test]
    fn percent_literals_are_strings_and_regexes() {
        let l = lines("ruby", "a = %w[x y]\nb = %r{^/a/(\\d+)}i\nc = 5 % 2\n");
        assert_eq!(class_of(&l[0], "%w[x y]"), Some(H::STRING));
        assert_eq!(class_of(&l[1], "%r{^/a/(\\d+)}i"), Some(H::STRING_REGEX));
        assert_eq!(class_of(&l[2], "2"), Some(H::NUMBER));
    }

    #[test]
    fn long_lines_and_stray_quotes_stay_plain() {
        let l = lines("rust", "don't say \"hi\n");
        assert!(l[0].iter().all(|t| t.1.is_none() || t.0 != "don't"));
    }
}
