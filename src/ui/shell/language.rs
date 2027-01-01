//! What language servers say about the text: problems, hover, completion and
//! definitions.

use crate::domain::notification_center::Severity as Level;
use crate::features::localization::{tr, tr_with};
use super::*;
use crate::ui::palette::Choice;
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
use super::pick::{PickItem, Picker, ROWS};

/// How often a question that is out is looked at.
const POLL: Duration = Duration::from_millis(30);
/// How long the pointer rests before the servers are asked about it.
const REST: Duration = Duration::from_millis(400);

/// A question about a document as it was.
pub(super) struct Question {
    pub(super) handle: RequestHandle,
    pub(super) pane: PaneId,
    pub(super) file: FileId,
    pub(super) version: u64,
    pub(super) offset: usize,
}

pub(super) struct List {
    pub(super) pane: PaneId,
    pub(super) file: FileId,
    pub(super) completion: Completion,
    /// The text the servers' ranges refer to.
    pub(super) requested: Arc<String>,
    pub(super) selected: usize,
    /// The first row in view.
    pub(super) top: usize,
    /// Where it was last drawn.
    pub(super) area: Rect,
}

pub(crate) use super::hover::Info;

#[derive(Default)]
pub(crate) struct Language {
    pub(crate) services: Option<Services>,
    /// The pointer rests here since then.
    rest: Option<(Instant, PaneId, usize)>,
    hovering: Option<Question>,
    /// The text, caret and scroll a hover was made over.
    seen: Option<(PaneId, u64, usize, (f32, f32))>,
    pub(crate) info: Option<Info>,
    definition: Option<Question>,
    completing: Option<Question>,
    outlining: Option<Question>,
    pub(super) symbol_query: Option<Question>,
    pub(super) ambient: super::ambient::Ambient,
    /// The completion entry being asked about, and the raw item it was.
    resolving: Option<(usize, serde_json::Value, Question)>,
    pub(super) on_type: Option<Question>,
    /// The fixes asked for the problems of the card.
    pub(super) fixing: Option<Question>,
    pub(super) wanted: Option<(super::refactor::Want, Question)>,
    pub(super) list: Option<List>,
    pub(super) picker: Option<Picker>,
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
        if self.wanted.is_some() || self.on_type.is_some() || self.fixing.is_some() || self.resolving.is_some() || self.symbol_query.is_some() || self.picker.as_ref().is_some_and(Picker::reading) || out.iter().any(|question| question.is_some()) {
            return Some(POLL);
        }
        let delay = self.delay();
        let rest = self.rest.map(|(since, ..)| delay.saturating_sub(since.elapsed()));
        rest.into_iter().chain(self.ambient.due()).min()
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
/// The chip of a `SymbolKind`.
fn symbol_badge(kind: u32) -> &'static str {
    match kind {
        1 => "F",
        2..=4 => "{}",
        5 => "C",
        6 => "m",
        7 | 8 => "p",
        9 => "c",
        10 => "E",
        11 => "I",
        12 => "fn",
        13 => "v",
        14 => "k",
        15..=21 => "·",
        22 => "e",
        23 => "S",
        24 => "ev",
        25 => "op",
        26 => "T",
        _ => "",
    }
}

fn add_symbols(items: &mut Vec<PickItem>, symbols: &[reply::Symbol], text: &str, depth: usize) {
    for symbol in symbols {
        items.push(PickItem {
            label: format!("{}{}", "  ".repeat(depth), symbol.name),
            detail: symbol.container.clone().or_else(|| symbol.detail.clone()).unwrap_or_default(),
            badge: symbol_badge(symbol.kind),
            faint: symbol.deprecated,
            under: None,
            choice: Some(Choice::Offset(symbol.selection.bytes(text).start)),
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
        // Hints (a compiler's "add `;` here", code that is compiled out) are not
        // underlined. Of the rest the more serious is drawn last, to stay on top.
        let mut found: Vec<_> = self
            .diagnostics(file)
            .iter()
            .filter(|d| d.severity != Severity::Hint)
            .map(|d| (d.severity, d.range.clone()))
            .collect();
        found.sort_by_key(|(severity, _)| match severity {
            Severity::Error => 2,
            Severity::Warning => 1,
            _ => 0,
        });
        found.into_iter().map(|(severity, range)| (range, color(severity))).collect()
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
        let roots = self.explorer.roots().to_vec();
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
        let Some(root) = self.language.services.as_ref().and_then(|s| s.undecided()).or_else(|| self.loose_folder()) else {
            return false;
        };
        if self.asked.contains(&root) {
            return false;
        }
        self.asked.push(root.clone());
        self.ask_about(root);
        true
    }

    /// The folder of a file opened outside every folder, when a language
    /// service would answer for it and nobody has decided about it.
    fn loose_folder(&self) -> Option<PathBuf> {
        let services = self.language.services.as_ref()?;
        let id = self.workspace.active_document()?;
        let document = self.workspace.core.documents.get(&id).filter(|d| d.is_text())?;
        // A file only being read starts nothing.
        if document.meta.read_only {
            return None;
        }
        let path = super::draw::plain_path(document.meta.local_path()?);
        if self.explorer.roots().iter().any(|root| path.starts_with(root)) {
            return None;
        }
        let folder = path.parent()?.to_path_buf();
        (services.unasked(&folder) && self.language_state().is_some()).then_some(folder)
    }

    /// The question itself. Enter trusts, as before; Escape leaves the folder
    /// undecided.
    pub(super) fn ask_about(&mut self, root: PathBuf) {
        self.dialog = Some(Dialog {
            title: tr("Do you trust this folder?").into(),
            message: format!(
                "{}\n\n{}\n{}",
                root.display(),
                tr("Trusting it lets extensions run programs for this folder, such as language servers."),
                tr("Without trust you can still open and edit files; those programs stay off."),
            ),
            parts: Vec::new(),
            link: None,
            buttons: vec![
                (tr("Don't Trust"), Command::Trust(root.clone(), false)),
                (tr("Trust"), Command::Trust(root, true)),
            ],
            selected: 1,
        });
    }

    /// The open folders the user said no to.
    pub(super) fn restricted(&self) -> Vec<PathBuf> {
        self.language.services.as_ref().map(|s| s.declined()).unwrap_or_default()
    }

    /// Asks again about a restricted folder: the one of the file in front,
    /// else the first.
    pub(super) fn review_trust(&mut self) {
        let declined = self.restricted();
        let active = self.workspace.active_path().map(super::draw::plain_path);
        let root = active
            .and_then(|path| declined.iter().find(|root| path.starts_with(root)))
            .or_else(|| declined.first());
        if let Some(root) = root.cloned() {
            self.ask_about(root);
        }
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
        let active = self.workspace.active_path().map(super::draw::plain_path);
        // The folder of the file in front, else a restricted one, else the first.
        let root = active
            .as_deref()
            .and_then(|path| self.explorer.roots().iter().find(|root| path.starts_with(root)).cloned())
            .or_else(|| self.restricted().into_iter().next())
            .or_else(|| self.explorer.root().map(Path::to_path_buf))
            .or_else(|| active.as_deref().and_then(Path::parent).map(Path::to_path_buf));
        match root {
            Some(root) => self.trust(root, trusted),
            None => self.tell(Level::Info, tr("Open a folder or a file first")),
        }
    }

    pub(super) fn jump(&mut self, path: PathBuf, range: impl FnOnce(&str) -> Range<usize> + 'static) {
        self.leave_mark();
        // Source outside every open folder that nobody has trusted, such as a
        // library's, is opened to be read: nothing is run or asked for it.
        if !self.external(&path) {
            self.arrive(path, range);
            return;
        }
        let select = move |shell: &mut Self| {
            let pane = shell.workspace.active_pane();
            if let Some(file) = shell.workspace.pane_document(pane) {
                if let Some(document) = shell.workspace.core.documents.get_mut(&file) {
                    document.meta.read_only = true;
                }
            }
            shell.select_bytes(range);
        };
        self.open_file(path, OpenMode::Permanent, Some(Box::new(select)));
    }

    /// Whether going to `path` leaves what the user works on and trusts. A file
    /// that is open already stays as it was opened.
    fn external(&self, path: &Path) -> bool {
        let Some(services) = &self.language.services else { return false };
        if self.workspace.file_id_for_path(path).is_some() {
            return false;
        }
        let real = |path: &Path| super::draw::plain_path(&path.canonicalize().unwrap_or_else(|_| path.to_path_buf()));
        let found = real(path);
        !services.trusted(&found)
            && !services.trusted(path)
            && !self.explorer.roots().iter().any(|root| found.starts_with(real(root)))
    }

    fn select_bytes(&mut self, range: impl FnOnce(&str) -> Range<usize>) {
        let pane = self.workspace.active_pane();
        let Some(mut editor) = self.workspace.editor_mut(pane) else { return };
        let range = range(editor.buffer().text());
        editor.set_selection(Selection::spanning(range.start, range.end));
        self.follow = true;
    }

    /// Goes there without remembering where from.
    pub(super) fn arrive(&mut self, path: PathBuf, range: impl FnOnce(&str) -> Range<usize> + 'static) {
        let select: super::loading::After = Box::new(move |shell: &mut Self| shell.select_bytes(range));
        self.open_file(path, OpenMode::Permanent, Some(select));
    }

    pub(super) fn question(&mut self, feature: Feature, pane: PaneId, offset: usize, extra: serde_json::Value) -> Option<Question> {
        self.question_with(feature, pane, offset, |spec| spec.extra(extra))
    }

    pub(super) fn question_with(
        &mut self,
        feature: Feature,
        pane: PaneId,
        offset: usize,
        tune: impl FnOnce(RequestSpec) -> RequestSpec,
    ) -> Option<Question> {
        // The servers have to have the text the question is about.
        let roots = self.explorer.roots().to_vec();
        let services = self.language.services.as_mut()?;
        services.mirror(&self.workspace, &roots);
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
        let problems: Vec<Diagnostic> =
            self.diagnostics(file).iter().filter(|d| d.range.start <= offset && offset <= d.range.end).cloned().collect();
        self.language.fixing = problems.first().map(|problem| (problem.range.start, problem.range.end)).and_then(|(start, end)| {
            let extra = serde_json::json!({ "context": { "triggerKind": 2, "diagnostics": [], "only": ["quickfix"] } });
            self.question_with(Feature::CodeAction, pane, start, |spec| spec.range(end).extra(extra))
        });
        self.language.info = (!problems.is_empty()).then(|| Info::new(pane, offset, problems));
        self.language.hovering = self.question(Feature::Hover, pane, offset, Default::default());
    }

    /// Puts away what the pointer asked about once the text under it is no
    /// longer the same: typed in, scrolled, or the caret moved.
    pub(super) fn follow_hover(&mut self) {
        let card = self.language.info.as_ref().filter(|info| matches!(info.card, super::hover::Card::Hover));
        let pane = card.map(|info| info.pane).or_else(|| self.language.rest.map(|(_, pane, _)| pane));
        let now = pane.and_then(|pane| {
            let editor = self.workspace.editor(pane)?;
            Some((pane, editor.buffer().version(), editor.cursor(), self.workspace.scroll(pane)))
        });
        let moved = matches!((self.language.seen, now), (Some(seen), Some(now)) if seen.0 == now.0 && seen != now);
        if moved {
            self.drop_hover();
        }
        self.language.seen = if moved { None } else { now };
    }

    /// The pointer left the text: what it asked about goes.
    pub(super) fn drop_hover(&mut self) -> bool {
        self.language.rest = None;
        self.language.hovering = None;
        let shown = self.language.info.as_ref().is_some_and(|info| matches!(info.card, super::hover::Card::Hover));
        if shown {
            self.language.info = None;
        }
        shown
    }

    /// Follows the pointer: resting on a word asks about it.
    pub(super) fn rest(&mut self, pane: Option<(PaneId, usize)>) -> bool {
        let same = self.language.rest.map(|(_, p, o)| (p, o)) == pane;
        // A signature or a peeked definition stays until it is put away.
        if self.language.info.as_ref().is_some_and(|info| !matches!(info.card, super::hover::Card::Hover)) {
            return false;
        }
        if pane.is_some_and(|(pane, offset)| self.card_is_about(pane, offset)) {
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
        // With no server to ask, what is at hand is offered at once.
        if self.language.completing.is_none() {
            self.list_completions(pane, offset, Vec::new(), false);
        }
    }

    /// Opens the list over `entries` and what is offered besides them.
    fn list_completions(&mut self, pane: PaneId, offset: usize, mut entries: Vec<Entry>, incomplete: bool) -> bool {
        self.offer_locally(pane, offset, &mut entries);
        let Some(file) = self.workspace.pane_document(pane) else { return false };
        let Some(document) = self.workspace.core.documents.get(&file) else { return false };
        if entries.is_empty() {
            return false;
        }
        let requested = document.buffer.text_snapshot();
        let word_start = completion::word_start(&requested, offset);
        let completion = Completion { word_start, cursor: offset, entries: Arc::new(entries), incomplete };
        self.language.list = Some(List { pane, file, completion, requested, selected: 0, top: 0, area: Rect::new(0.0, 0.0, 0.0, 0.0) });
        true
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
        let accept_on = self.settings.language_features.completion.accept_on.clone();
        let Some(list) = &mut self.language.list else { return false };
        let selected = list.selected.min(count - 1);
        match key {
            Key::Down => list.selected = (selected + 1) % count,
            Key::Up => list.selected = (selected + count - 1) % count,
            Key::Enter if accept_on != "tab" => self.accept(shown[selected].entry),
            Key::Tab if accept_on != "enter" => self.accept(shown[selected].entry),
            Key::Escape => self.language.list = None,
            _ => return false,
        }
        // The chosen row stays in view.
        if let Some(list) = &mut self.language.list {
            list.top = list.top.clamp((list.selected + 1).saturating_sub(ROWS), list.selected);
        }
        true
    }

    /// The wheel over the completion list.
    pub(super) fn scroll_completion(&mut self, delta: f32) {
        let most = self.shown().len().saturating_sub(ROWS);
        if let Some(list) = &mut self.language.list {
            list.top = (list.top as f32 - delta.signum() * 3.0).clamp(0.0, most as f32) as usize;
        }
    }

    /// A press on a row of the completion list takes it.
    pub(super) fn pick_completion(&mut self, row: usize) {
        if let Some(entry) = self.shown().get(row).map(|one| one.entry) {
            self.accept(entry);
        }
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
        changed |= self.poll_ambient();
        changed |= self.poll_resolve();
        changed |= self.poll_on_type();
        changed |= self.poll_fixes();
        changed |= self.poll_save_steps();
        changed |= self.poll_link();
        changed |= self.poll_previews();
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
        let found: Vec<(String, String)> = progress
            .usable(Feature::Hover)
            .iter()
            .filter_map(|part| Some((part.server.to_string(), reply::hover(&part.value, part.encoding)?.markdown.text.to_string())))
            .filter(|(_, markdown)| !markdown.trim().is_empty())
            .collect();
        if found.is_empty() {
            return false;
        }
        if !self.language.info.as_ref().is_some_and(|info| info.offset == question.offset) {
            self.language.info = Some(Info::new(question.pane, question.offset, Vec::new()));
        }
        if let Some(info) = &mut self.language.info {
            for (server, markdown) in &found {
                info.say(markdown);
                info.server.get_or_insert_with(|| server.to_string());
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
            self.pick_symbols(items);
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
        drop(requested);
        self.list_completions(question.pane, question.offset, entries, incomplete)
    }

    /// Asks the server about the marked entry: the import it brings along is
    /// often only spelled out then.
    pub(super) fn resolve_completion(&mut self) {
        if self.language.resolving.is_some() {
            return;
        }
        let shown = self.shown();
        let Some(list) = &self.language.list else { return };
        let Some(marked) = shown.get(list.selected.min(shown.len().saturating_sub(1))) else { return };
        let index = marked.entry;
        let Some(entry) = list.completion.entries.get(index).filter(|entry| !entry.resolved) else { return };
        let (raw, instance) = (entry.item.raw.clone(), entry.instance);
        let Some((pane, offset)) = self.here() else { return };
        let extra = raw.clone();
        let question = self.question_with(Feature::CompletionResolve, pane, offset, |spec| {
            spec.extra(extra).target(instance)
        });
        self.language.resolving = question.map(|question| (index, raw, question));
    }

    fn poll_resolve(&mut self) -> bool {
        let Some((_, _, question)) = &self.language.resolving else {
            self.resolve_completion();
            return false;
        };
        let progress = question.handle.poll();
        if !progress.finished {
            return false;
        }
        let Some((index, raw, _)) = self.language.resolving.take() else { return false };
        let found = progress
            .parts
            .first()
            .and_then(|part| reply::completion_item(&part.value, part.encoding));
        let Some(list) = &mut self.language.list else { return false };
        let entries = Arc::make_mut(&mut list.completion.entries);
        let Some(entry) = entries.get_mut(index).filter(|entry| entry.item.raw == raw) else { return false };
        // Asked once, whatever came back.
        entry.resolved = true;
        if let Some(mut item) = found {
            item.raw = raw;
            entry.item = item;
        }
        true
    }

    /// Lets the server tidy up after a character it asks to be told of.
    pub(super) fn typed_for_formatting(&mut self, typed: char) {
        let Some(services) = &self.language.services else { return };
        let resource = self.workspace.active_meta().map(|meta| &meta.resource);
        let wanted = services.on_type_characters(resource).contains(&typed);
        if !wanted {
            return;
        }
        let Some((pane, offset)) = self.here() else { return };
        let settings = self.editor_settings(pane);
        let extra = serde_json::json!({ "ch": typed.to_string(), "options": {
            "tabSize": settings.tab_width, "insertSpaces": !settings.use_tabs } });
        let question = self.question_with(Feature::OnTypeFormatting, pane, offset, |spec| spec.extra(extra));
        self.language.on_type = question;
    }

    fn poll_on_type(&mut self) -> bool {
        let Some(question) = &self.language.on_type else { return false };
        let progress = question.handle.poll();
        if !progress.finished {
            return false;
        }
        let Some(question) = self.language.on_type.take() else { return false };
        // Typing on makes the answer wrong.
        if self.still(&question).is_none() {
            return false;
        }
        let parts = progress.usable(Feature::OnTypeFormatting);
        let empty = parts.iter().all(|part| part.value.as_array().is_none_or(Vec::is_empty));
        if empty {
            return false;
        }
        self.apply_formatting(&question, &parts);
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
        let shown = self.shown();
        self.draw_completion(canvas, &shown);
        self.draw_picker(canvas);
        self.draw_hover(canvas);
    }
}
