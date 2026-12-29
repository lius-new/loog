//! Changes a language server or an extension asks for, and the lists of places
//! it can lead to: formatting, renaming, code actions, references and problems.

use crate::domain::notification_center::Severity;
use crate::features::localization::{tr, tr_with};
use super::language::Question;
use super::pick::{Head, PickItem};
use crate::features::language_service::diagnostics;
use super::*;
use crate::app::language_ui::edit::{Reply, Request as EditRequest};
use crate::app::workspace_edits::{DocumentChange, TextTransaction};
use crate::features::language_service::position::LineIndex;
use crate::features::language_service::reply::{self, Change, WorkspaceEdit};
use crate::features::language_service::uri;
use crate::features::providers::{Failure, Feature, RequestSpec};
use crate::ui::palette::Choice;

/// What a question is for.
pub(crate) enum Want {
    Format,
    /// Whether there is something to rename, and the word there if not said.
    Prepare(String),
    Rename,
    Actions,
    /// A chosen action whose changes the server had not spelled out.
    Resolve,
    References,
}

/// The code actions offered, and who offered each.
pub(crate) type Offered = Vec<(u64, reply::CodeAction)>;

/// The chip of an action's kind; every row has one so the titles line up.
fn action_badge(kind: Option<&str>) -> &'static str {
    match kind {
        Some(kind) if kind.starts_with("quickfix") => "fx",
        Some(kind) if kind.contains("generate") => "gn",
        Some(kind) if kind.starts_with("refactor") => "rf",
        Some(kind) if kind.starts_with("source") => "sr",
        _ => "ac",
    }
}

/// Actions that name a group sit together under a folded heading, after the
/// others. A group of one is not worth a heading.
fn action_rows(offered: &Offered) -> Vec<PickItem> {
    let grouped = |group: &Option<String>| {
        group.clone().filter(|name| offered.iter().filter(|(_, a)| a.group.as_ref() == Some(name)).count() > 1)
    };
    let row = |index: usize, action: &reply::CodeAction, under: Option<String>| PickItem {
        label: action.title.clone(),
        detail: action.disabled.clone().unwrap_or_default(),
        badge: action_badge(action.kind.as_deref()),
        faint: action.disabled.is_some(),
        under,
        choice: Some(Choice::Action(index)),
    };
    let mut rows = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for (index, (_, action)) in offered.iter().enumerate() {
        match grouped(&action.group) {
            None => rows.push(row(index, action, None)),
            Some(name) if !names.contains(&name) => names.push(name),
            Some(_) => {}
        }
    }
    for name in names {
        let members: Vec<_> = offered.iter().enumerate().filter(|(_, (_, a))| a.group.as_ref() == Some(&name)).collect();
        rows.push(PickItem { label: name.clone(), detail: members.len().to_string(), ..PickItem::default() });
        rows.extend(members.into_iter().map(|(index, (_, action))| row(index, action, Some(name.clone()))));
    }
    rows
}

impl Shell {
    pub(super) fn format_document(&mut self) {
        let Some(pane) = self.text_pane() else { return };
        let options = serde_json::json!({ "options": { "tabSize": 4, "insertSpaces": true } });
        self.want(Want::Format, pane, 0, |spec| spec.extra(options));
    }

    pub(super) fn ask_new_name(&mut self) {
        let Some(editor) = self.workspace.active_editor() else { return };
        let word = editor.word_range(editor.cursor());
        let Some(word) = editor.buffer().text().get(word) else { return };
        let word = word.to_owned();
        let Some((pane, cursor)) = self.text_pane().and_then(|pane| Some((pane, self.workspace.editor(pane)?.cursor()))) else { return };
        match self.question_with(Feature::PrepareRename, pane, cursor, |spec| spec) {
            Some(question) => self.language.wanted = Some((Want::Prepare(word), question)),
            None => self.pick_new_name(word),
        }
    }

    pub(super) fn rename_symbol(&mut self, name: String) {
        let Some(pane) = self.text_pane() else { return };
        let Some(cursor) = self.workspace.editor(pane).map(|e| e.cursor()) else { return };
        let extra = serde_json::json!({ "newName": name });
        self.want(Want::Rename, pane, cursor, |spec| spec.extra(extra));
    }

    pub(super) fn ask_code_actions(&mut self) {
        let Some(pane) = self.text_pane() else { return };
        let Some(editor) = self.workspace.editor(pane) else { return };
        let range = editor.selection().unwrap_or(editor.cursor()..editor.cursor());
        let extra = serde_json::json!({ "context": { "triggerKind": 1, "diagnostics": [] } });
        self.want(Want::Actions, pane, range.start, |spec| spec.range(range.end).extra(extra));
    }

    pub(super) fn find_references(&mut self) {
        let Some(pane) = self.text_pane() else { return };
        let Some(cursor) = self.workspace.editor(pane).map(|e| e.cursor()) else { return };
        let extra = serde_json::json!({ "context": { "includeDeclaration": true } });
        self.want(Want::References, pane, cursor, |spec| spec.extra(extra));
    }

    fn text_pane(&mut self) -> Option<PaneId> {
        let pane = self.workspace.active_pane();
        self.workspace.editor(pane).is_some().then_some(pane)
    }

    fn want(
        &mut self,
        want: Want,
        pane: PaneId,
        offset: usize,
        tune: impl FnOnce(RequestSpec) -> RequestSpec,
    ) {
        let feature = match want {
            Want::Format => Feature::Formatting,
            Want::Prepare(_) => Feature::PrepareRename,
            Want::Rename => Feature::Rename,
            Want::Actions => Feature::CodeAction,
            Want::Resolve => Feature::CodeActionResolve,
            Want::References => Feature::References,
        };
        match self.question_with(feature, pane, offset, tune) {
            Some(question) => self.language.wanted = Some((want, question)),
            None => self.tell(Severity::Info, tr("No language service for this file")),
        }
    }

    pub(super) fn poll_wanted(&mut self) -> bool {
        let Some((_, question)) = &self.language.wanted else { return false };
        let progress = question.handle.poll();
        if !progress.finished {
            return false;
        }
        let Some((want, question)) = self.language.wanted.take() else { return false };
        let Some(text) = self.still(&question) else {
            self.tell(Severity::Warning, tr("The file changed before the answer arrived; try again"));
            return true;
        };
        match want {
            Want::Prepare(word) => {
                let found = progress
                    .usable(Feature::PrepareRename)
                    .iter()
                    .find_map(|part| reply::prepare_rename(&part.value, part.encoding));
                // A server that cannot say gets the word under the caret.
                let unsupported = matches!(progress.failure, Some(Failure::Unsupported));
                let name = match found {
                    Some(target) => target.placeholder.or_else(|| {
                        target.span.map(|span| text[span.bytes(&text)].to_owned())
                    }).or(Some(word)),
                    None => unsupported.then_some(word),
                };
                match name.filter(|name| !name.is_empty()) {
                    Some(name) => self.pick_new_name(name),
                    None => self.tell(Severity::Info, tr("This cannot be renamed")),
                }
            }
            Want::Format => self.apply_formatting(&question, &progress.usable(Feature::Formatting)),
            Want::Rename => {
                let edit = progress
                    .usable(Feature::Rename)
                    .iter()
                    .filter(|part| !part.value.is_null())
                    .map(|part| reply::workspace_edit(&part.value, part.encoding))
                    .next();
                match edit {
                    Some(Ok(edit)) => {
                        if let Err(error) = self.apply_changes(edit, &[]) {
                            self.tell(Severity::Error, error);
                        }
                    }
                    Some(Err(error)) => self.tell(Severity::Error, error),
                    None => self.tell(Severity::Info, tr("This cannot be renamed")),
                }
            }
            Want::Actions => self.offer_actions(&progress.usable(Feature::CodeAction)),
            Want::Resolve => {
                let found = progress.usable(Feature::CodeActionResolve).iter().find_map(|part| {
                    reply::code_actions(&serde_json::Value::Array(vec![part.value.clone()]), part.encoding)
                        .into_iter()
                        .next()
                        .map(|action| (part.instance, action))
                });
                match found {
                    Some((source, action)) if !action.needs_resolve => self.perform(source, action),
                    _ => self.tell(Severity::Info, tr("The language service gave no changes for this action")),
                }
            }
            Want::References => {
                drop(text);
                self.show_places(Feature::References, &progress.usable(Feature::References));
            }
        }
        true
    }

    pub(super) fn apply_formatting(
        &mut self,
        question: &Question,
        parts: &[std::sync::Arc<crate::features::providers::Part>],
    ) {
        let Some(part) = parts.iter().find(|part| !part.value.is_null()) else {
            self.tell(Severity::Info, tr("Nothing to format"));
            return;
        };
        let Some(document) = self.workspace.core.documents.get(&question.file) else { return };
        let text = document.buffer.text_snapshot();
        let edits = reply::text_edits(&part.value, part.encoding)
            .into_iter()
            .map(|edit| (edit.span.bytes(&text), edit.new_text))
            .collect::<Vec<_>>();
        if edits.is_empty() {
            self.tell(Severity::Info, tr("Nothing to format"));
            return;
        }
        let change = DocumentChange { file: question.file, stamp: document.stamp(question.file), edits };
        if let Err(error) = self.commit_text(tr("Format"), vec![change]) {
            self.tell(Severity::Error, error);
        }
    }

    fn offer_actions(&mut self, parts: &[std::sync::Arc<crate::features::providers::Part>]) {
        let mut offered: Offered = parts
            .iter()
            .flat_map(|part| {
                reply::code_actions(&part.value, part.encoding)
                    .into_iter()
                    .map(|action| (part.instance, action))
            })
            .collect();
        if offered.is_empty() {
            self.tell(Severity::Info, tr("No code actions here"));
            return;
        }
        offered.sort_by_key(|(_, action)| {
            let fix = action.kind.as_deref().is_some_and(|kind| kind.starts_with("quickfix"));
            (action.disabled.is_some(), !action.preferred, !fix)
        });
        let entries = action_rows(&offered);
        self.offered = offered;
        self.pick_actions(entries);
    }

    pub(super) fn choose_action(&mut self, index: usize) {
        let Some((source, action)) = self.offered.get(index).cloned() else { return };
        if !action.needs_resolve {
            return self.perform(source, action);
        }
        let Some(pane) = self.text_pane() else { return };
        self.want(Want::Resolve, pane, 0, |spec| spec.extra(action.raw).target(source));
    }

    fn perform(&mut self, source: u64, action: reply::CodeAction) {
        if let Some(edit) = action.edit {
            if let Err(error) = self.apply_changes(edit, &[]) {
                self.tell(Severity::Error, error);
                return;
            }
        }
        if let (Some(_), Some(services)) = (&action.command, &self.language.services) {
            services.execute_command(source, &action.raw);
        }
    }

    /// A change asked for from outside: made here, and the asker told.
    pub(super) fn apply_request(&mut self, request: EditRequest) {
        let result = self.apply_changes(request.edit, &request.stamps);
        if let Err(error) = &result {
            self.tell(Severity::Error, format!("{}: {error}", request.title));
        }
        if let Some(Reply::Native(reply)) = request.reply {
            reply(result);
        }
    }

    /// Edits the text of the files named, opening those that are not. Either all
    /// of it is done or none; returns how many files changed.
    pub(super) fn apply_changes(
        &mut self,
        edit: WorkspaceEdit,
        stamps: &[(loog_workspace_api::ResourceRef, crate::domain::document::DocumentStamp)],
    ) -> Result<usize, String> {
        let active = self.workspace.active_pane();
        let shown = self.workspace.pane(active).and_then(|pane| pane.active());
        let mut changes = Vec::new();
        for change in edit.changes {
            let Change::Edit(document) = change else {
                return Err(tr("Edits that create, rename or delete files are not supported yet").into());
            };
            let path = uri::file_path(&document.uri)
                .ok_or_else(|| tr_with("Cannot use this file: {uri}", &[("uri", &document.uri.to_string())]))?;
            let file = match self.workspace.file_id_for_path(&path) {
                Some(file) => file,
                None => documents::open(&mut self.workspace, path.clone(), OpenMode::Permanent),
            };
            let found = self
                .workspace
                .core
                .documents
                .get(&file)
                .filter(|d| d.is_text() && !d.meta.read_only)
                .ok_or_else(|| tr_with("Cannot change {path}", &[("path", &path.display().to_string())]))?;
            let stamp = found.stamp(file);
            if stamps.iter().any(|(of, then)| *of == found.meta.resource && *then != stamp) {
                return Err(tr_with("{name} changed after the request", &[("name", &file_name(&path))]));
            }
            let text = found.buffer.text();
            let index = LineIndex::new(text);
            let mut edits = Vec::new();
            for edit in document.edits {
                let range = edit.span.bytes(text);
                if index.position(range.start, edit.span.encoding) != edit.span.start
                    || index.position(range.end, edit.span.encoding) != edit.span.end
                {
                    return Err(tr("The edit is outside the file").into());
                }
                edits.push((range, edit.new_text));
            }
            changes.push(DocumentChange { file, stamp, edits });
        }
        // Opening files moved the pane to them; go back to what was shown.
        if let Some(view) = shown {
            self.workspace.core.activate(active, view);
        }
        let files = changes.len();
        self.commit_text(tr("Change"), changes)?;
        Ok(files)
    }

    fn commit_text(&mut self, title: &str, documents: Vec<DocumentChange>) -> Result<(), String> {
        let Some(services) = &self.language.services else { return Ok(()) };
        let transaction = TextTransaction { title: title.into(), documents };
        services.commit(&mut self.workspace, &transaction)?;
        self.follow = true;
        Ok(())
    }

    /// Makes in the window a change an extension's command made to the services' copy.
    pub(super) fn commit_extension_text(&mut self, transaction: &TextTransaction) {
        let Some(services) = &mut self.language.services else { return };
        match services.commit(&mut self.workspace, transaction) {
            Ok(()) => self.follow = true,
            Err(error) => {
                services.mirror_again();
                self.tell(Severity::Error, format!("{}: {error}", transaction.title));
            }
        }
    }

    /// Lists what a server found, under the names of the files.
    pub(super) fn show_places(&mut self, feature: Feature, parts: &[std::sync::Arc<crate::features::providers::Part>]) {
        let mut places: Vec<(PathBuf, reply::Span)> = Vec::new();
        for part in parts {
            for location in reply::locations(&part.value, part.encoding) {
                let Some(path) = location.resource.local_path().map(Path::to_path_buf) else { continue };
                if !places.iter().any(|(of, at)| *of == path && at.start == location.span.start) {
                    places.push((path, location.span));
                }
            }
        }
        let (chip, aside, noun) = match feature {
            Feature::References => ("ref", "REFERENCES", ("reference", "references")),
            Feature::Declaration => ("dec", "DECLARATIONS", ("declaration", "declarations")),
            Feature::TypeDefinition => ("type", "TYPE DEFINITIONS", ("type definition", "type definitions")),
            Feature::Implementation => ("impl", "IMPLEMENTATIONS", ("implementation", "implementations")),
            _ => ("def", "DEFINITIONS", ("definition", "definitions")),
        };
        if places.is_empty() {
            self.tell(Severity::Info, tr(if feature == Feature::References { "No references found" } else { "Nothing was found there" }));
        } else {
            self.pick_places(Head { chip, title: String::new(), aside, noun }, places);
        }
    }

    /// The problems of every open file, the most serious first.
    pub(super) fn list_problems(&mut self) {
        let mut files: Vec<_> = self
            .workspace
            .core
            .documents
            .iter()
            .filter_map(|(id, d)| Some((*id, d.meta.local_path()?.to_path_buf())))
            .collect();
        files.sort_by(|a, b| a.1.cmp(&b.1));
        let root = self.explorer.root().map(Path::to_path_buf);
        let mut found = Vec::new();
        for (file, path) in files {
            let problems = self.diagnostics(file);
            if problems.is_empty() {
                continue;
            }
            let text = self.workspace.core.documents[&file].buffer.text_snapshot();
            let name = root.as_deref().and_then(|root| path.strip_prefix(root).ok()).unwrap_or(&path).display().to_string();
            for problem in problems.iter() {
                let line = text[..problem.range.start.min(text.len())].matches('\n').count() + 1;
                let badge = match problem.severity {
                    diagnostics::Severity::Error => "E",
                    diagnostics::Severity::Warning => "W",
                    diagnostics::Severity::Information => "I",
                    diagnostics::Severity::Hint => "H",
                };
                let entry = PickItem {
                    label: problem.message.lines().next().unwrap_or_default().to_owned(),
                    detail: format!("{}:{line}", file_name(&path)),
                    badge,
                    faint: problem.severity == diagnostics::Severity::Hint,
                    under: None,
                    choice: Some(Choice::Path(path.clone(), problem.range.clone())),
                };
                found.push((problem.severity, name.clone(), line, entry));
            }
        }
        found.sort_by(|a, b| (a.0, &a.1, a.2).cmp(&(b.0, &b.1, b.2)));
        if found.is_empty() {
            self.tell(Severity::Info, tr("No problems in the open files"));
        } else {
            self.pick_problems(found.into_iter().map(|(_, name, _, entry)| (name, entry)).collect());
        }
    }
}
