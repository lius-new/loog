//! What language servers say about the text: problems, hover, completion and
//! definitions.

use crate::domain::notification_center::Severity as Level;
use loog_ui::display::virtual_list;
use loog_ui::kit::Mark;
use crate::features::localization::{tr, tr_with};
use super::*;
use crate::ui::palette::{Choice, Item};
use crate::ui::kit::text_top;
use crate::features::language_service::completion::{self, Completion, Entry};
use crate::features::language_service::diagnostics::{Diagnostic, Severity};
use crate::features::language_service::{reply, snippet};
use crate::features::providers::{Feature, RequestHandle, RequestSpec};
use crate::ui::services::{lsp_stamp, Services};
use loog_editor_core::text::{EditKind, Selection};
use loog_render::Key;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

/// How often a question that is out is looked at.
const POLL: Duration = Duration::from_millis(30);
/// How long the pointer rests before the servers are asked about it.
const REST: Duration = Duration::from_millis(400);
const ROWS: usize = 10;

/// A question about a document as it was.
pub(super) struct Question {
    pub(super) handle: RequestHandle,
    pub(super) pane: PaneId,
    pub(super) file: FileId,
    pub(super) version: u64,
    pub(super) offset: usize,
}

struct List {
    pane: PaneId,
    file: FileId,
    completion: Completion,
    /// The text the servers' ranges refer to.
    requested: Arc<String>,
    selected: usize,
}

pub(crate) struct Info {
    pub(super) pane: PaneId,
    pub(super) offset: usize,
    pub(super) lines: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Language {
    pub(crate) services: Option<Services>,
    /// The pointer rests here since then.
    rest: Option<(Instant, PaneId, usize)>,
    hovering: Option<Question>,
    pub(crate) info: Option<Info>,
    definition: Option<Question>,
    completing: Option<Question>,
    outlining: Option<Question>,
    pub(super) symbol_query: Option<Question>,
    pub(super) wanted: Option<(super::refactor::Want, Question)>,
    list: Option<List>,
    /// How long the pointer rests before a hover is asked for.
    hover_delay: Option<Duration>,
}

impl Language {
    pub(super) fn apply(&mut self, features: &crate::features::settings::language::LanguageFeatures) {
        self.hover_delay = Some(Duration::from_millis(features.hover_delay_ms));
    }

    fn delay(&self) -> Duration {
        self.hover_delay.unwrap_or(REST)
    }

    /// When the window wants to be woken for the questions that are out.
    pub(super) fn due(&self) -> Option<Duration> {
        let out = [&self.hovering, &self.definition, &self.completing, &self.outlining];
        if self.wanted.is_some() || self.symbol_query.is_some() || out.iter().any(|question| question.is_some()) {
            return Some(POLL);
        }
        let delay = self.delay();
        self.rest.map(|(since, ..)| delay.saturating_sub(since.elapsed()))
    }
}

fn color(severity: Severity) -> Color {
    match severity {
        Severity::Error => c().error,
        Severity::Warning => c().warning,
        Severity::Information | Severity::Hint => c().accent,
    }
}

/// The symbols and those inside them, indented by how deep they lie.
fn add_symbols(items: &mut Vec<Item>, symbols: &[reply::Symbol], text: &str, depth: usize) {
    for symbol in symbols {
        items.push(Item {
            category: String::new(),
            title: format!("{}{}", "    ".repeat(depth), symbol.name),
            detail: symbol.detail.clone().unwrap_or_default(),
            shortcut: String::new(),
            choice: Choice::Offset(symbol.selection.bytes(text).start),
        });
        add_symbols(items, &symbol.children, text, depth + 1);
    }
}

impl Shell {
    pub(super) fn diagnostics(&self, file: FileId) -> Arc<[Diagnostic]> {
        self.language
            .services
            .as_ref()
            .and_then(|s| s.results(&self.workspace, file).diagnostics)
            .unwrap_or_else(|| Arc::from([]))
    }

    pub(super) fn underlines(&self, pane: PaneId) -> Vec<(Range<usize>, Color)> {
        let Some(file) = self.workspace.pane_document(pane) else { return Vec::new() };
        self.diagnostics(file).iter().map(|d| (d.range.clone(), color(d.severity))).collect()
    }

    /// Errors and warnings of the active file.
    /// The language services that are installed, as they stand for the file
    /// in front.
    pub(super) fn language_services(&self) -> Vec<crate::features::language_services_menu::Service> {
        let resource = self
            .workspace
            .active_document()
            .and_then(|id| self.workspace.core.documents.get(&id))
            .map(|document| document.meta.resource.clone());
        let services = self.language.services.as_ref();
        services.map(|services| services.language_services(resource.as_ref())).unwrap_or_default()
    }

    /// How the services of the language in front are doing; `None` when no
    /// service answers for it.
    pub(super) fn language_state(&self) -> Option<crate::features::language_services_menu::State> {
        let language = self.workspace.active_meta()?.lang.name();
        crate::features::language_services_menu::summary(&self.language_services(), Some(language))
    }

    pub(super) fn problem_counts(&self) -> (usize, usize, usize) {
        let Some(file) = self.workspace.pane_document(self.workspace.active_pane()) else {
            return (0, 0, 0);
        };
        let all = self.diagnostics(file);
        let count = |severity| all.iter().filter(|d| d.severity == severity).count();
        let (errors, warnings) = (count(Severity::Error), count(Severity::Warning));
        (errors, warnings, all.len() - errors - warnings)
    }

    /// Brings the services up to date and does what they ask.
    pub(super) fn serve(&mut self) -> bool {
        let Some(services) = &mut self.language.services else { return false };
        let roots: Vec<_> = self.explorer.root().map(Path::to_path_buf).into_iter().collect();
        services.mirror(&self.workspace, &roots);
        let delivered = services.drain();
        let changed = delivered.changed
            || !delivered.palette.is_empty()
            || !delivered.file_picks.is_empty()
            || !delivered.saves_ready.is_empty()
            || !delivered.messages.is_empty()
            || !delivered.notices.is_empty()
            || !delivered.jumps.is_empty()
            || !delivered.actions.is_empty()
            || !delivered.recent.is_empty();
        self.take_notices(delivered.notices);
        for asked in delivered.recent {
            self.recents.apply(asked);
        }
        if delivered.changed && self.pages.extensions.frame.is_some() {
            self.refresh_extensions();
        }
        for message in delivered.messages.into_iter().filter(|message| message.failed) {
            self.tell(Level::Error, message.text);
        }
        if self.settings.theme == Default::default() {
            self.settings.theme = delivered.theme;
        }
        self.take_palette_requests(delivered.palette, delivered.file_picks);
        for request in delivered.edits {
            self.apply_request(request);
        }
        self.input_mode = delivered.input_mode;
        self.input_capture = delivered.input_capture;
        self.code.shape = delivered.input_caret;
        for transaction in delivered.committed {
            self.commit_extension_text(&transaction);
        }
        self.apply_writes(delivered.writes);
        for owner in delivered.retired_previews {
            self.retire_surfaces(owner.as_deref());
        }
        for (file, ok) in delivered.saves_ready {
            self.finish_save(file, ok);
        }
        for place in delivered.jumps {
            self.jump(place.path, move |text| place.span.bytes(text));
        }
        for action in delivered.actions {
            self.run(Command::Do(action));
        }
        let previews = self.serve_surfaces();
        self.ask_trust() || changed || previews
    }

    /// Asks once about an open folder nobody has decided on.
    fn ask_trust(&mut self) -> bool {
        if self.covered() {
            return false;
        }
        let Some(root) = self.language.services.as_ref().and_then(|s| s.undecided()) else {
            return false;
        };
        if self.asked.contains(&root) {
            return false;
        }
        self.asked.push(root.clone());
        self.dialog = Some(Dialog {
            title: tr("Trust this folder?").into(),
            message: tr_with("Once {path} is trusted, extensions can run language servers and tools there.", &[("path", &root.display().to_string())]),
            buttons: vec![
                (tr("Trust"), Command::Trust(root.clone(), true)),
                (tr("Don't Trust"), Command::Trust(root, false)),
            ],
            selected: 1,
        });
        true
    }

    pub(super) fn trust(&mut self, root: PathBuf, trusted: bool) {
        let Some(services) = &self.language.services else { return };
        match services.decide_trust(&root, trusted) {
            Ok(()) if trusted => {}
            Ok(()) => self.tell(Level::Info, tr_with("{name} is not trusted: language servers and tools will not run there", &[("name", &file_name(&root))])),
            Err(error) => self.tell(Level::Error, tr_with("Could not remember the choice: {error}", &[("error", &error.to_string())])),
        }
    }

    /// The folder an explicit answer about trust is meant for.
    pub(super) fn trust_current(&mut self, trusted: bool) {
        let root = self.explorer.root().map(Path::to_path_buf).or_else(|| {
            self.workspace.active_path().and_then(Path::parent).map(Path::to_path_buf)
        });
        match root {
            Some(root) => self.trust(root, trusted),
            None => self.tell(Level::Info, tr("Open a folder or a file first")),
        }
    }

    pub(super) fn jump(&mut self, path: PathBuf, range: impl FnOnce(&str) -> Range<usize> + 'static) {
        self.leave_mark();
        self.arrive(path, range);
    }

    /// Goes there without remembering where from.
    pub(super) fn arrive(&mut self, path: PathBuf, range: impl FnOnce(&str) -> Range<usize> + 'static) {
        let select: super::loading::After = Box::new(move |shell: &mut Self| {
            let pane = shell.workspace.active_pane();
            let Some(mut editor) = shell.workspace.editor_mut(pane) else { return };
            let range = range(editor.buffer().text());
            editor.set_selection(Selection::spanning(range.start, range.end));
            shell.follow = true;
        });
        self.open_file(path, OpenMode::Permanent, Some(select));
    }

    fn question(&self, feature: Feature, pane: PaneId, offset: usize, extra: serde_json::Value) -> Option<Question> {
        self.question_with(feature, pane, offset, |spec| spec.extra(extra))
    }

    pub(super) fn question_with(
        &self,
        feature: Feature,
        pane: PaneId,
        offset: usize,
        tune: impl FnOnce(RequestSpec) -> RequestSpec,
    ) -> Option<Question> {
        let services = self.language.services.as_ref()?;
        let file = self.workspace.pane_document(pane)?;
        let document = self.workspace.core.documents.get(&file)?;
        if !document.is_text() || document.buffer.is_file_backed() {
            return None;
        }
        let stamp = document.stamp(file);
        let spec = RequestSpec::new(
            feature,
            document.meta.resource.clone(),
            lsp_stamp(&stamp),
            offset,
        );
        Some(Question {
            handle: services.request(tune(spec))?,
            pane,
            file,
            version: document.buffer.version(),
            offset,
        })
    }

    fn here(&self) -> Option<(PaneId, usize)> {
        let pane = self.workspace.active_pane();
        Some((pane, self.workspace.editor(pane)?.cursor()))
    }

    /// The text a question was about, if it still is.
    pub(super) fn still(&self, question: &Question) -> Option<Arc<String>> {
        let document = self.workspace.core.documents.get(&question.file)?;
        (document.buffer.version() == question.version
            && self.workspace.pane_document(question.pane) == Some(question.file))
        .then(|| document.buffer.text_snapshot())
    }

    pub(super) fn go_to_definition(&mut self) {
        let Some((pane, offset)) = self.here() else { return };
        self.language.definition = self.question(Feature::Definition, pane, offset, Default::default());
    }

    pub(super) fn show_hover(&mut self) {
        let Some((pane, offset)) = self.here() else { return };
        self.ask_hover(pane, offset);
    }

    fn ask_hover(&mut self, pane: PaneId, offset: usize) {
        let Some(file) = self.workspace.pane_document(pane) else { return };
        let lines: Vec<String> = self
            .diagnostics(file)
            .iter()
            .filter(|d| d.range.start <= offset && offset <= d.range.end)
            .flat_map(|d| d.message.lines().map(str::to_owned))
            .collect();
        self.language.info = (!lines.is_empty()).then_some(Info { pane, offset, lines });
        self.language.hovering = self.question(Feature::Hover, pane, offset, Default::default());
    }

    /// Follows the pointer: resting on a word asks about it.
    pub(super) fn rest(&mut self, pane: Option<(PaneId, usize)>) -> bool {
        let same = self.language.rest.map(|(_, p, o)| (p, o)) == pane;
        let shown = self.language.info.as_ref().map(|i| (i.pane, i.offset));
        if pane.is_some() && pane == shown {
            return false;
        }
        if !same {
            self.language.rest = pane.map(|(p, o)| (Instant::now(), p, o));
            self.language.hovering = None;
        }
        self.language.info.take().is_some()
    }

    pub(super) fn complete(&mut self) {
        let Some((pane, offset)) = self.here() else { return };
        self.language.completing = self.question(
            Feature::Completion,
            pane,
            offset,
            serde_json::json!({ "context": { "triggerKind": 1 } }),
        );
    }

    /// Opens or narrows the list after a character was typed.
    pub(super) fn typed_for_completion(&mut self, typed: char) {
        if !self.settings.language_features.completion.auto {
            return;
        }
        let word = typed.is_alphanumeric() || typed == '_';
        if self.language.list.is_some() && word {
            return;
        }
        self.language.list = None;
        if word || matches!(typed, '.' | ':') {
            self.complete();
        }
    }

    pub(super) fn close_completion(&mut self) -> bool {
        self.language.completing = None;
        self.language.list.take().is_some()
    }

    /// The entries that match what has been typed, while the list still applies.
    fn shown(&self) -> Vec<completion::Shown> {
        let Some(list) = &self.language.list else { return Vec::new() };
        let pane = self.workspace.active_pane();
        if pane != list.pane || self.workspace.pane_document(pane) != Some(list.file) {
            return Vec::new();
        }
        let Some(editor) = self.workspace.editor(pane) else { return Vec::new() };
        let (start, cursor) = (list.completion.word_start, editor.cursor());
        let text = editor.buffer().text();
        match text.get(start..cursor) {
            Some(typed) if typed.chars().all(|c| c.is_alphanumeric() || c == '_') => {
                completion::filter(&list.completion, typed)
            }
            _ => Vec::new(),
        }
    }

    /// Keys the open list takes before the editor does.
    /// The completion the list has marked, for a screen reader to say.
    pub(super) fn offered_completion(&self) -> Option<String> {
        let shown = self.shown();
        let list = self.language.list.as_ref()?;
        let marked = shown.get(list.selected.min(shown.len().checked_sub(1)?))?;
        list.completion.entries.get(marked.entry).map(|entry| entry.item.label.clone())
    }

    pub(super) fn completion_key(&mut self, key: Key) -> bool {
        let shown = self.shown();
        if shown.is_empty() || self.focus != Focus::Text {
            return false;
        }
        let count = shown.len();
        let Some(list) = &mut self.language.list else { return false };
        let selected = list.selected.min(count - 1);
        match key {
            Key::Down => list.selected = (selected + 1) % count,
            Key::Up => list.selected = (selected + count - 1) % count,
            Key::Enter | Key::Tab => self.accept(shown[selected].entry),
            Key::Escape => self.language.list = None,
            _ => return false,
        }
        true
    }

    fn accept(&mut self, entry: usize) {
        let Some(list) = self.language.list.take() else { return };
        let Some(entry) = list.completion.entries.get(entry) else { return };
        let Some(editor) = self.workspace.editor(list.pane) else { return };
        let (text, cursor) = (editor.buffer().text(), editor.cursor());
        let insertion = completion::insertion(
            &list.completion,
            entry,
            &list.requested,
            text,
            cursor,
            false,
        );
        let mut stops = Vec::new();
        let (new, select) = if insertion.snippet {
            let parsed = snippet::parse(&insertion.text, &|_| None);
            let select = parsed.stops.first().and_then(|s| s.ranges.first().cloned());
            stops = parsed.stops;
            (parsed.text, select)
        } else {
            (insertion.text, None)
        };
        let select = select.unwrap_or(new.len()..new.len());
        // Where the main edit starts once the edits before it are made.
        let start = insertion
            .additional
            .iter()
            .filter(|(range, _)| range.end <= insertion.range.start)
            .fold(insertion.range.start, |at, (range, text)| at + text.len() - range.len());
        let mut edits = insertion.additional;
        edits.push((insertion.range, new));
        edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
        self.edit(|editor| {
            for (range, text) in edits {
                let _ = editor.replace(range, &text, EditKind::Other);
            }
            editor.set_selection(Selection::spanning(start + select.start, start + select.end));
        });
        let stops = stops
            .into_iter()
            .map(|stop| super::code_commands::Stop {
                ranges: stop.ranges.into_iter().map(|r| start + r.start..start + r.end).collect(),
                choices: stop.choices,
                transforms: stop.transforms,
            })
            .collect();
        self.start_snippet(stops);
    }

    /// Looks at the questions that are out.
    pub(super) fn poll_language(&mut self) -> bool {
        let mut changed = false;
        let delay = self.language.delay();
        if let Some((since, pane, offset)) = self.language.rest {
            if since.elapsed() >= delay {
                self.language.rest = None;
                self.ask_hover(pane, offset);
                changed = true;
            }
        }
        changed |= self.poll_hover();
        changed |= self.poll_definition();
        changed |= self.poll_completion();
        changed |= self.poll_symbols();
        changed |= self.poll_wanted();
        changed |= self.poll_code();
        changed |= self.poll_workspace_symbols();
        changed
    }

    fn poll_hover(&mut self) -> bool {
        let Some(question) = &self.language.hovering else { return false };
        let progress = question.handle.poll();
        if !progress.finished {
            return false;
        }
        let Some(question) = self.language.hovering.take() else { return false };
        if self.still(&question).is_none() {
            return false;
        }
        let found: Vec<String> = progress
            .usable(Feature::Hover)
            .iter()
            .filter_map(|part| reply::hover(&part.value, part.encoding))
            .flat_map(|hover| {
                hover.markdown.lines()
                    .filter(|line| !line.starts_with("```") && !line.trim().is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect();
        if found.is_empty() {
            return false;
        }
        match &mut self.language.info {
            Some(info) if info.offset == question.offset => info.lines.extend(found),
            _ => {
                self.language.info =
                    Some(Info { pane: question.pane, offset: question.offset, lines: found })
            }
        }
        true
    }

    fn poll_definition(&mut self) -> bool {
        let Some(question) = &self.language.definition else { return false };
        let progress = question.handle.poll();
        if !progress.finished {
            return false;
        }
        let Some(question) = self.language.definition.take() else { return false };
        if self.still(&question).is_none() {
            return false;
        }
        let location = progress
            .usable(Feature::Definition)
            .iter()
            .find_map(|part| reply::locations(&part.value, part.encoding).into_iter().next());
        match location.and_then(|l| Some((l.resource.local_path()?.to_path_buf(), l.span))) {
            Some((path, span)) => self.jump(path, move |text| span.bytes(text)),
            None => self.tell(Level::Info, tr("No definition found")),
        }
        true
    }

    pub(super) fn find_symbols(&mut self) {
        let Some((pane, offset)) = self.here() else { return };
        self.language.outlining =
            self.question(Feature::DocumentSymbol, pane, offset, Default::default());
        if self.language.outlining.is_none() {
            self.tell(Level::Info, tr("No language service for this file"));
        }
    }

    fn poll_symbols(&mut self) -> bool {
        let Some(question) = &self.language.outlining else { return false };
        let progress = question.handle.poll();
        if !progress.finished {
            return false;
        }
        let Some(question) = self.language.outlining.take() else { return false };
        let Some(text) = self.still(&question) else { return false };
        let mut items = Vec::new();
        for part in progress.usable(Feature::DocumentSymbol) {
            add_symbols(&mut items, &reply::symbols(&part.value, part.encoding), &text, 0);
        }
        if items.is_empty() {
            self.tell(Level::Info, tr("No symbols found in this file."));
        } else {
            self.palette = Some(Palette::new(items, tr("Go to Symbol")));
        }
        true
    }

    fn poll_completion(&mut self) -> bool {
        let Some(question) = &self.language.completing else { return false };
        let progress = question.handle.poll();
        if !progress.finished {
            return false;
        }
        let Some(question) = self.language.completing.take() else { return false };
        // Typing went on while the servers answered: ask about the text as it is.
        let Some(requested) = self.still(&question) else {
            self.complete();
            return false;
        };
        let mut entries = Vec::new();
        let mut incomplete = false;
        for part in progress.usable(Feature::Completion) {
            let list = reply::completion(&part.value, part.encoding);
            incomplete |= list.incomplete;
            entries.extend(list.items.into_iter().map(|item| Entry {
                item,
                instance: part.instance,
                rank: part.rank,
                resolved: false,
            }));
        }
        if entries.is_empty() {
            return false;
        }
        self.language.list = Some(List {
            pane: question.pane,
            file: question.file,
            completion: Completion {
                word_start: completion::word_start(&requested, question.offset),
                cursor: question.offset,
                entries: Arc::new(entries),
                incomplete,
            },
            requested,
            selected: 0,
        });
        true
    }

    /// Where the character at `offset` of a pane is drawn: left and top.
    pub(super) fn point_of(&mut self, pane: PaneId, offset: usize) -> Option<(f32, f32)> {
        let view = self.view_of(pane)?;
        let map = self.display_map(pane)?;
        let editor = self.workspace.editor(pane)?;
        Some(self.code.point_of(editor.buffer(), &map, view, offset))
    }

    pub(super) fn draw_language(&mut self, canvas: &mut Canvas<'_>) {
        if self.covered() {
            return;
        }
        let line = self.code.line_height;
        let shown = self.shown();
        if let Some(list) = &self.language.list {
            let (pane, start) = (list.pane, list.completion.word_start);
            if !shown.is_empty() {
                let selected = list.selected.min(shown.len() - 1);
                let first = selected.saturating_sub(ROWS - 1);
                let rows: Vec<(String, String)> = shown[first..]
                    .iter()
                    .take(ROWS)
                    .map(|s| {
                        let item = &list.completion.entries[s.entry].item;
                        (item.label.clone(), item.detail.clone().unwrap_or_default())
                    })
                    .collect();
                if let Some((x, y)) = self.point_of(pane, start) {
                    let width = 420.0_f32.min(self.window.0 - 8.0);
                    let height = rows.len() as f32 * 24.0 + 8.0;
                    let x = x.min(self.window.0 - width - 4.0).max(0.0);
                    let below = y + line + height <= self.window.1 - STATUS_H;
                    let top = if below { y + line } else { y - height };
                    let area = Rect::new(x, top, width, height);
                    self.hits.push(area, Hit::Panel);
                    let p = loog_ui::kit::appearing(&mut self.controls.ui, loog_ui::core::id("completion"));
            loog_ui::kit::settle(canvas, p, 4.0, |canvas| {
                        loog_ui::kit::surface(canvas, &self.controls.ui, area);
                        let o = loog_ui::display::List {
                            area: Rect::new(x + 4.0, top + 4.0, width - 8.0, rows.len() as f32 * 24.0),
                            rows: loog_ui::display::Heights::Even(rows.len(), 24.0),
                            shape: loog_ui::display::Shape::Pill,
                            scrollbar: false,
                        };
                        let mark = |index: usize| (index + first == selected).then_some(Mark::Selected);
                        virtual_list(canvas, &mut self.controls.ui, loog_ui::core::id("language-0"), o, &mut 0.0, mark, |canvas, _, row| {
                            let (r, (label, detail)) = (row.at, &rows[row.index]);
                            let y = text_top(r, UI_SIZE);
                            canvas.text_fit(r.x + 8.0, y, r.w - 16.0, UI_SIZE, c().text, label);
                            let used = canvas.text_width(UI_SIZE, label) + 24.0;
                            if used < r.w - 40.0 && !detail.is_empty() {
                                canvas.text_fit(r.x + used, y, r.w - used - 8.0, UI_SIZE, c().text_faint, detail);
                            }
                        });
                        let most = shown.len().saturating_sub(ROWS);
                        let view = Rect::new(x + 4.0, top + 4.0, width - 8.0, rows.len() as f32 * 24.0);
                        let next = self.controls.row_bar(canvas, "bar completion", view, first, most);
                        if next != first {
                            if let Some(list) = &mut self.language.list {
                                list.selected = next + ROWS - 1;
                            }
                        }
                    });
                }
            }
        }
        let Some(info) = &self.language.info else { return };
        let (pane, offset) = (info.pane, info.offset);
        let lines: Vec<String> = info.lines.iter().take(14).cloned().collect();
        let Some((x, y)) = self.point_of(pane, offset) else { return };
        let widest = lines.iter().map(|l| canvas.text_width(UI_SIZE, l)).fold(0.0, f32::max);
        let width = (widest + 24.0).min(560.0).min(self.window.0 - 8.0);
        let height = lines.len() as f32 * 20.0 + 12.0;
        let x = x.min(self.window.0 - width - 4.0).max(0.0);
        let top = if y - height >= TITLE_H { y - height } else { y + line };
        let area = Rect::new(x, top, width, height);
        loog_ui::kit::surface(canvas, &self.controls.ui, area);
        self.hits.push(area, Hit::Panel);
        for (index, text) in lines.iter().enumerate() {
            let r = Rect::new(x + 12.0, top + 6.0 + index as f32 * 20.0, width - 24.0, 20.0);
            canvas.text_fit(r.x, text_top(r, UI_SIZE), r.w, UI_SIZE, c().text, text);
        }
    }
}
