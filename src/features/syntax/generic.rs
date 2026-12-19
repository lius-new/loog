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
mod checkpoints;
mod code;
mod declarations;
mod markup;
mod prose;
mod rules;
mod style;
mod viewport;

pub(crate) use self::checkpoints::Build as CheckpointBuild;
pub(crate) use self::viewport::Viewports;

use self::rules::{Rules, State};
use super::TokenSpan;
use crate::domain::language::{Comments, Family, Highlight, LanguageDefinition};
use crate::features::highlighting::HighlightId;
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
    /// The last line boundary scanned, which makes adjacent rows cheap even
    /// when neither row falls on a sparse checkpoint.
    cursor: Option<(usize, State)>,
}

impl Entry {
    fn new(text: Weak<String>, definition: &LanguageDefinition) -> Self {
        let rules = compile(definition);
        Self {
            text,
            key: key_of(definition),
            marks: vec![(0, State::start(rules.family))],
            rules,
            cursor: None,
        }
    }

    fn reached(&mut self, pos: usize, state: State) {
        self.cursor = Some((pos, state));
        let next = self.marks.partition_point(|(at, _)| *at <= pos);
        if pos - self.marks[next - 1].0 >= MARK_EVERY {
            self.marks.insert(next, (pos, state));
        }
    }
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
fn state_at(
    text: &Arc<String>,
    start: usize,
    definition: &LanguageDefinition,
) -> (Arc<Rules>, State) {
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    cache.retain(|e| e.text.strong_count() > 0);
    let me = Arc::downgrade(text);
    let found = cache.iter().position(|e| Weak::ptr_eq(&e.text, &me));
    let mut entry = match found {
        Some(i) => cache.remove(i),
        None => Entry::new(me, definition),
    };
    if !entry.key.matches(definition) {
        entry = Entry::new(Arc::downgrade(text), definition);
    }
    let state = advance(text, start, &mut entry, None);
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
    let rest = text[eol..]
        .strip_prefix("\r\n")
        .or_else(|| text[eol..].strip_prefix('\n'))
        .unwrap_or("");
    &rest[..rest.find('\n').unwrap_or(rest.len())]
}

/// Scans forward from the nearest remembered state to `start`, remembering more.
fn advance(text: &str, start: usize, entry: &mut Entry, indexed: Option<(usize, State)>) -> State {
    let nearest = entry.marks.partition_point(|(at, _)| *at <= start);
    let (mut pos, mut state) = entry.marks[nearest.saturating_sub(1)];
    if let Some((at, known)) = indexed
        && pos <= at
    {
        (pos, state) = (at, known);
    }
    if let Some((at, known)) = entry.cursor
        && pos < at
        && at <= start
    {
        (pos, state) = (at, known);
    }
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
    let mut last = entry.marks[entry.marks.partition_point(|(at, _)| *at <= pos) - 1].0;
    while pos < start {
        pos = advance_line(text, pos, &entry.rules, &mut state);
        if pos - last >= MARK_EVERY && pos <= start {
            let at = entry.marks.partition_point(|(m, _)| *m < pos);
            if entry.marks.get(at).is_none_or(|(m, _)| *m != pos) {
                entry.marks.insert(at, (pos, state));
            }
            last = pos;
        }
    }
    if pos == start {
        entry.cursor = Some((pos, state));
    }
    state
}

fn advance_line(text: &str, at: usize, rules: &Rules, state: &mut State) -> usize {
    let eol = text[at..].find('\n').map_or(text.len(), |i| at + i);
    let line = text[at..eol].trim_end_matches('\r');
    if line.len() <= MAX_LINE_BYTES {
        scan_line(line, next_line(text, eol), rules, state, &mut |_, _| {});
    }
    (eol + 1).min(text.len())
}

fn scan_line(line: &str, next: &str, rules: &Rules, state: &mut State, emit: &mut code::Emit) {
    match rules.family {
        Family::Code => code::run(line, 0, rules, state, emit),
        Family::Html | Family::Xml | Family::Vue | Family::Svelte => {
            markup::line(line, rules, state, emit);
        }
        Family::Css | Family::Scss | Family::Less => style::run(line, 0, rules, state, emit),
        Family::Markdown
        | Family::Rst
        | Family::Diff
        | Family::Commit
        | Family::Ignore
        | Family::Attributes
        | Family::Latex
        | Family::Typst => prose::line(line, next, rules, state, emit),
    }
}

/// The spans of one line, clipped to `window` and tiling it.
fn spans(
    text: &str,
    line: &Range<usize>,
    window: &Range<usize>,
    source: &str,
    rules: &Rules,
    state: State,
) -> Vec<TokenSpan> {
    scanned_spans(text, line, window, source, rules, state).0
}

fn scanned_spans(
    text: &str,
    line: &Range<usize>,
    window: &Range<usize>,
    source: &str,
    rules: &Rules,
    mut state: State,
) -> (Vec<TokenSpan>, State) {
    let mut found: Vec<(Range<usize>, HighlightId)> = Vec::new();
    let next = next_line(text, line.end);
    scan_line(
        source.trim_end_matches('\r'),
        next,
        rules,
        &mut state,
        &mut |range, class| {
            if range.start < range.end && range.end <= source.len() {
                found.push((range, class));
            }
        },
    );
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
    (out, state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::language::Descriptor;

    type H = HighlightId;

    /// The classes of every line of `text`, as `(text, class)` pairs per line.
    fn lines<'a>(name: &str, text: &'a str) -> Vec<Vec<(&'a str, Option<H>)>> {
        descriptor_lines(&description(name), text)
    }

    fn description(name: &str) -> Descriptor {
        let json = crate::domain::language::fallback::DESCRIPTIONS
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("no built-in description `{name}`"))
            .1;
        Descriptor::parse(json).unwrap()
    }

    fn descriptor_lines<'a>(
        description: &Descriptor,
        text: &'a str,
    ) -> Vec<Vec<(&'a str, Option<H>)>> {
        let rules = Rules::new(
            &description.name,
            &description.comments,
            &description.highlight,
        );
        let mut state = State::start(rules.family);
        let mut out = Vec::new();
        let mut pos = 0;
        while pos <= text.len() {
            let eol = text[pos..].find('\n').map_or(text.len(), |i| pos + i);
            let line = pos..eol;
            let carried = state;
            let tokens = spans(text, &line, &line, &text[line.clone()], &rules, carried);
            scan_line(
                &text[line.clone()],
                next_line(text, eol),
                &rules,
                &mut state,
                &mut |_, _| {},
            );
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

    fn class_of(line: &[(&str, Option<H>)], word: &str) -> Option<H> {
        line.iter()
            .find(|(t, _)| t.trim() == word)
            .and_then(|(_, c)| *c)
    }

    #[test]
    fn every_built_in_description_loads_and_compiles() {
        for (name, json) in crate::domain::language::fallback::DESCRIPTIONS {
            let d = Descriptor::parse(json).unwrap_or_else(|e| panic!("{name}: {e}"));
            d.validate(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    #[test]
    fn configured_syntax_works_under_a_different_language_name() {
        let raw = r##"auto raw = R"tag(a "quote")tag";"##;
        for (name, text, token, class) in [
            (
                "go",
                "type Item struct {\n Name string\n}",
                "Name",
                H::PROPERTY,
            ),
            ("cpp", raw, r##"R"tag(a "quote")tag""##, H::STRING),
            ("less", "@gap: 1.5rem;", "@gap", H::VARIABLE),
        ] {
            let before = lines(name, text);
            assert!(
                before
                    .iter()
                    .any(|line| class_of(line, token) == Some(class)),
                "{name}"
            );
            let mut description = description(name);
            description.name = "renamed".into();
            assert_eq!(descriptor_lines(&description, text), before, "{name}");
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
        let l = lines(
            "python",
            "def area(self, w: int) -> Shape:\n    return area(w)\n",
        );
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
    fn fenced_languages_use_descriptor_aliases_and_stylesheet_families() {
        let l = lines(
            "markdown",
            "```C++\nauto item = 0;\n```\n```C#\nint item = 0;\n```\n```less\n@gap: 4px;\n```\n",
        );
        assert_eq!(class_of(&l[1], "auto"), Some(H::KEYWORD));
        assert_eq!(class_of(&l[4], "int"), Some(H::TYPE_BUILTIN));
        assert_eq!(class_of(&l[7], "@gap"), Some(H::VARIABLE));
    }

    #[test]
    fn braces_open_declarations_in_css() {
        let l = lines("css", ".a:hover {\n  color: #fff;\n}\n");
        assert_eq!(class_of(&l[0], ".a"), Some(H::TYPE));
        assert_eq!(class_of(&l[1], "color"), Some(H::PROPERTY));
        assert_eq!(class_of(&l[1], "#fff"), Some(H::NUMBER));
    }

    #[test]
    fn markup_metadata_selects_embedded_languages_across_lines() {
        let vue = lines(
            "vue",
            "<script setup lang=\n\"ts\">\ninterface Entry { size: number }\n</SCRIPT >\n\
             <style lang=\"scss\">\n$accent: #42b883;\n</style>\n",
        );
        assert_eq!(class_of(&vue[2], "interface"), Some(H::KEYWORD));
        assert_eq!(class_of(&vue[2], "number"), Some(H::TYPE_BUILTIN));
        assert_eq!(class_of(&vue[5], "$accent"), Some(H::VARIABLE_PARAMETER));
        assert_eq!(class_of(&vue[5], "#42b883"), Some(H::NUMBER));

        let html = lines(
            "html",
            "<script type=application/ld+json>\n{\"price\": 0}\n</script>\n\
             <a href=\"/?a=1&amp;\nb=2&#x41;\">text</a>\n",
        );
        assert_eq!(class_of(&html[1], "\"price\""), Some(H::PROPERTY));
        assert_eq!(class_of(&html[3], "&amp;"), Some(H::STRING_ESCAPE));
        assert_eq!(class_of(&html[4], "&#x41;"), Some(H::STRING_ESCAPE));
    }

    #[test]
    fn xml_doctype_and_cdata_keep_their_own_boundaries() {
        let l = lines(
            "xml",
            "<!DOCTYPE root [\n<!ELEMENT root (child)>\n]>\n\
             <root><![CDATA[\n<x attr=\"value\">\n]]><child/></root>\n",
        );
        assert_eq!(class_of(&l[1], "ELEMENT"), Some(H::KEYWORD));
        assert_eq!(l[4], vec![("<x attr=\"value\">", None)]);
        assert_eq!(class_of(&l[5], "child"), Some(H::TAG));
    }

    #[test]
    fn stylesheet_modes_keep_declarations_and_interpolation_distinct() {
        let css = lines(
            "css",
            "@page :first { color: var(--accent); }\n\
             @container sidebar (inline-size > 30em) { .box { color: red; } }\n",
        );
        assert_eq!(class_of(&css[0], ":first"), Some(H::ATTRIBUTE));
        assert_eq!(class_of(&css[0], "--accent"), Some(H::VARIABLE_PARAMETER));
        assert_eq!(class_of(&css[1], "inline-size"), Some(H::PROPERTY));
        let sass = lines(
            "scss",
            ".a { font: { family: $stack; } content: \"#{$gap}\"; }\n",
        );
        assert_eq!(class_of(&sass[0], "font"), Some(H::PROPERTY));
        assert_eq!(class_of(&sass[0], "$gap"), Some(H::VARIABLE_PARAMETER));
        let less = lines(
            "less",
            "@gap: 4px;\n.a-@{index} { width: ~\"calc(10px + @{gap})\"; }\n.mix(4);\n",
        );
        assert_eq!(class_of(&less[0], "@gap"), Some(H::VARIABLE));
        assert_eq!(class_of(&less[1], "index"), Some(H::VARIABLE));
        assert_eq!(class_of(&less[1], "gap"), Some(H::VARIABLE));
        assert_eq!(class_of(&less[2], ".mix"), Some(H::FUNCTION));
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
        sources.extend(
            crate::domain::language::fallback::DESCRIPTIONS
                .iter()
                .copied(),
        );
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
        sources.extend(
            crate::domain::language::fallback::DESCRIPTIONS
                .iter()
                .copied(),
        );
        let registry = crate::domain::language::Registry::from_sources(&sources, &[]).unwrap();
        let definition = registry.definition(registry.language_by_name("rust").unwrap());
        let mut source = String::new();
        while source.len() < 3 << 20 {
            source.push_str("fn demo(x: u32) -> u32 { /* c */ x + 1 } // tail\n");
        }
        let text = Arc::new(source);
        let tail = text.len() - 200;
        let line_start = text[..tail].rfind('\n').map_or(0, |i| i + 1);
        let line = line_start
            ..text[line_start..]
                .find('\n')
                .map_or(text.len(), |i| line_start + i);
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
        assert_eq!(class_of(&l[0], "APP"), Some(H::VARIABLE));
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
        let l = lines(
            "lua",
            "-- Note: see below\n--[[ Block: one\ntwo and ]] x = 1\n",
        );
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
        assert_eq!(class_of(&l[1], "MaxItems"), Some(H::CONSTANT));
        assert_eq!(class_of(&l[2], "taxRate"), Some(H::CONSTANT));
        assert_eq!(class_of(&l[4], "ErrFull"), Some(H::VARIABLE));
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
    fn a_go_raw_string_ends_at_its_backtick_after_a_backslash() {
        let src = "if strings.Contains(n, `\\`) {\n\treturn nil\n}\n";
        let l = lines("go", src);
        assert_eq!(class_of(&l[1], "return"), Some(H::KEYWORD));
        assert_ne!(class_of(&l[1], "nil"), Some(H::STRING));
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
        let l = lines(
            "typescript",
            "a = ref<Todo[]>(x)\nb = ref<'a' | 'b'>('a')\nc = reactive({})\nd = x < y\ne = i<n && n>(m)\n",
        );
        for (i, line) in l.iter().enumerate().take(3) {
            assert_eq!(
                class_of(line, "ref").or(class_of(line, "reactive")),
                Some(H::FUNCTION),
                "line {i}"
            );
        }
        assert_eq!(class_of(&l[3], "x"), None);
        // `;`, braces and `=` inside the brackets are not type arguments.
        assert_eq!(class_of(&l[4], "i"), None);
    }

    #[test]
    fn an_assignment_is_a_key_in_a_settings_file_and_a_variable_in_code() {
        let l = lines("python", "x = 2\n");
        assert_eq!(class_of(&l[0], "x"), Some(H::VARIABLE));
        for name in ["javascript", "ruby", "lua"] {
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
    fn colons_keep_declarations_distinct_from_object_keys() {
        let ts = lines(
            "typescript",
            "declare const VERSION: string;\ninterface Store {\n  size?: number;\n  append(event: Event): void;\n}\nconst flags = {debug: false};\n",
        );
        assert_eq!(class_of(&ts[0], "declare"), Some(H::KEYWORD));
        assert_eq!(class_of(&ts[0], "VERSION"), Some(H::CONSTANT));
        assert_eq!(class_of(&ts[2], "size"), Some(H::PROPERTY));
        assert_eq!(class_of(&ts[3], "event"), Some(H::VARIABLE_PARAMETER));
        assert_eq!(class_of(&ts[5], "debug"), Some(H::PROPERTY));

        let dart = lines("dart", "case 0:\n  return total;\n");
        assert_eq!(class_of(&dart[0], "case"), Some(H::KEYWORD));
        let yaml = lines("yaml", "flags: {debug: false, yes: yes}\n");
        assert_eq!(class_of(&yaml[0], "debug"), Some(H::PROPERTY));
    }

    #[test]
    fn methods_enums_and_constructors_keep_distinct_roles() {
        let java = lines(
            "java",
            "enum Side { BUY(1), SELL(2);\n  Side(int code) {}\n  void order(int amount) { buy(amount); }\n}\ncase Buy b when ready() -> b;\n",
        );
        assert_eq!(class_of(&java[0], "BUY"), Some(H::CONSTANT));
        assert_eq!(class_of(&java[0], "SELL"), Some(H::CONSTANT));
        assert_eq!(class_of(&java[1], "Side"), Some(H::CONSTRUCTOR));
        assert_eq!(class_of(&java[1], "code"), Some(H::VARIABLE_PARAMETER));
        assert_eq!(class_of(&java[2], "amount"), Some(H::VARIABLE_PARAMETER));
        assert_eq!(class_of(&java[2], "buy"), Some(H::FUNCTION));
        assert_eq!(class_of(&java[4], "when"), Some(H::KEYWORD));

        let go = lines(
            "go",
            "type Entry struct {\n  SKU string\n}\ntype Store interface {\n  Get(ctx Context) Entry\n}\nx := p.SKU\n",
        );
        assert_eq!(class_of(&go[1], "SKU"), Some(H::PROPERTY));
        assert_eq!(class_of(&go[4], "ctx"), Some(H::VARIABLE_PARAMETER));
        assert_eq!(class_of(&go[6], "SKU"), Some(H::PROPERTY));
    }

    #[test]
    fn specialized_literals_resume_at_the_right_delimiter() {
        let rust = lines(
            "rust",
            "let v = r#\"a\n\\d and \"quotes\"\n\"#; let x = 1;\n",
        );
        assert_eq!(class_of(&rust[1], "\\d and \"quotes\""), Some(H::STRING));
        assert_eq!(class_of(&rust[2], "let"), Some(H::KEYWORD));

        let hcl = lines("hcl", "value = <<-END\n  #!/bin/bash\n  END\nnext = true\n");
        assert_eq!(class_of(&hcl[1], "#!/bin/bash"), Some(H::STRING));
        assert_eq!(class_of(&hcl[3], "true"), Some(H::CONSTANT_BUILTIN));

        let json5 = lines(
            "json5",
            "{ amount: .75, count: 10., $note: \"first\\\nsecond\" }\n",
        );
        assert_eq!(class_of(&json5[0], ".75"), Some(H::NUMBER));
        assert_eq!(class_of(&json5[0], "10."), Some(H::NUMBER));
        assert_eq!(class_of(&json5[0], "$note"), Some(H::PROPERTY));
        assert!(
            json5[1]
                .iter()
                .any(|(text, class)| text.contains("second") && *class == Some(H::STRING))
        );

        let r = lines("r", "#' @param name A name.\n");
        assert_eq!(class_of(&r[0], "#'"), Some(H::COMMENT_DOCUMENTATION));
        assert_eq!(class_of(&r[0], "@param"), Some(H::ATTRIBUTE));
    }

    #[test]
    fn lookahead_reads_past_windows_line_endings() {
        let plain = (
            "plaintext",
            r#"{"name":"plaintext","display_name":"Plain Text","badge":"TXT","variants":[{"id":"plaintext"}]}"#,
        );
        let markdown = crate::domain::language::fallback::DESCRIPTIONS
            .iter()
            .copied()
            .find(|(name, _)| *name == "markdown")
            .unwrap();
        let registry =
            crate::domain::language::Registry::from_sources(&[plain, markdown], &[]).unwrap();
        let definition = registry.definition(registry.language_by_name("markdown").unwrap());
        let text = Arc::new("Title\r\n=====\r\n".to_owned());
        assert_eq!(
            highlight(&text, &(0..5), &(0..5), definition)[0].class,
            Some(H::FUNCTION)
        );
    }

    #[test]
    fn prose_embeddings_resume_after_a_directive_or_fence() {
        let rst = lines(
            "rst",
            ".. code-block:: python\n   :linenos:\n\n   def greet():\n       pass\nOutside\n",
        );
        assert_eq!(class_of(&rst[1], ":linenos:"), Some(H::ATTRIBUTE));
        assert_eq!(class_of(&rst[3], "greet"), Some(H::FUNCTION));
        assert_eq!(class_of(&rst[5], "Outside"), None);

        let tex = lines(
            "latex",
            "\\begin{lstlisting}[language=Python]\ndef greet(): pass\n\\end{lstlisting}\nOutside\n",
        );
        assert_eq!(class_of(&tex[1], "greet"), Some(H::FUNCTION));
        assert_eq!(class_of(&tex[3], "Outside"), None);
    }

    #[test]
    fn patch_mail_notes_stay_plain_and_hunk_deletions_get_color() {
        let l = lines(
            "diff",
            "From 0000000000000000000000000000000000000000 Mon Sep 17 00:00:00 2001\nSubject: Example\n\n- Note\n---\ndiff --git a/f b/f\n@@ -1 +1 @@\n-old\n+new\n",
        );
        assert_eq!(class_of(&l[3], "- Note"), None);
        assert_eq!(class_of(&l[7], "old"), Some(H::KEYWORD));
        assert_eq!(class_of(&l[8], "new"), Some(H::STRING));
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
        assert!(
            l[0].iter().all(|t| t.1 != Some(H::STRING_ESCAPE)),
            "{:?}",
            l[0]
        );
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
        let l = lines(
            "perl",
            "my $a = 1;\n=pod\n\nuse and my\n=cut\nmy $b = $a;\n$x = 3\n=1;\n",
        );
        assert_eq!(class_of(&l[0], "my"), Some(H::KEYWORD));
        for line in &l[1..5] {
            assert!(
                line.iter().all(|t| t.1 == Some(H::COMMENT_DOCUMENTATION)),
                "{line:?}"
            );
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

    /// Checks `(line, word, class)` expectations against one source text and
    /// reports every miss with the tokens of its line.
    fn expect_roles(name: &str, text: &str, roles: &[(usize, &str, H)]) {
        let l = lines(name, text);
        let misses: Vec<String> = roles
            .iter()
            .filter(|(line, word, class)| class_of(&l[*line], word) != Some(*class))
            .map(|(line, word, class)| {
                format!(
                    "{name} line {line}: `{word}` should be {class:?}: {:?}",
                    l[*line]
                )
            })
            .collect();
        assert!(misses.is_empty(), "{}", misses.join("\n"));
    }

    #[test]
    fn c_family_scanners_keep_typedef_names_and_members() {
        expect_roles(
            "c",
            "typedef struct {\n  int x;\n} Point;\nint count = 0;\nvoid walk(Node *p) { p = p->next; }\n",
            &[
                (2, "Point", H::TYPE),
                (3, "count", H::VARIABLE),
                (4, "walk", H::FUNCTION),
                (4, "next", H::PROPERTY),
            ],
        );
        expect_roles(
            "objc",
            "@property (nonatomic) NSString *title;\n- (void)run {\n  [[self store] saveItem:item];\n}\n\
             typedef NS_ENUM(NSInteger, Mode) {\n  ModeA,\n  ModeB = 2\n};\n",
            &[
                (0, "title", H::PROPERTY),
                (1, "run", H::FUNCTION_METHOD),
                (2, "saveItem", H::FUNCTION_METHOD),
                (5, "ModeA", H::CONSTANT),
                (6, "ModeB", H::CONSTANT),
            ],
        );
    }

    #[test]
    fn csharp_attributes_properties_enums_and_queries_have_their_own_roles() {
        expect_roles(
            "csharp",
            "[Serializable]\nclass Order {\n  public int Total => 1;\n}\nenum Side { Buy, Sell }\n\
             from n in items\n  orderby n descending\n  select n;\n",
            &[
                (0, "Serializable", H::ATTRIBUTE),
                (2, "Total", H::PROPERTY),
                (4, "Buy", H::CONSTANT),
                (4, "Sell", H::CONSTANT),
                (5, "from", H::KEYWORD),
                (6, "orderby", H::KEYWORD),
                (6, "descending", H::KEYWORD),
                (7, "select", H::KEYWORD),
            ],
        );
    }

    #[test]
    fn build_and_container_files_name_their_variables_and_calls() {
        expect_roles(
            "cmake",
            "set(NAME value)\nfunction(my_func arg)\nendfunction()\nadd_executable(app main.c)\n",
            &[
                (0, "NAME", H::VARIABLE),
                (1, "my_func", H::FUNCTION),
                (3, "add_executable", H::FUNCTION),
            ],
        );
        expect_roles(
            "dockerfile",
            "ARG VERSION=1\nENV HOME /app\nLABEL maintainer=\"me\" \\\n  version=\"1\"\n",
            &[
                (0, "VERSION", H::VARIABLE),
                (1, "HOME", H::VARIABLE),
                (2, "maintainer", H::PROPERTY),
                (3, "version", H::PROPERTY),
            ],
        );
        expect_roles(
            "fish",
            "set -l name value\nfor item in $list\nend\n",
            &[(0, "name", H::VARIABLE), (1, "item", H::VARIABLE)],
        );
    }

    #[test]
    fn beam_languages_mark_modules_types_exports_and_parameters() {
        expect_roles(
            "erlang",
            "-module(greeter).\n-export([hello/1]).\n-type name() :: string().\nhello(Name) ->\n    ok.\n",
            &[
                (0, "greeter", H::MODULE),
                (1, "hello", H::FUNCTION),
                (2, "name", H::TYPE),
                (3, "hello", H::FUNCTION),
                (3, "Name", H::VARIABLE_PARAMETER),
            ],
        );
        expect_roles(
            "elixir",
            "@type t :: integer()\ndef greet(name) do\n  %User{name: \"a\", age: 3}\nend\n",
            &[
                (0, "t", H::TYPE),
                (1, "greet", H::FUNCTION),
                (2, "age", H::PROPERTY),
            ],
        );
    }

    #[test]
    fn functional_languages_tell_types_constructors_and_functions_apart() {
        expect_roles(
            "haskell",
            "data Shape = Circle Double | Square Double\ndata P = P { name :: String, age :: Int }\n\
             area (Circle r) = r\nr = Map.fromList (xs)\n",
            &[
                (0, "Circle", H::CONSTRUCTOR),
                (1, "name", H::PROPERTY),
                (1, "age", H::PROPERTY),
                (2, "area", H::FUNCTION),
                (3, "fromList", H::FUNCTION),
            ],
        );
        expect_roles(
            "ocaml",
            "type shape = Circle of float | Square\nlet rec area s = 1\ntype t = {\n  name : string;\n  mutable count : int;\n}\n",
            &[
                (0, "shape", H::TYPE),
                (0, "Circle", H::CONSTRUCTOR),
                (0, "Square", H::CONSTRUCTOR),
                (1, "area", H::FUNCTION),
                (3, "name", H::PROPERTY),
                (4, "count", H::PROPERTY),
            ],
        );
    }

    #[test]
    fn julia_keeps_annotations_macros_and_short_functions_distinct() {
        expect_roles(
            "julia",
            "module Geo\nabstract type Shape end\nfunction area(s::Circle, r::Float64)\nend\n\
             square(x) = x^2\nmacro twice(ex)\n",
            &[
                (0, "Geo", H::MODULE),
                (1, "type", H::KEYWORD),
                (2, "area", H::FUNCTION),
                (2, "s", H::VARIABLE_PARAMETER),
                (2, "Circle", H::TYPE),
                (4, "square", H::FUNCTION),
                (5, "twice", H::FUNCTION_MACRO),
            ],
        );
    }

    #[test]
    fn php_constants_enum_cases_and_parameters_follow_their_context() {
        expect_roles(
            "php",
            "echo Config::LIMIT;\nenum Suit {\n  case Hearts;\n}\nfunction greet(string $name) {}\n",
            &[
                (0, "LIMIT", H::CONSTANT),
                (2, "Hearts", H::CONSTANT),
                (4, "name", H::VARIABLE_PARAMETER),
            ],
        );
    }

    #[test]
    fn scala_and_swift_mark_parameters_lambdas_constructors_and_cases() {
        expect_roles(
            "scala",
            "def area(width: Int, height: Int): Int = 1\nval handler = run {\n  1\n}\n",
            &[
                (0, "area", H::FUNCTION),
                (0, "width", H::VARIABLE_PARAMETER),
                (0, "height", H::VARIABLE_PARAMETER),
                (1, "run", H::FUNCTION),
            ],
        );
        expect_roles(
            "swift",
            "let p = Point(x: 1)\nlet owner: Person\nenum Dir {\n  case north\n}\n",
            &[
                (0, "Point", H::CONSTRUCTOR),
                (1, "Person", H::TYPE),
                (3, "north", H::CONSTANT),
            ],
        );
    }

    #[test]
    fn sql_remembers_a_created_type_and_zig_tells_types_from_constants() {
        expect_roles(
            "sql",
            "CREATE TYPE mood AS ENUM ('sad');\nCREATE TABLE t (m mood);\n",
            &[(0, "mood", H::TYPE), (1, "mood", H::TYPE)],
        );
        expect_roles(
            "zig",
            "const Point = struct {\n    x: i32,\n};\nconst limit = 10;\npub fn main() void {}\n\
             const Err = error{\n    OutOfMemory,\n};\n",
            &[
                (0, "Point", H::TYPE),
                (1, "x", H::PROPERTY),
                (3, "limit", H::CONSTANT),
                (4, "main", H::FUNCTION),
                (6, "OutOfMemory", H::CONSTANT),
            ],
        );
    }

    #[test]
    fn git_list_files_draw_patterns_attributes_and_trailers() {
        expect_roles(
            "gitignore",
            "# note\n!keep.txt\nbuild/\n*.log\n[Oo]bj\n\\#x\n",
            &[
                (0, "# note", H::COMMENT),
                (1, "!", H::OPERATOR),
                (1, "keep.txt", H::STRING),
                (2, "build", H::TYPE),
                (2, "/", H::PUNCTUATION),
                (3, "*", H::OPERATOR),
                (3, ".log", H::STRING),
                (4, "[Oo]", H::STRING_REGEX),
                (5, "\\#", H::STRING_ESCAPE),
            ],
        );
        expect_roles(
            "gitattributes",
            "# note\n*.png binary -text\n*.sh eol=lf\n[attr]vendored linguist-vendored\n",
            &[
                (0, "# note", H::COMMENT),
                (1, "*", H::OPERATOR),
                (1, ".png", H::STRING),
                (1, "binary", H::ATTRIBUTE),
                (1, "-", H::OPERATOR),
                (1, "text", H::ATTRIBUTE),
                (2, "eol", H::ATTRIBUTE),
                (2, "lf", H::CONSTANT),
                (3, "[attr]", H::PUNCTUATION),
                (3, "vendored", H::ATTRIBUTE),
                (3, "linguist-vendored", H::ATTRIBUTE),
            ],
        );
        expect_roles(
            "gitcommit",
            "feat(ui)!: add panel (#12)\nSigned-off-by: Ada <ada@x.io>\nFixes #34\n# Please enter\n",
            &[
                (0, "feat", H::KEYWORD),
                (0, "ui", H::VARIABLE_PARAMETER),
                (0, "!", H::OPERATOR),
                (0, ":", H::PUNCTUATION),
                (0, "#12", H::NUMBER),
                (1, "Signed-off-by", H::PROPERTY),
                (1, "<ada@x.io>", H::STRING),
                (2, "#34", H::NUMBER),
                (3, "# Please enter", H::COMMENT),
            ],
        );
    }

    #[test]
    fn settings_files_read_sections_keys_and_their_own_comment_marks() {
        expect_roles(
            "gitconfig",
            "; note\n[remote \"origin\"]\n  autocrlf = true\n  url = a\n",
            &[
                (0, "; note", H::COMMENT),
                (1, "remote", H::TYPE),
                (1, "\"origin\"", H::STRING),
                (2, "autocrlf", H::PROPERTY),
                (2, "true", H::CONSTANT_BUILTIN),
                (3, "url", H::PROPERTY),
            ],
        );
        let ini_text = "# note\n[core]\nname = a ; tail\ncharset = utf-8\nratio = .5\n";
        expect_roles(
            "ini",
            ini_text,
            &[
                (0, "# note", H::COMMENT),
                (1, "core", H::TYPE),
                (2, "name", H::PROPERTY),
                (2, "; tail", H::COMMENT),
                (3, "charset", H::PROPERTY),
                (4, ".5", H::NUMBER),
            ],
        );
        // A hyphenated value keeps its digits out of the number colour.
        let l = lines("ini", ini_text);
        assert!(
            l[3].iter().all(|(_, class)| *class != Some(H::NUMBER)),
            "{:?}",
            l[3]
        );
    }

    #[test]
    fn makefile_targets_variables_and_define_blocks_stay_distinct() {
        let text =
            "CC := gcc\nall: main.o\nifeq (a,b)\ndefine BLOCK\ntext: not a key\nendef\nPORT = 1\n";
        expect_roles(
            "makefile",
            text,
            &[
                (0, "CC", H::PROPERTY),
                (1, "all", H::FUNCTION),
                (2, "ifeq", H::KEYWORD),
                (3, "define", H::KEYWORD),
                (5, "endef", H::KEYWORD),
                (6, "PORT", H::PROPERTY),
            ],
        );
        // The body of a `define` is text, not targets or variables.
        let l = lines("makefile", text);
        assert!(l[4].iter().all(|(_, class)| class.is_none()), "{:?}", l[4]);
    }

    #[test]
    fn server_configs_and_nix_expressions_keep_directives_keys_and_strings() {
        expect_roles(
            "nginx",
            "server {\n  listen 80;\n  location ~* \\.php$ {\n    root /var/www;\n  }\n}\n",
            &[
                (0, "server", H::KEYWORD),
                (1, "listen", H::FUNCTION),
                (1, "80", H::NUMBER),
                (2, "\\.php$", H::STRING_REGEX),
                (3, "root", H::FUNCTION),
            ],
        );
        let l = lines("nginx", "  root /var/www;\n");
        assert_eq!(class_of(&l[0], "/var/www"), None);

        let nix = "let\n  name = \"x\";\n  script = ''\n    echo ${name}\n  '';\nin { inherit name; version = \"1\"; }\n";
        expect_roles(
            "nix",
            nix,
            &[
                (0, "let", H::KEYWORD),
                (1, "name", H::PROPERTY),
                (2, "script", H::PROPERTY),
                (5, "in", H::KEYWORD),
                (5, "inherit", H::KEYWORD),
                (5, "version", H::PROPERTY),
            ],
        );
        // The indented string carries across lines and ends where `''` closes it.
        let l = lines("nix", nix);
        assert!(
            l[3].iter()
                .any(|(text, class)| text.contains("echo") && *class == Some(H::STRING)),
            "{:?}",
            l[3]
        );
    }

    #[test]
    fn powershell_graphql_and_protobuf_mark_their_declaration_shapes() {
        expect_roles(
            "powershell",
            "function Get-Item {\n  if ($a -eq 1 -and $b -ceq 2) { Get-Item -Force }\n}\nenum Color { Red; Green }\n",
            &[
                (0, "Get-Item", H::FUNCTION),
                (1, "-eq", H::OPERATOR),
                (1, "-and", H::OPERATOR),
                (1, "-ceq", H::OPERATOR),
                (1, "-Force", H::ATTRIBUTE),
                (3, "Red", H::CONSTANT),
                (3, "Green", H::CONSTANT),
            ],
        );
        expect_roles(
            "graphql",
            "type Query {\n  user(id: ID!): User\n}\nquery GetUser { user(id: 1) }\n",
            &[
                (0, "Query", H::TYPE),
                (1, "user", H::PROPERTY),
                (1, "ID", H::TYPE_BUILTIN),
                (3, "GetUser", H::FUNCTION),
            ],
        );
        expect_roles(
            "protobuf",
            "message Item {\n  string name = 1;\n  repeated int32 ids = 2;\n}\nservice Api { rpc Get(Item) returns (Item); }\n",
            &[
                (1, "name", H::PROPERTY),
                (2, "ids", H::PROPERTY),
                (4, "Get", H::FUNCTION),
            ],
        );
    }

    #[test]
    fn svelte_blocks_attributes_and_script_languages_follow_the_markup() {
        expect_roles(
            "svelte",
            "<script lang=\"ts\">\n  let count: number = 0;\n</script>\n{#if count > 1}\n<p on:click={() => count++}>hi</p>\n{/if}\n",
            &[
                (1, "let", H::KEYWORD),
                (1, "number", H::TYPE_BUILTIN),
                (3, "#if", H::KEYWORD),
                (3, "1", H::NUMBER),
                (4, "p", H::TAG),
                (4, "on:click", H::ATTRIBUTE),
                (5, "/if", H::KEYWORD),
            ],
        );
    }

    #[test]
    fn long_lines_and_stray_quotes_stay_plain() {
        let l = lines("rust", "don't say \"hi\n");
        assert!(l[0].iter().all(|t| t.1.is_none() || t.0 != "don't"));
    }
}
