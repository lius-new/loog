//! What language servers are asked without being told to: once the caret and
//! the text rest, the other places of the symbol, whether something can be
//! fixed here, the inlay hints and the folds.

use super::language::Question;
use super::*;
use crate::features::language_service::position::LineIndex;
use crate::features::language_service::reply;
use crate::features::providers::Feature;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

/// How long nothing has to change before the servers are asked.
const SETTLE: Duration = Duration::from_millis(300);
const POLL: Duration = Duration::from_millis(30);
/// Lines asked for on each side of the caret, and how far the caret moves
/// before they are asked for again.
const REACH: usize = 120;
const STRIDE: usize = 60;
const MAX_HINTS: usize = 3000;

/// Where the caret is, in which text.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Spot {
    pane: PaneId,
    file: FileId,
    version: u64,
    cursor: usize,
    anchor: Option<usize>,
}

/// The pane, the version of its text, the caret and the selection.
type Occurrence = (PaneId, u64, usize, Option<Range<usize>>);
/// A file longer than this is not searched for the word at the caret.
const MOST_SEARCHED: usize = 4 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct Ambient {
    /// Where the selected text or the caret's word appears, and the pane,
    /// version, caret and selection it was found for.
    occurrences: Option<(Occurrence, std::rc::Rc<Vec<Range<usize>>>)>,
    spot: Option<Spot>,
    since: Option<Instant>,
    highlight: Option<Question>,
    marked: Option<(Spot, Vec<Range<usize>>)>,
    actions: Option<Question>,
    bulb: Option<Spot>,
    inlay: Option<Question>,
    hinted: Option<(FileId, u64, usize)>,
    folding: Option<Question>,
    folded: Option<(FileId, u64)>,
    /// The folds the servers gave, with the text they are for.
    folds: std::collections::HashMap<FileId, (u64, Vec<Range<usize>>)>,
}

impl Ambient {
    pub(super) fn due(&self) -> Option<Duration> {
        let out = [&self.highlight, &self.actions, &self.inlay, &self.folding];
        if out.iter().any(|question| question.is_some()) {
            return Some(POLL);
        }
        self.since.map(|since| SETTLE.saturating_sub(since.elapsed()))
    }

    /// The folds a server gave for this text.
    pub(super) fn folds(&self, file: FileId, version: u64) -> Option<&[Range<usize>]> {
        let (of, ranges) = self.folds.get(&file)?;
        (*of == version && !ranges.is_empty()).then_some(ranges.as_slice())
    }

    /// Forgets what a caret or a text that has moved on was asked about.
    pub(super) fn drop_actions(&mut self) {
        self.actions = None;
    }
}

impl Shell {
    fn spot(&self) -> Option<Spot> {
        let pane = self.workspace.active_pane();
        let file = self.workspace.pane_document(pane)?;
        let editor = self.workspace.editor(pane)?;
        let selection = editor.selections()[0];
        Some(Spot {
            pane,
            file,
            version: editor.buffer().version(),
            cursor: selection.cursor,
            anchor: selection.range().and(selection.anchor),
        })
    }

    /// Notes that the caret or the text moved.
    pub(super) fn watch_caret(&mut self) {
        if self.language.services.is_none() {
            return;
        }
        let spot = self.spot();
        if self.language.ambient.spot == spot {
            return;
        }
        let ambient = &mut self.language.ambient;
        ambient.spot = spot;
        ambient.since = spot.map(|_| Instant::now());
        ambient.highlight = None;
        ambient.actions = None;
        ambient.bulb = None;
        // Staying on the symbol keeps its places marked.
        let still = ambient.marked.as_ref().zip(spot).is_some_and(|((then, ranges), now)| {
            then.file == now.file
                && then.version == now.version
                && now.anchor.is_none()
                && ranges.iter().any(|r| r.start <= now.cursor && now.cursor <= r.end)
        });
        match (&mut ambient.marked, spot) {
            (Some((then, _)), Some(now)) if still => *then = now,
            _ => ambient.marked = None,
        }
    }

    fn ask_around(&mut self, spot: Spot) {
        let pane = spot.pane;
        if spot.anchor.is_none() && self.language.ambient.marked.is_none() {
            let question = self.question(Feature::DocumentHighlight, pane, spot.cursor, Default::default());
            self.language.ambient.highlight = question;
        }
        // A menu that was asked for comes first: asking again would replace it.
        if self.language.wanted.is_none() {
            let range = self
                .workspace
                .editor(pane)
                .and_then(|editor| editor.selection())
                .unwrap_or(spot.cursor..spot.cursor);
            let extra = serde_json::json!({ "context": { "triggerKind": 2 } });
            let question = self.question_with(Feature::CodeAction, pane, range.start, |spec| {
                spec.range(range.end).extra(extra)
            });
            self.language.ambient.actions = question;
        }
        let Some(document) = self.workspace.core.documents.get(&spot.file) else { return };
        if document.buffer.is_file_backed() {
            return;
        }
        let buffer = &document.buffer;
        let line = buffer.line_of(spot.cursor);
        let lines = buffer.line_count();
        let start = buffer.line_start(line.saturating_sub(REACH));
        let end = buffer.line_end((line + REACH).min(lines - 1));
        if self.language.ambient.folded != Some((spot.file, spot.version)) {
            self.language.ambient.folded = Some((spot.file, spot.version));
            let question = self.question(Feature::FoldingRange, pane, 0, Default::default());
            self.language.ambient.folding = question;
        }
        let key = (spot.file, spot.version, line / STRIDE);
        if self.settings.language_features.inlay_hints && self.language.ambient.hinted != Some(key) {
            self.language.ambient.hinted = Some(key);
            let question = self.question_with(Feature::InlayHint, pane, start, |spec| spec.range(end));
            self.language.ambient.inlay = question;
        }
    }

    pub(super) fn poll_ambient(&mut self) -> bool {
        self.watch_caret();
        if self.language.ambient.since.is_some_and(|since| since.elapsed() >= SETTLE) {
            self.language.ambient.since = None;
            if let Some(spot) = self.language.ambient.spot {
                self.ask_around(spot);
            }
        }
        if !self.settings.language_features.inlay_hints {
            self.language.ambient.hinted = None;
            self.code.hints.clear();
        }
        let mut changed = self.poll_highlight();
        changed |= self.poll_bulb();
        changed |= self.poll_inlay();
        changed |= self.poll_folding();
        changed
    }

    /// A question that was answered, with the text it was about.
    fn answered(
        &self,
        slot: impl Fn(&Ambient) -> &Option<Question>,
    ) -> Option<crate::features::providers::Progress> {
        let progress = slot(&self.language.ambient).as_ref()?.handle.poll();
        progress.finished.then_some(progress)
    }

    fn poll_highlight(&mut self) -> bool {
        let Some(progress) = self.answered(|a| &a.highlight) else { return false };
        let Some(question) = self.language.ambient.highlight.take() else { return false };
        let (Some(text), Some(spot)) = (self.still(&question), self.language.ambient.spot) else {
            return false;
        };
        let mut ranges: Vec<Range<usize>> = progress
            .usable(Feature::DocumentHighlight)
            .iter()
            .flat_map(|part| reply::highlights(&part.value, part.encoding))
            .map(|highlight| highlight.span.bytes(&text))
            .filter(|range| !range.is_empty())
            .collect();
        ranges.sort_by_key(|range| range.start);
        ranges.dedup();
        // A single place is the one the caret is already on.
        if ranges.len() < 2 {
            return false;
        }
        self.language.ambient.marked = Some((spot, ranges));
        true
    }

    fn poll_bulb(&mut self) -> bool {
        let Some(progress) = self.answered(|a| &a.actions) else { return false };
        let Some(question) = self.language.ambient.actions.take() else { return false };
        if self.still(&question).is_none() {
            return false;
        }
        // Actions on the whole file are offered everywhere and say nothing.
        let worth = progress.usable(Feature::CodeAction).iter().any(|part| {
            reply::code_actions(&part.value, part.encoding)
                .iter()
                .any(|action| action.disabled.is_none() && !action.is_source())
        });
        self.language.ambient.bulb = self.language.ambient.spot.filter(|_| worth);
        worth
    }

    fn poll_inlay(&mut self) -> bool {
        let Some(progress) = self.answered(|a| &a.inlay) else { return false };
        let Some(question) = self.language.ambient.inlay.take() else { return false };
        let Some(text) = self.still(&question) else {
            self.language.ambient.hinted = None;
            return false;
        };
        let index = LineIndex::new(&text);
        let mut hints = Vec::new();
        for part in progress.usable(Feature::InlayHint) {
            for hint in reply::inlay_hints(&part.value, part.encoding) {
                let offset = index.offset(hint.position, hint.encoding);
                if !text.is_char_boundary(offset) || hint.label.is_empty() {
                    continue;
                }
                let pad = |wanted| if wanted { " " } else { "" };
                let shown = format!("{}{}{}", pad(hint.padding_left), hint.label, pad(hint.padding_right));
                hints.push((offset, shown.replace(['\n', '\r', '\t'], " ")));
            }
        }
        hints.sort_by_key(|hint| hint.0);
        hints.truncate(MAX_HINTS);
        let Some(document) = self.workspace.core.documents.get(&question.file) else { return false };
        self.code.set_hints(&document.buffer, Rc::new(hints));
        true
    }

    fn poll_folding(&mut self) -> bool {
        let Some(progress) = self.answered(|a| &a.folding) else { return false };
        let Some(question) = self.language.ambient.folding.take() else { return false };
        if self.still(&question).is_none() {
            self.language.ambient.folded = None;
            return false;
        }
        let Some(document) = self.workspace.core.documents.get(&question.file) else { return false };
        let buffer = &document.buffer;
        let lines = buffer.line_count();
        let mut ranges: Vec<Range<usize>> = progress
            .usable(Feature::FoldingRange)
            .iter()
            .flat_map(|part| reply::folding_ranges(&part.value))
            .filter_map(|fold| {
                let (first, last) = (fold.start_line as usize, fold.end_line as usize);
                (first < last && last < lines).then(|| {
                    let end = if last + 1 < lines { buffer.line_start(last + 1) } else { buffer.len() };
                    buffer.line_start(first)..end
                })
            })
            .collect();
        ranges.sort_by_key(|range| (range.start, std::cmp::Reverse(range.end)));
        ranges.dedup();
        if ranges.is_empty() {
            return false;
        }
        self.language.ambient.folds.insert(question.file, (question.version, ranges));
        self.forget_blocks(question.file);
        true
    }

    /// The places of the symbol under the caret, else what an extension marks.
    /// Every place in the file the one selection appears or, with none, the
    /// word the caret is in or just after, that word among them once there is
    /// another. Found once per move of the caret or edit.
    pub(super) fn occurrences(&mut self, pane: PaneId) -> std::rc::Rc<Vec<Range<usize>>> {
        let none = std::rc::Rc::new(Vec::new());
        let Some(editor) = self.workspace.editor(pane) else { return none };
        let buffer = editor.buffer();
        if editor.selections().len() != 1 || buffer.is_file_backed() || buffer.len() > MOST_SEARCHED {
            return none;
        }
        let (caret, selected) = (editor.cursor(), editor.selection());
        let key = (pane, buffer.version(), caret, selected.clone());
        if let Some((of, found)) = &self.language.ambient.occurrences {
            if *of == key {
                return found.clone();
            }
        }
        let is_word = |range: &Range<usize>| {
            !range.is_empty() && buffer.slice(range.clone()).chars().all(|ch| ch.is_alphanumeric() || ch == '_')
        };
        let (target, at_caret) = match selected {
            Some(range) => (Some(range), false),
            None => {
                let here = buffer.word_range(caret);
                let before = buffer.word_range(buffer.prev_grapheme(caret));
                let word = Some(here).filter(is_word).or_else(|| Some(before).filter(|word| word.end == caret && is_word(word)));
                (word, true)
            }
        };
        let mut found = Vec::new();
        if let Some(target) = target {
            found = buffer.other_occurrences(target.clone(), 0..buffer.line_count());
            if at_caret && !found.is_empty() {
                let at = found.partition_point(|other| other.start < target.start);
                found.insert(at, target);
            }
        }
        let found = std::rc::Rc::new(found);
        self.language.ambient.occurrences = Some((key, found.clone()));
        found
    }

    pub(super) fn tinted(&self, pane: PaneId) -> Vec<Range<usize>> {
        match &self.language.ambient.marked {
            Some((spot, ranges)) if spot.pane == pane && self.spot() == Some(*spot) => ranges.clone(),
            _ => self.highlights(pane),
        }
    }

    /// Whether `pane` has something to fix at its caret, and on which line.
    pub(super) fn bulb_line(&self, pane: PaneId) -> Option<usize> {
        let spot = self.language.ambient.bulb.filter(|spot| spot.pane == pane)?;
        if self.spot() != Some(spot) {
            return None;
        }
        Some(self.workspace.editor(pane)?.buffer().line_of(spot.cursor))
    }
}
