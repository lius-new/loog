//! Commands on the code in front: places a server names, the way back from them,
//! selection by syntax, signatures, hierarchies, lenses and snippet tab stops.

use super::hover::{Card, PeekView, SignatureView};
use super::pick::{Head, PickItem};
use super::language::{Info, Question};
use super::menus::list_menu;
use super::*;
use crate::app::jump_history::Mark;
use crate::domain::notification_center::Severity;
use crate::features::keys::actions::Action as A;
use crate::features::language_service::reply::{self, Span};
use crate::features::language_service::snippet::Transform;
use crate::features::language_service::uri;
use crate::features::localization::{tr, tr_dynamic, tr_with};
use crate::features::providers::{Feature, Part, RequestSpec};
use crate::ui::palette::Choice;
use loog_editor_core::text::{EditKind, Selection};
use serde_json::json;
use std::ops::Range;
use std::sync::Arc;

/// Lines of the target a peek shows.
const PEEK_LINES: usize = 12;

/// What a question asked from here is for.
pub(crate) enum Ask {
    Go(Feature),
    Peek,
    Signature,
    Grow,
    Format,
    Prepare(Feature),
    Related(Feature),
    Lenses,
}

#[derive(Default)]
pub(crate) struct CodeState {
    asked: Option<(Ask, Question)>,
    /// Lenses still waiting for their command, and the ones that have it.
    lenses: Vec<Question>,
    lens_commands: Vec<(u64, serde_json::Value)>,
    signature: Option<reply::SignatureHelp>,
    /// The signature was asked for by typing, so none is nothing to report.
    quiet: bool,
    peek: Option<(PathBuf, Span)>,
    /// Enclosing ranges around the caret and the selections grown through.
    chain: Vec<Range<usize>>,
    grown: Vec<Range<usize>>,
    last_grown: Option<(u64, Range<usize>)>,
    pub(super) snippet: Option<Snippet>,
}

/// A snippet being filled in.
pub(crate) struct Snippet {
    pane: PaneId,
    file: FileId,
    /// The text the ranges describe.
    text: String,
    stops: Vec<Stop>,
    at: usize,
}

#[derive(Clone)]
pub(crate) struct Stop {
    /// The first range is the stop; the others mirror it.
    pub(crate) ranges: Vec<Range<usize>>,
    pub(crate) choices: Vec<String>,
    pub(crate) transforms: Vec<Option<Transform>>,
}

/// The ranges of `stops` after `before` became `after` by typing in stop `at`,
/// with the caret left at `caret`. `None` once an edit cuts across a stop.
fn moved(stops: &[Stop], at: usize, before: &str, after: &str, caret: usize) -> Option<Vec<Stop>> {
    let (old, new) = (before.as_bytes(), after.as_bytes());
    if old == new {
        return Some(stops.to_vec());
    }
    let tail = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let tail = tail
        .min(new.len().saturating_sub(caret))
        .min(old.len())
        .min(new.len());
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let head = head.min(old.len() - tail).min(new.len() - tail);
    let (old_end, new_end) = (old.len() - tail, new.len() - tail);
    let shift = |offset: usize| offset + new_end - old_end;
    let current = stops.get(at)?.ranges.first()?.clone();
    // An edit outside the stop being filled in ends the session.
    if head < current.start || old_end > current.end {
        return None;
    }
    let mut stops = stops.to_vec();
    for (index, stop) in stops.iter_mut().enumerate() {
        for (occurrence, range) in stop.ranges.iter_mut().enumerate() {
            if index == at && occurrence == 0 {
                range.end = shift(range.end);
            } else if range.start >= old_end {
                *range = shift(range.start)..shift(range.end);
            } else if range.end > head {
                // It holds the edit, as a placeholder around this one does.
                if range.start > head || range.end < old_end {
                    return None;
                }
                range.end = shift(range.end);
            }
        }
    }
    Some(stops)
}

fn location_of(path: &Path, span: &Span, root: Option<&Path>) -> String {
    let shown = root
        .and_then(|root| path.strip_prefix(root).ok())
        .unwrap_or(path);
    format!("{}:{}", shown.display(), span.start.line + 1)
}

impl Shell {
    /// Whether the command was one of these.
    pub(super) fn code_command(&mut self, action: Action) -> bool {
        match action {
            A::GoToDeclaration => {
                self.ask_code(Ask::Go(Feature::Declaration), Feature::Declaration)
            }
            A::GoToTypeDefinition => {
                self.ask_code(Ask::Go(Feature::TypeDefinition), Feature::TypeDefinition)
            }
            A::GoToImplementation => {
                self.ask_code(Ask::Go(Feature::Implementation), Feature::Implementation)
            }
            A::PeekDefinition => self.ask_code(Ask::Peek, Feature::Definition),
            A::OpenPeekTarget => self.open_peek(),
            A::ClosePeek => self.close_info(),
            A::GoBack => self.walk_history(false),
            A::GoForward => self.walk_history(true),
            A::GoToDiagnostic => self.step_diagnostic(true),
            A::GoToPreviousDiagnostic => self.step_diagnostic(false),
            A::GoToConflict => self.step_conflict(true),
            A::GoToPreviousConflict => self.step_conflict(false),
            A::ShowSignatureHelp => {
                self.ask_code_with(Ask::Signature, Feature::SignatureHelp, |spec| {
                    spec.extra(json!({ "context": { "triggerKind": 1, "isRetrigger": false } }))
                })
            }
            A::NextSignature => self.step_signature(1),
            A::PreviousSignature => self.step_signature(-1),
            A::SelectLargerSyntaxNode => self.grow_selection(),
            A::SelectSmallerSyntaxNode => self.shrink_selection(),
            A::FormatSelections => self.format_selection(),
            A::ShowCallHierarchy => self.ask_hierarchy(Feature::IncomingCalls),
            A::ShowOutgoingCalls => self.ask_hierarchy(Feature::OutgoingCalls),
            A::ShowSupertypes => self.ask_hierarchy(Feature::Supertypes),
            A::ShowSubtypes => self.ask_hierarchy(Feature::Subtypes),
            A::ShowCodeLenses => self.ask_code(Ask::Lenses, Feature::CodeLens),
            A::NextSnippetTabstop => self.step_stop(true),
            A::PreviousSnippetTabstop => self.step_stop(false),
            A::ShowSnippetChoices => self.show_choices(),
            A::InspectHighlight => self.inspect_highlight(),
            A::ShowQueryProblems => self.show_query_problems(),
            _ => return false,
        }
        true
    }

    /// Asks for the parameters of a call as its arguments are typed, and
    /// puts them away when it is closed.
    pub(super) fn typed_for_signature(&mut self, typed: char) {
        let shown = self.language.info.as_ref().is_some_and(|info| matches!(info.card, Card::Signature(_)));
        if typed == ')' && shown {
            self.close_info();
            return;
        }
        if !matches!(typed, '(' | ',') && !shown {
            return;
        }
        let Some((pane, offset)) = self.caret() else { return };
        let context = json!({ "triggerKind": 2, "triggerCharacter": typed.to_string(), "isRetrigger": shown });
        if let Some(question) = self.question_with(Feature::SignatureHelp, pane, offset, |spec| spec.extra(json!({ "context": context }))) {
            self.code_state.asked = Some((Ask::Signature, question));
            self.code_state.quiet = true;
        }
    }

    fn caret(&self) -> Option<(PaneId, usize)> {
        let pane = self.workspace.active_pane();
        Some((pane, self.workspace.editor(pane)?.cursor()))
    }

    fn ask_code(&mut self, ask: Ask, feature: Feature) {
        self.ask_code_with(ask, feature, |spec| spec);
    }

    fn ask_code_with(
        &mut self,
        ask: Ask,
        feature: Feature,
        tune: impl FnOnce(RequestSpec) -> RequestSpec,
    ) {
        let Some((pane, offset)) = self.caret() else {
            return;
        };
        match self.question_with(feature, pane, offset, tune) {
            Some(question) => self.code_state.asked = Some((ask, question)),
            None => self.tell(Severity::Info, tr("No language service for this file")),
        }
    }

    /// When the window wants to be woken for these questions.
    pub(super) fn code_waiting(&self) -> bool {
        self.code_state.asked.is_some() || !self.code_state.lenses.is_empty()
    }

    pub(super) fn poll_code(&mut self) -> bool {
        let lenses = self.poll_lenses();
        let Some((_, question)) = &self.code_state.asked else {
            return lenses;
        };
        let progress = question.handle.poll();
        if !progress.finished {
            return lenses;
        }
        let Some((ask, question)) = self.code_state.asked.take() else {
            return lenses;
        };
        let Some(text) = self.still(&question) else {
            return lenses;
        };
        match ask {
            Ask::Go(feature) => self.arrive_at(feature, &progress.usable(feature)),
            Ask::Peek => self.show_peek(&question, &progress.usable(Feature::Definition)),
            Ask::Signature => {
                let answered = progress
                    .usable(Feature::SignatureHelp)
                    .iter()
                    .find_map(|part| Some((part.server.to_string(), reply::signature_help(&part.value)?)))
                    .filter(|(_, help)| !help.signatures.is_empty());
                let server = answered.as_ref().map(|(server, _)| server.clone()).unwrap_or_default();
                self.code_state.signature = answered.map(|(_, help)| help);
                if self.code_state.signature.is_none() {
                    if !std::mem::take(&mut self.code_state.quiet) {
                        self.tell(Severity::Info, tr("No signature here"));
                    }
                } else {
                    self.code_state.quiet = false;
                    self.show_signature(&question, server);
                }
            }
            Ask::Grow => {
                self.code_state.chain = progress
                    .usable(Feature::SelectionRange)
                    .iter()
                    .map(|part| reply::selection_chain(&part.value, part.encoding))
                    .find(|chain| !chain.is_empty())
                    .unwrap_or_default()
                    .iter()
                    .map(|span| span.bytes(&text))
                    .collect();
                self.grow_step();
            }
            Ask::Format => {
                self.apply_formatting(&question, &progress.usable(Feature::RangeFormatting))
            }
            Ask::Prepare(relation) => {
                self.ask_related(relation, &question, &progress.usable(prepare_of(relation)))
            }
            Ask::Related(relation) => self.list_related(relation, &progress.usable(relation)),
            Ask::Lenses => self.collect_lenses(&question, &progress.usable(Feature::CodeLens)),
        }
        true
    }

    // ---- places ----------------------------------------------------------------

    fn first_location(parts: &[Arc<Part>]) -> Option<(PathBuf, Span)> {
        parts
            .iter()
            .find_map(|part| {
                reply::locations(&part.value, part.encoding)
                    .into_iter()
                    .next()
            })
            .and_then(|found| Some((found.resource.local_path()?.to_path_buf(), found.span)))
    }

    fn arrive_at(&mut self, feature: Feature, parts: &[Arc<Part>]) {
        let mut found: Vec<_> = parts.iter().flat_map(|part| reply::locations(&part.value, part.encoding)).map(|at| (at.resource, at.span.start)).collect();
        found.dedup();
        if found.len() > 1 {
            return self.show_places(feature, parts);
        }
        match Self::first_location(parts) {
            Some((path, span)) => self.jump(path, move |text| span.bytes(text)),
            None => self.tell(Severity::Info, tr("Nothing was found there")),
        }
    }

    fn mark(&self) -> Option<Mark> {
        let path = self.workspace.active_path()?.to_path_buf();
        let editor = self.workspace.active_editor()?;
        let text = editor.buffer().text();
        let cursor = editor.cursor().min(text.len());
        let start = text[..cursor].rfind('\n').map_or(0, |at| at + 1);
        let line = text[..start].matches('\n').count();
        Some(Mark {
            path,
            line,
            column: cursor - start,
        })
    }

    /// Remembers where the person is, before going somewhere else.
    pub(super) fn leave_mark(&mut self) {
        if let Some(mark) = self.mark() {
            self.places.visit(mark);
        }
    }

    fn walk_history(&mut self, forward: bool) {
        let Some(here) = self.mark() else { return };
        let found = if forward {
            self.places.forward(here)
        } else {
            self.places.back(here)
        };
        let Some(Mark { path, line, column }) = found else {
            return;
        };
        self.arrive(path, move |text| {
            let start = text
                .split_inclusive('\n')
                .take(line)
                .map(str::len)
                .sum::<usize>();
            let end = text[start..].find('\n').map_or(text.len(), |at| start + at);
            let mut at = (start + column).min(end);
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            at..at
        });
        self.focus = Focus::Text;
    }

    pub(super) fn go_to_line(&mut self, typed: &str) {
        let mut parts = typed
            .split(':')
            .map(|part| part.trim().parse::<usize>().ok());
        let Some(Some(line)) = parts.next() else {
            self.tell(Severity::Info, tr("Type a line number, or line:column"));
            return;
        };
        let column = parts.next().flatten().unwrap_or(1).saturating_sub(1);
        self.leave_mark();
        let Some((pane, _)) = self.caret() else {
            return;
        };
        let Some(mut editor) = self.workspace.editor_mut(pane) else {
            return;
        };
        let text = editor.buffer().text();
        let lines = text.matches('\n').count();
        let line = line.saturating_sub(1).min(lines);
        let start = text
            .split_inclusive('\n')
            .take(line)
            .map(str::len)
            .sum::<usize>();
        let rest = text[start..].split(['\r', '\n']).next().unwrap_or_default();
        let at = start
            + rest
                .char_indices()
                .nth(column)
                .map_or(rest.len(), |(at, _)| at);
        editor.set_selection(Selection::caret(at));
        (self.focus, self.follow) = (Focus::Text, true);
    }

    fn select_offsets(&mut self, at: Range<usize>) {
        let Some((pane, _)) = self.caret() else {
            return;
        };
        if let Some(mut editor) = self.workspace.editor_mut(pane) {
            editor.set_selection(Selection::spanning(at.start, at.end));
            (self.focus, self.follow) = (Focus::Text, true);
        }
    }

    fn step_to(&mut self, mut starts: Vec<usize>, down: bool, none: &str) -> Option<usize> {
        let (_, cursor) = self.caret()?;
        starts.sort_unstable();
        starts.dedup();
        let next = if down {
            starts.iter().find(|&&at| at > cursor).or(starts.first())
        } else {
            starts
                .iter()
                .rev()
                .find(|&&at| at < cursor)
                .or(starts.last())
        };
        let Some(&next) = next else {
            self.tell(Severity::Info, tr_dynamic(none));
            return None;
        };
        self.leave_mark();
        self.select_offsets(next..next);
        Some(next)
    }

    fn step_diagnostic(&mut self, down: bool) {
        let Some(file) = self.workspace.pane_document(self.workspace.active_pane()) else {
            return;
        };
        let all = self.diagnostics(file);
        let starts = all.iter().map(|d| d.range.start).collect();
        if let Some(at) = self.step_to(starts, down, "No problems in this file") {
            let problems = all.iter().filter(|d| d.range.start == at).cloned().collect();
            let pane = self.workspace.active_pane();
            self.language.info = Some(Info::new(pane, at, problems));
        }
    }

    fn step_conflict(&mut self, down: bool) {
        let Some(editor) = self.workspace.active_editor() else {
            return;
        };
        let mut offset = 0;
        let mut starts = Vec::new();
        for line in editor.buffer().text().split_inclusive('\n') {
            if line.starts_with("<<<<<<<") {
                starts.push(offset);
            }
            offset += line.len();
        }
        self.step_to(starts, down, "No conflicts in this file");
    }

    // ---- cards -----------------------------------------------------------------

    pub(super) fn close_info(&mut self) {
        self.language.info = None;
        self.code_state.peek = None;
        self.code_state.signature = None;
        self.close_change_peek();
    }

    /// Whether the card over the code is a peek at a definition.
    pub(super) fn peek_shown(&self) -> bool {
        self.language.info.as_ref().is_some_and(|info| matches!(info.card, Card::Peek(_)))
    }

    pub(super) fn signature_shown(&self) -> bool {
        self.code_state.signature.is_some() && self.language.info.is_some()
    }

    fn show_peek(&mut self, question: &Question, parts: &[Arc<Part>]) {
        let Some((path, span)) = Self::first_location(parts) else {
            self.tell(Severity::Info, tr("No definition found"));
            return;
        };
        let open = self
            .workspace
            .core
            .documents
            .values()
            .find(|d| d.meta.local_path() == Some(path.as_path()))
            .map(|d| d.buffer.text().to_owned());
        let text = open.or_else(|| {
            let small = std::fs::metadata(&path).is_ok_and(|meta| meta.len() <= 4 * 1024 * 1024);
            small.then(|| std::fs::read_to_string(&path).ok()).flatten()
        });
        let Some(text) = text else {
            self.tell(
                Severity::Info,
                tr("The definition is in a file that cannot be shown here"),
            );
            return;
        };
        let title = location_of(&path, &span, self.explorer.root());
        let first = span.start.line as usize;
        let lines = text.lines().skip(first).take(PEEK_LINES).map(|line| line.replace('\t', "    ")).collect();
        self.code_state.peek = Some((path, span));
        self.code_state.signature = None;
        let mut info = Info::new(question.pane, question.offset, Vec::new());
        info.card = Card::Peek(Box::new(PeekView { title, first: first + 1, lines }));
        self.language.info = Some(info);
    }

    pub(super) fn open_peek(&mut self) {
        let Some((path, span)) = self.code_state.peek.take() else {
            return;
        };
        self.language.info = None;
        self.jump(path, move |text| span.bytes(text));
    }

    fn show_signature(&mut self, question: &Question, server: String) {
        self.code_state.peek = None;
        self.put_signature(question.pane, question.offset, Some(server));
    }

    pub(super) fn step_signature(&mut self, by: isize) {
        let Some(help) = &mut self.code_state.signature else {
            return;
        };
        let count = help.signatures.len() as isize;
        help.active_signature = (help.active_signature as isize + by).rem_euclid(count) as usize;
        let Some(info) = &self.language.info else {
            return;
        };
        let (pane, offset, server) = (info.pane, info.offset, info.server.clone());
        self.put_signature(pane, offset, server);
    }

    /// Shows the active signature of what the server answered.
    fn put_signature(&mut self, pane: PaneId, offset: usize, server: Option<String>) {
        let Some(help) = &self.code_state.signature else {
            return;
        };
        let count = help.signatures.len();
        let index = help.active_signature.min(count - 1);
        let signature = &help.signatures[index];
        let parameter = signature.active_parameter.or(help.active_parameter).and_then(|at| signature.parameters.get(at));
        let view = SignatureView {
            label: signature.label.clone(),
            active: parameter.map(|parameter| parameter.label.clone()),
        };
        let mut info = Info::new(pane, offset, Vec::new());
        info.server = server;
        for markup in parameter.and_then(|p| p.documentation.as_ref()).into_iter().chain(signature.documentation.as_ref()) {
            info.say(&markup.text);
        }
        info.card = Card::Signature(Box::new(view));
        self.language.info = Some(info);
    }

    fn inspect_highlight(&mut self) {
        use crate::features::syntax::{MAX_DOCUMENT_BYTES, inspect};
        let Some((pane, offset)) = self.caret() else {
            return;
        };
        let Some(document) = self
            .workspace
            .active_document()
            .and_then(|id| self.workspace.core.documents.get(&id))
        else {
            return;
        };
        let Some(grammar) = document.meta.lang.grammar().cloned() else {
            self.tell(Severity::Info, tr("This language has no syntax grammar"));
            return;
        };
        let text = document.buffer.text_snapshot();
        if text.len() > MAX_DOCUMENT_BYTES {
            self.tell(Severity::Info, tr("This file is too large to be parsed"));
            return;
        }
        let resources = crate::infrastructure::language_packs::resources().current();
        match inspect::inspect(resources.as_ref(), &grammar, &text, offset) {
            Ok(found) => {
                let report = inspect::describe(&found, |class| {
                    format!("#{:06x}", crate::ui::theme::c().syntax_color(class).0)
                });
                self.code_state.peek = None;
                self.code_state.signature = None;
                let lines = report.lines().map(str::to_owned).collect();
                let mut info = Info::new(pane, offset, Vec::new());
                info.card = Card::Report(lines);
                self.language.info = Some(info);
            }
            Err(error) => self.tell(Severity::Error, error),
        }
    }

    fn show_query_problems(&mut self) {
        use crate::infrastructure::language_packs;
        let problems = language_packs::resources().query_problems();
        let folder = language_packs::user_resource_directory("queries")
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        if problems.is_empty() {
            self.tell(
                Severity::Info,
                tr_with(
                    "No highlight queries were left out. Your own go in {folder}",
                    &[("folder", &folder)],
                ),
            );
        } else {
            let list = problems.join("\n");
            self.tell(
                Severity::Warning,
                tr_with(
                    "Highlight queries left out:\n{list}\nYour own go in {folder}",
                    &[("list", &list), ("folder", &folder)],
                ),
            );
        }
    }

    // ---- selection and formatting ----------------------------------------------

    fn selection_here(&self) -> Option<(u64, Range<usize>)> {
        let editor = self.workspace.active_editor()?;
        let range = editor
            .selection()
            .unwrap_or(editor.cursor()..editor.cursor());
        Some((editor.buffer().version(), range))
    }

    fn grow_selection(&mut self) {
        let Some((version, current)) = self.selection_here() else {
            return;
        };
        if self.code_state.last_grown.as_ref() == Some(&(version, current))
            && !self.code_state.chain.is_empty()
        {
            self.grow_step();
            return;
        }
        self.code_state.grown.clear();
        self.ask_code(Ask::Grow, Feature::SelectionRange);
    }

    fn grow_step(&mut self) {
        let Some((version, current)) = self.selection_here() else {
            return;
        };
        let next = self.code_state.chain.iter().find(|range| {
            range.start <= current.start && current.end <= range.end && **range != current
        });
        let Some(next) = next.cloned() else { return };
        self.code_state.grown.push(current);
        self.code_state.last_grown = Some((version, next.clone()));
        self.select_offsets(next);
    }

    fn shrink_selection(&mut self) {
        let Some((version, _)) = self.selection_here() else {
            return;
        };
        let Some(previous) = self.code_state.grown.pop() else {
            return;
        };
        self.code_state.last_grown = Some((version, previous.clone()));
        self.select_offsets(previous);
    }

    fn format_selection(&mut self) {
        let Some((_, range)) = self.selection_here() else {
            return;
        };
        let Some(pane) = self.caret().map(|(pane, _)| pane) else {
            return;
        };
        if range.is_empty() {
            self.tell(Severity::Info, tr("Select what to format first"));
            return;
        }
        let options = json!({ "options": { "tabSize": 4, "insertSpaces": true } });
        match self.question_with(Feature::RangeFormatting, pane, range.start, |spec| {
            spec.range(range.end).extra(options)
        }) {
            Some(question) => self.code_state.asked = Some((Ask::Format, question)),
            None => self.tell(Severity::Info, tr("No language service for this file")),
        }
    }

    // ---- hierarchies and lenses ------------------------------------------------

    fn ask_hierarchy(&mut self, relation: Feature) {
        self.ask_code(Ask::Prepare(relation), prepare_of(relation));
    }

    fn ask_related(&mut self, relation: Feature, question: &Question, parts: &[Arc<Part>]) {
        let item = parts.iter().find_map(|part| {
            reply::hierarchy_items(&part.value, part.encoding)
                .into_iter()
                .next()
        });
        let Some(item) = item else {
            self.tell(Severity::Info, tr("Nothing was found there"));
            return;
        };
        let raw = item.raw;
        match self.question_with(relation, question.pane, question.offset, |spec| {
            spec.extra(json!({ "item": raw }))
        }) {
            Some(question) => self.code_state.asked = Some((Ask::Related(relation), question)),
            None => self.tell(Severity::Info, tr("No language service for this file")),
        }
    }

    fn list_related(&mut self, relation: Feature, parts: &[Arc<Part>]) {
        let found = parts.iter().flat_map(|part| match relation {
            Feature::IncomingCalls => reply::calls(&part.value, "from", part.encoding)
                .into_iter()
                .map(|call| call.item)
                .collect(),
            Feature::OutgoingCalls => reply::calls(&part.value, "to", part.encoding)
                .into_iter()
                .map(|call| call.item)
                .collect(),
            _ => reply::hierarchy_items(&part.value, part.encoding),
        });
        let root = self.explorer.root();
        let items: Vec<PickItem> = found
            .filter_map(|item| {
                let path = uri::file_path(&item.uri)?;
                Some(PickItem {
                    label: item.name,
                    detail: location_of(&path, &item.selection, root),
                    choice: Some(Choice::Location(path, item.selection)),
                    ..PickItem::default()
                })
            })
            .collect();
        if items.is_empty() {
            self.tell(Severity::Info, tr("Nothing was found there"));
        } else {
            let (chip, title, noun) = match relation {
                Feature::IncomingCalls => ("call", tr("Incoming calls"), ("caller", "callers")),
                Feature::OutgoingCalls => ("call", tr("Outgoing calls"), ("call", "calls")),
                Feature::Supertypes => ("type", tr("Supertypes"), ("type", "types")),
                _ => ("type", tr("Subtypes"), ("type", "types")),
            };
            self.pick_related(Head { chip, title: title.into(), aside: "", noun }, items);
        }
    }

    fn collect_lenses(&mut self, question: &Question, parts: &[Arc<Part>]) {
        self.code_state.lens_commands.clear();
        self.code_state.lenses.clear();
        for part in parts {
            for lens in reply::code_lenses(&part.value, part.encoding) {
                match lens.raw.get("command") {
                    Some(command) => self
                        .code_state
                        .lens_commands
                        .push((part.instance, command.clone())),
                    // The server says what it does only when asked about this one.
                    None => {
                        let raw = lens.raw.clone();
                        let asked = self.question_with(
                            Feature::CodeLensResolve,
                            question.pane,
                            question.offset,
                            |spec| spec.extra(raw),
                        );
                        self.code_state.lenses.extend(asked);
                    }
                }
            }
        }
        if self.code_state.lenses.is_empty() {
            self.list_lenses();
        }
    }

    fn poll_lenses(&mut self) -> bool {
        if self.code_state.lenses.is_empty()
            || !self
                .code_state
                .lenses
                .iter()
                .all(|q| q.handle.poll().finished)
        {
            return false;
        }
        for question in std::mem::take(&mut self.code_state.lenses) {
            for part in question.handle.poll().usable(Feature::CodeLensResolve) {
                if let Some(command) = part.value.get("command") {
                    self.code_state
                        .lens_commands
                        .push((part.instance, command.clone()));
                }
            }
        }
        self.list_lenses();
        true
    }

    fn list_lenses(&mut self) {
        let commands = std::mem::take(&mut self.code_state.lens_commands);
        self.offered = commands
            .into_iter()
            .flat_map(|(source, command)| {
                reply::code_actions(&serde_json::Value::Array(vec![command]), Default::default())
                    .into_iter()
                    .map(move |action| (source, action))
            })
            .collect();
        if self.offered.is_empty() {
            self.tell(Severity::Info, tr("No code lenses in this file"));
            return;
        }
        let entries = self
            .offered
            .iter()
            .enumerate()
            .map(|(index, (_, action))| PickItem {
                label: action.title.clone(),
                choice: Some(Choice::Action(index)),
                ..PickItem::default()
            })
            .collect();
        self.pick_lenses(entries);
    }

    // ---- snippets --------------------------------------------------------------

    /// Starts filling in the stops of a snippet just put into the active pane.
    pub(super) fn start_snippet(&mut self, stops: Vec<Stop>) {
        self.code_state.snippet = None;
        // One stop that is only where the caret ends needs no session.
        if stops.len() < 2 && stops.first().is_none_or(|stop| stop.choices.is_empty()) {
            return;
        }
        let pane = self.workspace.active_pane();
        let Some(file) = self.workspace.pane_document(pane) else {
            return;
        };
        let Some(editor) = self.workspace.editor(pane) else {
            return;
        };
        let text = editor.buffer().text().to_owned();
        let choosing = !stops[0].choices.is_empty();
        self.code_state.snippet = Some(Snippet {
            pane,
            file,
            text,
            stops,
            at: 0,
        });
        if choosing {
            self.show_choices();
        }
    }

    /// The session's stops as they lie now, while the caret is in the current one.
    fn live_stops(&self) -> Option<Vec<Stop>> {
        let session = self.code_state.snippet.as_ref()?;
        if session.pane != self.workspace.active_pane()
            || self.workspace.pane_document(session.pane) != Some(session.file)
        {
            return None;
        }
        let editor = self.workspace.editor(session.pane)?;
        let cursor = editor.cursor();
        let stops = moved(
            &session.stops,
            session.at,
            &session.text,
            editor.buffer().text(),
            cursor,
        )?;
        let current = stops[session.at].ranges.first()?;
        (current.start <= cursor && cursor <= current.end).then_some(stops)
    }

    pub(super) fn filling_snippet(&self) -> (bool, bool) {
        if self.code_state.snippet.is_none() || self.focus != Focus::Text {
            return (false, false);
        }
        let stops = self.live_stops();
        let choices = stops
            .as_ref()
            .zip(self.code_state.snippet.as_ref())
            .is_some_and(|(stops, s)| !stops[s.at].choices.is_empty());
        (stops.is_some(), choices)
    }

    fn step_stop(&mut self, forward: bool) {
        let Some(mut stops) = self.live_stops() else {
            self.code_state.snippet = None;
            return;
        };
        let Some(session) = self.code_state.snippet.take() else {
            return;
        };
        let Snippet { pane, file, at, .. } = session;
        // Leaving a stop copies what it holds into its mirrors.
        let Some(value) = self.workspace.editor(pane).and_then(|e| {
            e.buffer()
                .text()
                .get(stops[at].ranges[0].clone())
                .map(str::to_owned)
        }) else {
            return;
        };
        let mut mirrors: Vec<(usize, String)> = (1..stops[at].ranges.len())
            .map(|occurrence| {
                let text = match stops[at]
                    .transforms
                    .get(occurrence)
                    .and_then(Option::as_ref)
                {
                    Some(transform) => transform.apply(&value),
                    None => value.clone(),
                };
                (occurrence, text)
            })
            .collect();
        mirrors
            .sort_by_key(|(occurrence, _)| std::cmp::Reverse(stops[at].ranges[*occurrence].start));
        for (occurrence, new) in mirrors {
            let range = stops[at].ranges[occurrence].clone();
            let (old_len, new_len) = (range.len(), new.len());
            self.edit(|editor| {
                let _ = editor.replace(range.clone(), &new, EditKind::Other);
            });
            for (index, stop) in stops.iter_mut().enumerate() {
                for (other, moving) in stop.ranges.iter_mut().enumerate() {
                    if index == at && other == occurrence {
                        moving.end = moving.start + new_len;
                    } else if moving.start >= range.end {
                        *moving = moving.start + new_len - old_len..moving.end + new_len - old_len;
                    }
                }
            }
        }
        let next = if forward {
            at + 1
        } else {
            at.saturating_sub(1)
        };
        let Some(range) = stops
            .get(next)
            .and_then(|stop| stop.ranges.first().cloned())
        else {
            return;
        };
        self.select_offsets(range);
        // The last stop is where the snippet ends.
        if next + 1 == stops.len() {
            return;
        }
        let choosing = !stops[next].choices.is_empty();
        let Some(text) = self
            .workspace
            .editor(pane)
            .map(|e| e.buffer().text().to_owned())
        else {
            return;
        };
        self.code_state.snippet = Some(Snippet {
            pane,
            file,
            text,
            stops,
            at: next,
        });
        if choosing {
            self.show_choices();
        }
    }

    fn show_choices(&mut self) {
        let Some(stops) = self.live_stops() else {
            return;
        };
        let Some(session) = &self.code_state.snippet else {
            return;
        };
        let (pane, stop) = (session.pane, &stops[session.at]);
        let rows: Vec<MenuItem> = stop
            .choices
            .iter()
            .map(|value| MenuItem::new(value.clone(), Command::SnippetChoice(value.clone())))
            .collect();
        if rows.is_empty() {
            return;
        }
        let start = stop.ranges[0].start;
        let (x, y) = self
            .point_of(pane, start)
            .unwrap_or((self.window.0 * 0.4, TITLE_H + 40.0));
        self.popup = Some(list_menu(x, y + self.code.line_height, rows));
    }

    pub(super) fn choose_snippet_value(&mut self, value: &str) {
        let Some(stops) = self.live_stops() else {
            return;
        };
        let Some(session) = &self.code_state.snippet else {
            return;
        };
        let range = stops[session.at].ranges[0].clone();
        self.select_offsets(range.clone());
        self.edit(|editor| {
            let _ = editor.replace(range.clone(), value, EditKind::Other);
            editor.set_selection(Selection::spanning(range.start, range.start + value.len()));
        });
    }
}

fn prepare_of(relation: Feature) -> Feature {
    match relation {
        Feature::IncomingCalls | Feature::OutgoingCalls => Feature::PrepareCallHierarchy,
        _ => Feature::PrepareTypeHierarchy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop(ranges: &[Range<usize>]) -> Stop {
        Stop {
            ranges: ranges.to_vec(),
            choices: Vec::new(),
            transforms: Vec::new(),
        }
    }

    #[test]
    fn typing_in_a_stop_grows_it_and_moves_the_ones_after() {
        let stops = [stop(&[3..4, 8..9]), stop(&[6..7])];
        // "f(\u{2026}a, b) a" with the first stop retyped as "xyz".
        let after = moved(&stops, 0, "fn(a, b) a", "fn(xyz, b) a", 6).unwrap();
        assert_eq!(after[0].ranges, [3..6, 10..11]);
        assert_eq!(after[1].ranges, [8..9]);
        assert!(moved(&stops, 0, "fn(a, b) a", "f(a, b) a", 1).is_none());
    }
}
