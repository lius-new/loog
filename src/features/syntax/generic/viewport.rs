//! Recent lines and sparse scan checkpoints for each open fallback viewport.

use super::super::{Source, TokenSpan, Window, WindowTokens};
use super::checkpoints::{Build, Index, Slice};
use super::{Entry, MAX_LINE_BYTES, TEXTS, advance, scanned_spans};
use crate::domain::{document::DocumentStamp, identity::FileId, language::LanguageDefinition};
use std::{
    collections::{HashMap, VecDeque},
    ops::Range,
    sync::Arc,
};

const MAX_LINES: usize = 512;
const LINE_BUDGET: usize = 1024 * 1024;

#[derive(Default)]
pub(crate) struct Viewports(Vec<Document>);

impl Viewports {
    pub(crate) fn highlight(
        &mut self,
        stamp: DocumentStamp,
        source: &Source,
        definition: &LanguageDefinition,
        windows: Vec<Window>,
    ) -> Vec<WindowTokens> {
        let previous = self.0.iter().position(|document| {
            let old = document.stamp;
            old.document == stamp.document
                && old.incarnation == stamp.incarnation
                && old.language_generation == stamp.language_generation
        });
        let mut document = previous
            .map(|index| self.0.remove(index))
            .filter(|document| document.entry.key.matches(definition))
            .unwrap_or_else(|| Document::new(stamp, source, definition));
        document.update(stamp, source, definition);
        let result = windows
            .into_iter()
            .filter(|window| window.range.end <= source.text.len())
            .map(|window| document.highlight(&source.text, window))
            .collect();
        self.0.insert(0, document);
        self.0.truncate(TEXTS);
        result
    }

    pub(crate) fn prepare_index(&mut self, stamp: DocumentStamp) -> Option<Build> {
        let document = self.0.iter_mut().find(|document| document.stamp == stamp)?;
        document.index.begin(stamp, &document.entry)
    }

    pub(crate) fn accepts(&self, build: &Build) -> bool {
        self.0.iter().any(|document| document.accepts(build))
    }

    pub(crate) fn publish(&mut self, build: &Build, slice: Slice) -> bool {
        let Some(document) = self.0.iter_mut().find(|document| document.accepts(build)) else {
            return false;
        };
        document.index.extend(slice);
        true
    }

    pub(crate) fn retain(&mut self, open: &[FileId]) {
        self.0
            .retain(|document| open.contains(&document.stamp.document));
    }
}

#[derive(Default)]
struct Recent {
    spans: HashMap<(usize, usize), Arc<[TokenSpan]>>,
    order: VecDeque<(usize, usize)>,
    bytes: usize,
}

impl Recent {
    fn insert(&mut self, key: (usize, usize), spans: Arc<[TokenSpan]>) {
        self.bytes += std::mem::size_of_val(spans.as_ref());
        self.order.push_back(key);
        self.spans.insert(key, spans);
        while self.order.len() > MAX_LINES || self.bytes > LINE_BUDGET {
            let first = self.order.pop_front().unwrap();
            self.bytes -= std::mem::size_of_val(self.spans.remove(&first).unwrap().as_ref());
        }
    }

    fn retain_prefix(&mut self, end: usize) {
        self.order.retain(|key| key.0 < end);
        let mut bytes = 0;
        self.spans.retain(|key, spans| {
            let keep = key.0 < end;
            if keep {
                bytes += std::mem::size_of_val(spans.as_ref());
            }
            keep
        });
        self.bytes = bytes;
    }
}

struct Document {
    stamp: DocumentStamp,
    entry: Entry,
    recent: Recent,
    index: Index,
}

impl Document {
    fn new(stamp: DocumentStamp, source: &Source, definition: &LanguageDefinition) -> Self {
        Self {
            stamp,
            entry: Entry::new(Arc::downgrade(&source.text), definition),
            recent: Recent::default(),
            index: Index::default(),
        }
    }

    fn accepts(&self, build: &Build) -> bool {
        self.index.accepts(self.stamp, &self.entry, build)
    }

    fn update(&mut self, stamp: DocumentStamp, source: &Source, definition: &LanguageDefinition) {
        if self.stamp == stamp && self.entry.text.as_ptr() == Arc::as_ptr(&source.text) {
            return;
        }
        let old = self.stamp;
        let Some(revisions) = source.changes_since_version(old.version, old.snapshot_identity)
        else {
            *self = Self::new(stamp, source, definition);
            return;
        };
        let prefix = revisions
            .iter()
            .flat_map(|revision| revision.edits.iter())
            .map(|edit| edit.old.start - edit.old_start_point.column)
            .min()
            .map(|first| {
                // A heading can depend on the edited line underneath it. The
                // carry *into* its predecessor is still valid, but tokens on that
                // predecessor and all later states must be rebuilt.
                let bytes = &source.text.as_bytes()[..first.saturating_sub(1)];
                bytes
                    .iter()
                    .rposition(|&b| b == b'\n')
                    .map_or(0, |at| at + 1)
            });
        if let Some(start) = prefix {
            self.recent.retain_prefix(start);
            self.entry.marks.retain(|(at, _)| *at <= start);
            if self.entry.cursor.is_some_and(|(at, _)| at > start) {
                self.entry.cursor = None;
            }
        }
        self.index.revise(prefix);
        self.stamp = stamp;
        self.entry.text = Arc::downgrade(&source.text);
    }

    fn highlight(&mut self, text: &str, window: Window) -> WindowTokens {
        let Window { line, range } = window;
        if range.is_empty() {
            return WindowTokens::fresh(range, Vec::new());
        }
        let (Some(source), true) = (
            text.get(line.clone())
                .filter(|line| line.len() <= MAX_LINE_BYTES),
            line.start <= range.start && range.end <= line.end,
        ) else {
            return WindowTokens::fresh(range.clone(), vec![TokenSpan { range, class: None }]);
        };
        let key = (line.start, line.end);
        let spans = if let Some(cached) = self.recent.spans.get(&key) {
            cached.clone()
        } else {
            let state = advance(
                text,
                line.start,
                &mut self.entry,
                self.index.before(line.start),
            );
            let (spans, following) =
                scanned_spans(text, &line, &line, source, &self.entry.rules, state);
            let spans: Arc<[TokenSpan]> = spans.into();
            if let Some(next) = following_line(text, &line, source) {
                self.entry.reached(next, following);
                self.recent.insert(key, spans.clone());
            }
            spans
        };
        let spans = if range == line {
            spans
        } else {
            clip(&spans, &range)
        };
        WindowTokens::fresh(range, spans)
    }
}

/// A transition can only be reused from one whole physical line to the next.
fn following_line(text: &str, line: &Range<usize>, source: &str) -> Option<usize> {
    if (line.start != 0 && text.as_bytes()[line.start - 1] != b'\n') || source.contains('\n') {
        return None;
    }
    let after = &text[line.end..];
    if after.starts_with("\r\n") {
        Some(line.end + 2)
    } else if after.starts_with('\n') {
        Some(line.end + 1)
    } else {
        after.is_empty().then_some(line.end)
    }
}

fn clip(spans: &[TokenSpan], range: &Range<usize>) -> Arc<[TokenSpan]> {
    let first = spans.partition_point(|span| span.range.end <= range.start);
    let last = spans.partition_point(|span| span.range.start < range.end);
    spans[first..last]
        .iter()
        .map(|span| TokenSpan {
            range: span.range.start.max(range.start)..span.range.end.min(range.end),
            class: span.class,
        })
        .collect::<Vec<_>>()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::{identity::FileId, language},
        features::highlighting::HighlightId as H,
    };
    use loog_editor_core::text::{EditKind, EditorMut, Selection, TextBuffer};

    fn builtin(name: &str) -> language::ResolvedLanguage {
        let mut sources = vec![(
            "plaintext",
            r#"{"name":"plaintext","display_name":"Plain Text","badge":"TXT","variants":[{"id":"plaintext"}]}"#,
        )];
        sources.extend_from_slice(language::fallback::DESCRIPTIONS);
        let registry = language::Registry::from_sources(&sources, &[]).unwrap();
        registry.default_resolved(registry.language_by_name(name).unwrap())
    }

    fn row(buffer: &TextBuffer, line: usize) -> Window {
        let range = buffer.line_range(line);
        Window {
            line: range.clone(),
            range,
        }
    }

    fn edit(buffer: &mut TextBuffer, range: Range<usize>, text: &str) {
        EditorMut::new(buffer, &mut Selection::default(), Vec::new())
            .replace(range, text, EditKind::Other)
            .unwrap();
    }

    #[test]
    fn repeated_and_out_of_order_viewport_windows_reuse_whole_lines() {
        let language = builtin("go");
        let buffer = TextBuffer::new(format!(
            "package demo\r\nvar big = `{}`\r\n/* comment\r\ncontinues */ var label = 12\r\n",
            "x".repeat(MAX_LINE_BYTES),
        ));
        let source = Source::new(&buffer);
        let stamp = DocumentStamp::new(FileId::new(1), 1, 0, &buffer);
        let tail = row(&buffer, 3);
        let mut clipped = tail.clone();
        clipped.range.start += 6;
        clipped.range.end -= 1;
        let windows = vec![
            tail.clone(),
            row(&buffer, 2),
            row(&buffer, 1),
            clipped,
            tail,
        ];
        let mut viewport = Viewports::default();
        let found = viewport.highlight(stamp, &source, language.definition(), windows.clone());
        for (actual, window) in found.iter().zip(&windows) {
            let expected = super::super::highlight(
                &source.text,
                &window.line,
                &window.range,
                language.definition(),
            );
            assert_eq!(actual.spans.as_ref(), expected);
        }
        assert!(Arc::ptr_eq(&found[0].spans, &found[4].spans));
        let again = viewport.highlight(stamp, &source, language.definition(), windows);
        assert!(Arc::ptr_eq(&again[0].spans, &found[0].spans));
    }

    #[test]
    fn edits_keep_valid_prefix_tokens_and_rebuild_multiline_state_afterward() {
        let language = builtin("go");
        let mut buffer = TextBuffer::new(format!(
            "package demo\r\n{}var value = marker\r\nvar next = 12\r\nvar last = 5\r\n",
            "var n = 1\r\n".repeat(2_200),
        ));
        let document = FileId::new(1);
        let mut viewport = Viewports::default();
        let stamp = DocumentStamp::new(document, 1, 0, &buffer);
        let start = buffer.text().find("marker").unwrap();
        let before = viewport.highlight(
            stamp,
            &Source::new(&buffer),
            language.definition(),
            vec![row(&buffer, 2000), row(&buffer, 2203)],
        );
        assert!(before[1].spans.iter().any(|s| s.class == Some(H::NUMBER)));
        edit(&mut buffer, start..start + "marker".len(), "/*");
        let after = viewport.highlight(
            DocumentStamp::new(document, 1, 0, &buffer),
            &Source::new(&buffer),
            language.definition(),
            vec![row(&buffer, 2000), row(&buffer, 2203)],
        );
        assert!(Arc::ptr_eq(&after[0].spans, &before[0].spans));
        assert!(after[1].spans.iter().all(|s| s.class == Some(H::COMMENT)));
    }

    #[test]
    fn editing_a_markdown_underline_invalidates_its_preceding_line() {
        let language = builtin("markdown");
        let mut buffer = TextBuffer::new("Title\n====\n");
        let document = FileId::new(1);
        let mut viewport = Viewports::default();
        let mut highlight = |buffer: &TextBuffer| {
            viewport
                .highlight(
                    DocumentStamp::new(document, 1, 0, buffer),
                    &Source::new(buffer),
                    language.definition(),
                    vec![row(buffer, 0)],
                )
                .remove(0)
                .spans
        };
        let before = highlight(&buffer);
        assert!(before.iter().any(|span| span.class.is_some()));
        edit(&mut buffer, 6..10, "text");
        let after = highlight(&buffer);
        assert!(after.iter().all(|span| span.class.is_none()));
    }

    #[test]
    fn prepared_checkpoints_preserve_multiline_state_and_reject_stale_work() {
        let language = builtin("go");
        let mut viewport = Viewports::default();
        let mut buffer = TextBuffer::new(format!(
            "package demo\r\nvar raw = `\r\n{}end`\r\n",
            "multiline string contents\r\n".repeat(24_000),
        ));
        let document = FileId::new(1);
        let stamp = DocumentStamp::new(document, 1, 0, &buffer);
        let source = Source::new(&buffer);
        viewport.highlight(stamp, &source, language.definition(), vec![row(&buffer, 0)]);
        let owners = Arc::strong_count(&source.text);
        let mut build = viewport.prepare_index(stamp).unwrap();
        assert_eq!(Arc::strong_count(&source.text), owners);
        assert!(viewport.prepare_index(stamp).is_none());

        let slice = build.slice().unwrap();
        assert!(!slice.complete);
        assert!(viewport.publish(&build, slice));
        let window = row(&buffer, 1_000);
        let (at, _) = viewport.0[0].index.before(window.line.start).unwrap();
        assert!(window.line.start - at < 2_048);
        let actual =
            viewport.highlight(stamp, &source, language.definition(), vec![window.clone()]);
        let expected = super::super::highlight(
            &source.text,
            &window.line,
            &window.range,
            language.definition(),
        );
        assert_eq!(actual[0].spans.as_ref(), expected);
        assert!(
            actual[0]
                .spans
                .iter()
                .all(|span| span.class == Some(H::STRING))
        );

        let stale = build.slice().unwrap();
        let opener = buffer.text().find('`').unwrap();
        edit(&mut buffer, opener..opener + 1, "0");
        let current = viewport.highlight(
            DocumentStamp::new(document, 1, 0, &buffer),
            &Source::new(&buffer),
            language.definition(),
            vec![row(&buffer, 1_000)],
        );
        assert!(
            current[0]
                .spans
                .iter()
                .all(|span| span.class != Some(H::STRING))
        );
        assert!(!viewport.accepts(&build));
        assert!(!viewport.publish(&build, stale));
        assert!(viewport.0[0].index.before(window.line.start).is_none());
    }
}
