//! Applying what a `loog://` link, a command-line argument or a launch handed
//! over by another process asks for. Parsing lives in `features::deeplink`; this
//! is the one place that turns a request into a change of the window. See
//! `docs/architecture/deeplinks.md`.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::dock::Dock;
use crate::domain::notification_center::Severity;
use super::*;
use crate::features::deeplink::{
    Batch, OpenTarget, Origin, Page, Place, Request as LinkRequest, Resource, View as Form,
};
use crate::features::keys::actions::Action;
use crate::features::localization::{tr, tr_with};
use crate::infrastructure::single_instance;

/// The most requests applied from one launch.
const MAX_REQUESTS: usize = 16;
/// How long the prompt ignores an answer after it appears.
const INPUT_GUARD: Duration = Duration::from_millis(300);
/// Links from the outside that may wait for an answer, per extension.
const MAX_WAITING_PER_EXTENSION: usize = 8;
/// Parameters listed in the prompt, and characters of each.
const SHOWN_PARAMS: usize = 6;
const SHOWN_CHARS: usize = 60;

/// A link to an extension that waits for the user's answer.
struct Waiting {
    id: String,
    route: String,
    params: Vec<(String, String)>,
    extension: String,
    label: String,
}

#[derive(Default)]
pub(crate) struct Links {
    /// What waits for extensions or the repository to have been read.
    deferred: Vec<(Origin, LinkRequest)>,
    waiting: VecDeque<Waiting>,
    /// When the prompt on screen appeared.
    shown: Option<Instant>,
}

/// A value of a link on one line, cut to what the prompt has room for.
fn shown(value: &str) -> String {
    let flat: String = value.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    match flat.char_indices().nth(SHOWN_CHARS) {
        Some((end, _)) => format!("{}…", &flat[..end]),
        None => flat,
    }
}

/// The lines naming what a link would hand over.
pub(super) fn param_lines(params: &[(String, String)]) -> Vec<String> {
    let mut lines: Vec<String> =
        params.iter().take(SHOWN_PARAMS).map(|(key, value)| format!("{} = {}", shown(key), shown(value))).collect();
    if params.len() > SHOWN_PARAMS {
        lines.push(tr_with("and {count} more", &[("count", &(params.len() - SHOWN_PARAMS).to_string())]));
    }
    lines
}

impl Shell {
    /// The link for what a tab shows: a text file at the caret when it is the
    /// one in front.
    pub(super) fn view_link(&mut self, view: ViewId, path: &Path) -> String {
        let place = (self.workspace.active() == Some(view))
            .then(|| self.workspace.active_editor().map(|editor| editor.line_col()))
            .flatten()
            .filter(|position| *position != (0, 0))
            .map(|(line, column)| Place { line: line + 1, column: Some(column + 1), ..Place::default() });
        crate::features::deeplink::open_url(path, &OpenTarget { place, ..OpenTarget::native(path) })
    }

    fn refuse(&mut self, text: impl Into<String>) {
        self.tell(Severity::Error, text.into());
    }

    /// Applies one launch.
    pub(crate) fn apply_links(&mut self, batch: Batch) {
        let origin = batch.origin.unwrap_or(Origin::Cli);
        if let Some(error) = batch.errors.into_iter().next() {
            self.refuse(error);
        }
        let mut requests = batch.requests;
        if requests.len() > MAX_REQUESTS {
            requests.truncate(MAX_REQUESTS);
            self.tell(Severity::Warning, tr("Too many links at once; the rest were ignored"));
        }
        for request in requests {
            self.apply_link(origin, request);
        }
    }

    /// What other launches forwarded, and what had to wait.
    pub(super) fn take_links(&mut self) {
        let batches = single_instance::take_batches();
        if !batches.is_empty() {
            single_instance::activate_window();
        }
        for batch in batches {
            self.apply_links(batch);
        }
        for (origin, request) in std::mem::take(&mut self.links.deferred) {
            self.apply_link(origin, request);
        }
    }

    fn apply_link(&mut self, origin: Origin, request: LinkRequest) {
        match request {
            LinkRequest::Open(target) => self.open_link(target),
            LinkRequest::Folder(path) => self.open_path(path, OpenMode::Permanent),
            LinkRequest::Page { page, query, install } => match page {
                Page::Settings => self.run(Command::Do(Action::OpenSettings)),
                Page::Keymap => self.run(Command::Do(Action::OpenKeymap)),
                Page::Extensions => {
                    self.open_extensions();
                    // The page only shows what was asked about; installing stays a press.
                    let page = &mut self.pages.extensions;
                    if let Some(install) = install {
                        page.search.set(&install.id);
                        page.selected = Some(install.id);
                    } else if let Some(query) = query {
                        page.search.set(&query);
                    }
                }
                Page::SourceControl => self.run(Command::Do(Action::OpenSourceControl)),
                Page::Search => self.run(Command::Do(Action::OpenSearch)),
                Page::Output => self.show_dock(Dock::Output),
                Page::Problems => self.show_dock(Dock::Problems),
            },
            LinkRequest::Search(query) => {
                self.open_search();
                let search = &mut self.search;
                search.query.set(&query.text);
                search.options.regex = query.regex;
                search.options.case_sensitive = query.case_sensitive;
                search.options.whole_word = query.whole_word;
                search.filters_open = query.include.is_some() || query.exclude.is_some();
                search.include.set(query.include.as_deref().unwrap_or_default());
                search.exclude.set(query.exclude.as_deref().unwrap_or_default());
                search.refresh += 1;
                self.run_search();
            }
            // Nothing is cloned until the address is accepted.
            LinkRequest::Clone { url } => {
                if !crate::features::deeplink::safe_clone_url(&url) {
                    self.refuse(tr("The link names a repository address that Loog does not clone"));
                } else if self.cloning.is_some() {
                    self.tell(Severity::Warning, tr("A clone is already running."));
                } else {
                    self.prompt_name(super::files::Naming::Clone);
                    if let Some(prompt) = &mut self.prompt {
                        prompt.field.set(&url);
                    }
                }
            }
            LinkRequest::GitCommit { repo, sha } => self.show_linked_commit(origin, repo, sha),
            LinkRequest::Extension { id, route, params } => self.link_extension(origin, id, route, params),
        }
    }

    fn open_link(&mut self, target: OpenTarget) {
        let Resource::Native(path) = &target.resource else {
            // A link never connects a provider: that may need credentials.
            return self.refuse(tr("That environment is not connected. Connect it, then open the link again"));
        };
        let path = std::path::absolute(path).unwrap_or_else(|_| path.clone());
        let Ok(metadata) = std::fs::metadata(&path) else {
            return self.refuse(tr("The linked file does not exist"));
        };
        if metadata.is_dir() {
            return self.open_path(path, OpenMode::Permanent);
        }
        let (place, form) = (target.place, target.view);
        let after = move |shell: &mut Shell| {
            if let Some(form) = form {
                shell.show_as(form);
            }
            if let Some(place) = place {
                shell.place_caret(&place);
            }
        };
        self.open_file(path, OpenMode::Permanent, Some(Box::new(after)));
    }

    /// Switches the file in front to the form a link names.
    fn show_as(&mut self, form: Form) {
        let previewed = self
            .workspace
            .active_document()
            .and_then(|id| self.workspace.core.documents.get(&id))
            .is_some_and(|document| document.preview.is_some());
        if previewed != (form == Form::Preview) {
            self.toggle_source();
        }
    }

    fn place_caret(&mut self, place: &Place) {
        let Some(mut editor) = self.workspace.active_editor_mut() else { return };
        let buffer = editor.buffer();
        let last = buffer.line_count().saturating_sub(1);
        let offset = |line: usize, column: usize| {
            buffer.offset_at_char_column(line.saturating_sub(1).min(last), column.saturating_sub(1))
        };
        let start = offset(place.line, place.column.unwrap_or(1));
        let end = (place.end_line.is_some() || place.end_column.is_some())
            .then(|| offset(place.end_line.unwrap_or(place.line), place.end_column.unwrap_or(usize::MAX)));
        match end {
            Some(end) if end > start => editor.select_range(start..end),
            _ => editor.set_cursor(start),
        }
        drop(editor);
        self.follow = true;
    }

    fn show_linked_commit(&mut self, origin: Origin, repo: PathBuf, sha: String) {
        if !self.explorer.roots().iter().any(|root| repo.starts_with(root) || root.starts_with(&repo)) {
            return self.refuse(tr("The commit's repository is not open in this window"));
        }
        let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else {
            // The repository has not been read yet.
            self.links.deferred.push((origin, LinkRequest::GitCommit { repo, sha }));
            return;
        };
        if plain(&root) != plain(&repo) {
            return self.refuse(tr("The commit's repository is not open in this window"));
        }
        self.show_dock(Dock::Commits);
        self.history.pick(root, sha, self.waker.clone());
    }

    /// A link for an extension's route. From the command line it goes straight to
    /// the extension; from anywhere else the user is asked first, every time.
    /// Nothing is started and nothing is given to the extension until they agree.
    fn link_extension(&mut self, origin: Origin, id: String, route: String, params: Vec<(String, String)>) {
        let Some(found) = self.language.services.as_ref().and_then(|s| s.link_target(&id, &route)) else {
            // Extensions are still being loaded.
            self.links.deferred.push((origin, LinkRequest::Extension { id, route, params }));
            return;
        };
        let target = match found {
            Ok(target) => target,
            Err(error) => return self.refuse(error),
        };
        if origin == Origin::Cli {
            if let Some(services) = &self.language.services {
                services.deliver_link(&id, &route, params);
            }
            return;
        }
        if self.links.waiting.iter().filter(|w| w.id == id).count() >= MAX_WAITING_PER_EXTENSION {
            return self.refuse(tr("Too many links are waiting for an answer"));
        }
        let (extension, label) = (target.extension, target.label);
        self.links.waiting.push_back(Waiting { id, route, params, extension, label });
    }

    /// Puts the next waiting link's question up, when nothing else is asked.
    pub(super) fn ask_about_link(&mut self) {
        if self.dialog.is_some() {
            return;
        }
        let Some(next) = self.links.waiting.pop_front() else { return };
        self.links.shown = Some(Instant::now());
        self.dialog = Some(Dialog {
            title: tr_with("A link wants to use {extension}", &[("extension", &shown(&next.extension))]),
            message: shown(&next.label),
            parts: Vec::new(),
            link: None,
            buttons: vec![
                (tr("Cancel"), Command::Dismiss),
                (tr("Allow"), Command::AllowLink(next.id, next.route, next.params)),
            ],
            selected: 0,
        });
    }

    /// Whether an answer to a link's question comes too soon to have been meant.
    pub(super) fn link_guarded(&self) -> bool {
        self.links.shown.is_some_and(|at| at.elapsed() < INPUT_GUARD)
    }

    pub(super) fn allow_link(&mut self, id: &str, route: &str, params: Vec<(String, String)>) {
        if let Some(services) = &self.language.services {
            services.deliver_link(id, route, params);
        }
        self.serve();
    }
}

/// The link that opens `path`, with nothing else asked of it.
pub(super) fn path_link(path: &Path) -> String {
    crate::features::deeplink::open_url(path, &OpenTarget::native(path))
}

/// A repository's paths are written with either separator, and perhaps verbatim.
fn plain(path: &Path) -> PathBuf {
    super::draw::plain_path(path).components().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_link_hands_over_is_listed_on_one_line_each_and_cut() {
        let params: Vec<_> = (0..8).map(|at| (format!("k{at}"), "line\nbreak".to_owned())).collect();
        let lines = param_lines(&params);
        assert_eq!(lines.len(), SHOWN_PARAMS + 1);
        assert_eq!(lines[0], "k0 = line break");
        assert_eq!(shown(&"x".repeat(400)).chars().count(), SHOWN_CHARS + 1);
    }
}
