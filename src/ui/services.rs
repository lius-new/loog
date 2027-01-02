//! The extension host and language services behind the window. The window owns
//! the open documents; the services work on a copy of them that is refreshed
//! after every change.

use crate::app::application::ApplicationHandle;
use crate::app::context::AppContext;
use crate::app::language_ui::navigate::Place;
use crate::app::runtime::AppRuntime;
use crate::app::state::{AppState, Message};
use crate::app::workspace::Workspace;
use crate::app::workspace_edits::TextTransaction;
use crate::features::keys::actions::Action;
use crate::features::providers::{DocumentResults, RequestHandle, RequestSpec, Stamp};
use crate::features::settings::model::{Model, Values};
use crate::features::settings::rules::Settings;
use crate::infrastructure::extensions::trust_store::TrustStore;
use loog_render::Waker;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use crate::domain::preview::Owner;
use crate::infrastructure::extensions::preview::Renderer;

pub(crate) struct Services {
    context: AppContext,
    runtime: Arc<AppRuntime>,
    application: ApplicationHandle,
    /// What the copy was last made from.
    mirrored: u64,
    /// Where its carets were.
    carets: u64,
}

/// What the services asked of the window.
#[derive(Default)]
pub(crate) struct Delivered {
    pub(crate) messages: Vec<Message>,
    pub(crate) notices: Vec<crate::app::notifications::Notice>,
    pub(crate) jumps: Vec<Place>,
    pub(crate) edits: Vec<crate::app::language_ui::edit::Request>,
    pub(crate) actions: Vec<Action>,
    pub(crate) recent: Vec<super::recents::Asked>,
    /// Something happened: what the extensions list and offer may differ.
    pub(crate) changed: bool,
    /// The theme the services hold, which is one they picked up when the
    /// package providing the theme named by the settings loaded.
    pub(crate) theme: crate::features::settings::theme_id::ThemeId,
    pub(crate) palette: Vec<crate::app::palette::Asked>,
    pub(crate) file_picks: Vec<crate::app::palette::FilePick>,
    pub(crate) saves_ready: Vec<(FileId, bool)>,
    /// The extension that owns input, and its mode.
    pub(crate) input_mode: Option<(String, String)>,
    pub(crate) input_capture: Option<String>,
    pub(crate) input_caret: crate::features::extensions::input::CaretShape,
    pub(crate) committed: Vec<TextTransaction>,
    pub(crate) writes: Vec<crate::features::extensions::input::Write>,
    pub(crate) retired_previews: Vec<Option<String>>,
}

use super::extensions_binding::Frame;
use super::palette::{Does, ExtensionRow};
use loog_extension_host::PaletteEvent;
use crate::domain::identity::FileId;
use crate::features::extensions::ui::{Node, Origin, Payload};

pub(crate) fn preferences(settings: &Settings) -> Model {
    let settings = settings.clone();
    Model::new(Values {
        editor: settings.editor,
        editor_languages: settings.editor_languages,
        theme: settings.theme,
        encoding: settings.encoding,
        ui_scale: settings.ui_scale,
        ui_font_family: settings.ui_font_family,
        ui_language: settings.ui_language,
        default_shell: settings.default_shell,
        shell_options: crate::infrastructure::terminal::profiles::options(
            &settings.terminal_profiles,
        ),
        terminal_profiles: settings.terminal_profiles,
        terminal_cursor_blink: settings.terminal_cursor_blink,
        smooth_caret: settings.smooth_caret,
        explorer_auto_reveal: settings.explorer_auto_reveal,
        markdown: settings.markdown,
        check_for_updates: settings.check_for_updates,
        editor_font: settings.editor_font,
        terminal_font: settings.terminal_font,
        file_associations: settings.file_associations,
        languages: settings.languages,
        language_features: settings.language_features,
        project_settings: Vec::new(),
    })
}

/// Changes when anything the services look at does.
fn signature(workspace: &Workspace, roots: &[PathBuf]) -> u64 {
    let mut hasher = DefaultHasher::new();
    roots.hash(&mut hasher);
    for (id, document) in &workspace.core.documents {
        let stamp = document.stamp(*id);
        format!("{id:?} {stamp:?} {}", document.is_dirty()).hash(&mut hasher);
        document.meta.lang.name().hash(&mut hasher);
    }
    let pane = workspace.active_pane();
    format!("{pane:?} {:?}", workspace.pane(pane).and_then(|pane| pane.active())).hash(&mut hasher);
    hasher.finish()
}

/// Changes when the carets of the document being edited do, which changes
/// nothing else the services look at.
fn caret_signature(workspace: &Workspace) -> u64 {
    let mut hasher = DefaultHasher::new();
    if let Some(editor) = workspace.active_editor() {
        for selection in editor.selections() {
            (selection.cursor, selection.anchor).hash(&mut hasher);
        }
    }
    hasher.finish()
}

impl Services {
    /// Takes over settings that were changed while the window is open.
    pub(crate) fn apply_settings(&mut self, settings: &Settings) {
        let next = preferences(settings);
        self.context.update(|app| app.preferences = next);
        // The documents are looked at again under the new settings.
        self.mirrored = 0;
    }

    /// Loads the installed extensions on a thread of their own.
    pub(crate) fn start(settings: &Settings, waker: Waker) -> Services {
        let trust = Arc::new(TrustStore::default());
        if let Some(directory) =
            crate::infrastructure::language_packs::user_resource_directory("trust")
        {
            trust.attach(directory.join("roots.json"));
        }
        let runtime = Arc::new(AppRuntime::new(trust));
        let context = AppContext::new(AppState::new(preferences(settings)), &runtime);
        let application = ApplicationHandle::new(move || waker.wake());
        let loading = (context.clone(), application.clone(), runtime.clone());
        std::thread::spawn(move || {
            crate::app::extensions::start(&loading.0, &loading.1, &loading.2);
            // The window looks at what the start had to say.
            loading.1.post(|| {});
        });
        Services { context, runtime, application, mirrored: 0, carets: 0 }
    }

    /// The real host over the packages in `installed`, with its cache in `root`.
    #[cfg(test)]
    pub(crate) fn hosting(installed: &std::path::Path, root: &std::path::Path) -> Services {
        let services = Services::offline();
        let trust = services.runtime.trust().clone();
        trust.attach(root.join("trust.json"));
        let host = crate::app::extensions::host::ExtensionHost::start(
            services.context.clone(),
            services.application.clone(),
            root.join("cache"),
            trust,
            Some(root.join("settings.json")),
        )
        .unwrap();
        for package in crate::infrastructure::extensions::state::folders(installed, false) {
            if let Err(error) = host.load_package(&package) {
                println!("refused {}: {error}", package.display());
            }
        }
        services.context.update(|app| host.start_language_resources(app));
        services.runtime.install_extensions(host);
        services
    }

    /// The services without any extension, for tests to answer themselves.
    #[cfg(test)]
    pub(crate) fn offline() -> Services {
        let runtime = Arc::new(AppRuntime::new(Arc::new(TrustStore::default())));
        let context = AppContext::new(AppState::new(preferences(&Settings::default())), &runtime);
        let application = ApplicationHandle::new(|| {});
        Services { context, runtime, application, mirrored: 0, carets: 0 }
    }

    #[cfg(test)]
    pub(crate) fn language(&self) -> Arc<crate::app::language_services::LanguageServices> {
        self.runtime.language_services().expect("always there")
    }

    /// Lets the services see the documents and folders as they are now.
    pub(crate) fn mirror(&mut self, workspace: &Workspace, roots: &[PathBuf]) {
        let signature = signature(workspace, roots);
        let carets = caret_signature(workspace);
        if signature == self.mirrored {
            if carets != self.carets {
                self.carets = carets;
                self.follow_carets(workspace);
            }
            return;
        }
        self.mirrored = signature;
        self.carets = carets;
        self.runtime.trust().set_workspace(roots);
        self.context.update(|app| {
            app.workspace = workspace.clone();
            if app.explorer.model.roots() != roots {
                app.explorer.model.restore(roots.to_vec(), Vec::new());
            }
        });
    }

    /// Moves the carets of the copy and tells the extensions, without the rest
    /// of what a change of the documents sets off.
    fn follow_carets(&mut self, workspace: &Workspace) {
        let pane = workspace.active_pane();
        let Some(view) = workspace.pane(pane).and_then(|pane| pane.active()) else { return };
        let Some(seen) = workspace.core.views.get(&view) else { return };
        self.context.lend(|app| {
            app.workspace.core.views.insert(view, seen.clone());
            if let Some(extensions) = self.runtime.extensions() {
                extensions.observe(app);
            }
        });
    }

    /// Runs what other threads posted and returns what it asks of the window.
    pub(crate) fn drain(&mut self) -> Delivered {
        let tasks = self.application.take();
        let ran = !tasks.is_empty();
        if ran {
            for task in tasks {
                task();
            }
            // Newly loaded extensions have not seen the documents yet.
            self.context.update(|_| {});
        }
        let mut delivered = Delivered { changed: ran, ..Delivered::default() };
        self.context.lend(|app| {
            delivered.messages = std::mem::take(&mut app.messages);
            delivered.notices = std::mem::take(&mut app.notices);
            delivered.jumps = std::mem::take(&mut app.jumps);
            delivered.edits = std::mem::take(&mut app.edits);
            delivered.actions = std::mem::take(&mut app.actions);
            delivered.recent = std::mem::take(&mut app.recent_asked);
            delivered.theme = app.preferences.values().theme;
            delivered.palette = std::mem::take(&mut app.palette_asked);
            delivered.file_picks = std::mem::take(&mut app.file_picks);
            delivered.saves_ready = std::mem::take(&mut app.saves_ready);
            delivered.input_mode = app.extension_input.mode.clone();
            delivered.input_capture = app.extension_input.capture.clone();
            delivered.input_caret = app.extension_input.caret;
            delivered.committed = std::mem::take(&mut app.committed);
            delivered.writes = std::mem::take(&mut app.writes);
            delivered.retired_previews = std::mem::take(&mut app.retired_previews);
        });
        delivered
    }

    /// What the recent list needs to know about the owner of an entry; nothing
    /// while extensions are loading.
    pub(crate) fn recent_status(&self, owner: &str, version: Option<&str>) -> Option<crate::app::extensions::RecentStatus> {
        self.runtime.extensions().map(|host| host.recent_status(owner, version))
    }

    pub(crate) fn activate_recent(&self, owner: &str, key: &str) {
        if let Some(host) = self.runtime.extensions() {
            host.activate_recent(&self.context, owner, key);
        }
    }

    pub(crate) fn recent_removed(&self, owner: &str, key: &str) {
        if let Some(host) = self.runtime.extensions() {
            host.recent_removed(&self.context, owner, key);
        }
    }

    /// The installed language services, with how each stands for `resource`.
    pub(crate) fn language_services(
        &self,
        resource: Option<&loog_workspace_api::ResourceRef>,
    ) -> Vec<crate::features::language_services_menu::Service> {
        self.runtime.extensions().map(|host| host.language_services(resource)).unwrap_or_default()
    }

    pub(crate) fn service_candidates(&self) -> Option<Vec<crate::features::language_services_menu::Candidate>> {
        self.runtime.extensions()?.service_candidates()
    }

    /// What a link to an extension's route may say, or why it cannot reach it;
    /// `None` while extensions are being loaded.
    pub(crate) fn link_target(&self, id: &str, route: &str) -> Option<Result<crate::app::extensions::LinkTarget, String>> {
        self.runtime.extensions().map(|host| host.link_target(id, route))
    }

    pub(crate) fn deliver_link(&self, id: &str, route: &str, params: Vec<(String, String)>) {
        if let Some(host) = self.runtime.extensions() {
            host.deliver_link(&self.context, id, route, params);
        }
    }

    pub(crate) fn restart(&self, id: &str) {
        if let Some(host) = self.runtime.extensions() {
            host.restart(&self.context, id);
        }
    }

    pub(crate) fn turn_on(&self, id: &str) {
        if let Some(host) = self.runtime.extensions() {
            host.turn_on(&self.context, id);
        }
    }

    /// Whether an extension that is on failed.
    pub(crate) fn needs_attention(&self) -> bool {
        self.runtime.extensions().is_some_and(|host| host.needs_attention())
    }

    /// An open folder nobody has decided about yet.
    pub(crate) fn undecided(&self) -> Option<PathBuf> {
        self.runtime.trust().undecided().into_iter().next()
    }

    /// The colours the servers give the names of a document.
    pub(crate) fn semantic_colours(
        &self,
        document: &crate::domain::workspace::OpenDocument,
        id: crate::domain::identity::FileId,
    ) -> Option<std::sync::Arc<[crate::features::syntax::TokenSpan]>> {
        self.runtime
            .language_services()?
            .semantic_colours(&document.meta.resource, &document.stamp(id), &crate::features::syntax::Source::new(&document.buffer))
            .filter(|spans| !spans.is_empty())
    }

    /// The characters a server of `resource` formats after.
    pub(crate) fn on_type_characters(&self, resource: Option<&loog_workspace_api::ResourceRef>) -> Vec<char> {
        let Some(services) = self.runtime.language_services() else { return Vec::new() };
        services
            .capability_sources(resource)
            .iter()
            .filter_map(|source| source.providers.on_type_formatting.as_ref())
            .flat_map(|wanted| std::iter::once(&wanted.first).chain(&wanted.more))
            .filter_map(|text| text.chars().next())
            .collect()
    }

    /// The snippets packages contribute for `language`.
    pub(crate) fn snippets(&self, language: &str) -> Vec<(u64, Vec<serde_json::Value>)> {
        self.runtime.extensions().map(|host| host.snippet_sets(language)).unwrap_or_default()
    }

    /// Whether `path` lies in a folder the user said yes to.
    pub(crate) fn trusted(&self, path: &std::path::Path) -> bool {
        self.runtime.trust().is_trusted(path)
    }

    /// Whether nothing has been decided about `folder` yet.
    pub(crate) fn unasked(&self, folder: &std::path::Path) -> bool {
        use crate::features::extensions::trust::Decision;
        let trust = self.runtime.trust();
        trust.ready() && trust.decision_of(folder) == Decision::Undecided
    }

    /// The open folders the user said no to.
    pub(crate) fn declined(&self) -> Vec<PathBuf> {
        self.runtime.trust().declined_open()
    }

    /// Lets language servers and tools run in `root`, or stops them, and keeps
    /// the answer.
    pub(crate) fn decide_trust(&self, root: &std::path::Path, trusted: bool) -> std::io::Result<()> {
        let trust = self.runtime.trust();
        if trusted {
            trust.trust(root)?;
        } else {
            trust.decline(root)?;
        }
        if let Some(host) = self.runtime.extensions() {
            if trusted {
                host.resume_tools_in(&self.context, root);
            } else {
                host.stop_tools_in(root);
            }
        }
        self.context.update(|_| {});
        Ok(())
    }

    pub(crate) fn set_enabled(&self, id: &str, enabled: bool) {
        if let Some(host) = self.runtime.extensions() {
            host.set_enabled(&self.context, id, enabled);
        }
    }

    /// What the Extensions page lists, or nothing while they are loading.
    pub(crate) fn extension_frame(&self) -> Option<Frame> {
        self.runtime.extensions().map(|host| host.frame())
    }

    /// What the application wants the page to show: the extension whose install
    /// waits to be accepted, one to select and what to narrow the list to.
    pub(crate) fn extension_wishes(&self) -> (Option<String>, Option<String>, String) {
        let mut wishes = Default::default();
        self.context.lend(|app| {
            let ui = &mut app.extensions_ui;
            wishes = (ui.confirming.clone(), ui.selected.take(), std::mem::take(&mut ui.search));
        });
        wishes
    }

    pub(crate) fn cancel_install(&self) {
        self.context.update(|app| app.extensions_ui.confirming = None);
    }

    /// Installs or updates an extension of the registry. When that asks for
    /// something that matters, the first call only marks it as waiting.
    pub(crate) fn install(&self, id: &str) {
        if let Some(host) = self.runtime.extensions() {
            host.install(&self.context, id);
        }
    }

    pub(crate) fn uninstall(&self, id: &str) {
        if let Some(host) = self.runtime.extensions() {
            host.uninstall(&self.context, id);
        }
    }

    pub(crate) fn set_pinned(&self, id: &str, pinned: bool) {
        if let Some(host) = self.runtime.extensions() {
            host.set_pinned(&self.context, id, pinned);
        }
    }

    pub(crate) fn roll_back(&self, id: &str) {
        if let Some(host) = self.runtime.extensions() {
            host.roll_back(&self.context, id);
        }
    }

    /// The settings extensions declare, with the values in force.
    pub(crate) fn extension_settings(&self) -> Vec<crate::features::extensions::settings::Section> {
        self.runtime.extensions().map(|host| host.settings_sections()).unwrap_or_default()
    }

    /// The settings files changed: running extensions are told.
    pub(crate) fn settings_changed(&self) {
        if let Some(host) = self.runtime.extensions() {
            self.context.lend(|app| host.refresh_settings(app));
        }
    }

    pub(crate) fn import_extension(&self, archive: &std::path::Path) {
        if let Some(host) = self.runtime.extensions() {
            host.import(&self.context, archive);
        }
    }

    pub(crate) fn language_candidates(&self) -> Option<Vec<crate::features::highlight_menu::Candidate>> {
        self.runtime.extensions()?.language_candidates()
    }

    /// Reads the registry index; `force` fetches it even if it was this run.
    pub(crate) fn refresh_registry(&self, force: bool) {
        if let Some(host) = self.runtime.extensions() {
            host.refresh_registry(&self.context, force);
        }
    }

    /// Fetches the readme and contents of a registry extension, once.
    pub(crate) fn load_details(&self, id: &str) {
        if let Some(host) = self.runtime.extensions() {
            host.load_details(&self.context, id);
        }
    }

    /// Hands what the person did in the palette to the extension it is for.
    pub(crate) fn palette_event(&self, owner: &str, generation: u64, event: PaletteEvent) {
        if let Some(host) = self.runtime.extensions() {
            host.palette_event(owner, generation, event);
        }
    }

    /// The rows extensions add to the command list: those of running ones, then
    /// those kept for ones that are not.
    pub(crate) fn extension_rows(&self, language: Option<&str>) -> Vec<ExtensionRow> {
        let Some(host) = self.runtime.extensions() else { return Vec::new() };
        let mut published = Default::default();
        self.context.lend(|app| published = app.published.clone());
        let published: std::collections::BTreeMap<String, crate::app::palette::Published> =
            published;
        let mut rows = Vec::new();
        for (owner, of) in &published {
            rows.extend(of.entries.iter().map(|entry| ExtensionRow {
                title: entry.title.clone(),
                category: entry.category.clone(),
                detail: entry.detail.clone().unwrap_or_default(),
                does: Does::Published {
                    owner: owner.clone(),
                    generation: of.generation,
                    id: entry.id.clone(),
                },
            }));
        }
        for (owner, entries) in host.retained_rows() {
            if published.contains_key(&owner) {
                continue;
            }
            rows.extend(entries.into_iter().map(|entry| ExtensionRow {
                title: entry.title,
                category: entry.category,
                detail: entry.detail.unwrap_or_default(),
                does: Does::Retained { owner: owner.clone(), id: entry.id },
            }));
        }
        for row in host.runnable_rows(language) {
            let mut category = row.owner_name.clone();
            for name in &row.item.group {
                category.push_str(" › ");
                category.push_str(name);
            }
            rows.push(ExtensionRow {
                title: row.item.label.clone(),
                category,
                detail: row.item.detail.clone().unwrap_or_default(),
                does: Does::Runnable {
                    owner: row.owner,
                    generation: row.generation,
                    set: row.set,
                    id: row.item.id,
                },
            });
        }
        rows
    }

    /// Does what a row of an extension in the command list stands for.
    pub(crate) fn choose_row(&self, does: Does) {
        let Some(host) = self.runtime.extensions() else { return };
        match does {
            Does::Published { owner, generation, id } => {
                host.palette_event(&owner, generation, PaletteEvent::Entry(id));
            }
            Does::Retained { owner, id } => host.choose_retained_entry(&self.context, &owner, &id),
            Does::Runnable { owner, generation, set, id } => {
                host.run_runnable(&self.context, &owner, generation, &set, &id);
            }
        }
    }

    /// Runs the extensions that change `file` before it is saved. False when
    /// none do; otherwise the file comes back in [`Delivered::saves_ready`].
    pub(crate) fn prepare_save(&self, file: FileId) -> bool {
        let Some(host) = self.runtime.extensions() else { return false };
        let mut participates = false;
        self.context.lend(|app| participates = host.participates(app, &[file]));
        if participates {
            host.prepare_save(
                &self.context,
                vec![file],
                Box::new(move |context, ok| context.update(|app| app.saves_ready.push((file, ok)))),
            );
        }
        participates
    }

    /// Hands the keys of a key rule to the extension hook it names.
    pub(crate) fn run_hook(&self, hook: &str, keys: &str) {
        if let Some(host) = self.runtime.extensions() {
            host.run_hook(&self.context, hook, keys);
        }
    }

    /// The views extensions show while `context` is what is looked at.
    pub(crate) fn extension_views(&self, context: Option<&str>) -> Vec<Arc<Node>> {
        let mut roots = Vec::new();
        self.context.lend(|app| roots = app.extension_widgets.roots_for(context));
        roots
    }

    /// Tells the extension what the person did to its view.
    pub(crate) fn widget_event(&self, origin: Origin, payload: Payload) {
        if let Some(host) = self.runtime.extensions() {
            self.context.lend(|app| host.ui_event(app, origin, payload));
        }
    }

    /// The extension that previews `path` and how to run its view. With
    /// `owner`, only that one.
    pub(crate) fn preview_renderer(
        &self,
        path: &std::path::Path,
        owner: Option<&Owner>,
    ) -> Option<Result<(Owner, Renderer), String>> {
        self.runtime.extensions()?.file_preview(path, owner)
    }

    /// For what has to run on the window's thread.
    pub(crate) fn application(&self) -> ApplicationHandle {
        self.application.clone()
    }

    pub(crate) fn retry_extensions(&self) {
        if let Some(host) = self.runtime.extensions() {
            host.retry_failed(&self.context);
        }
    }

    pub(crate) fn stop_extensions(&self) {
        if let Some(host) = self.runtime.extensions() {
            host.stop_all(&self.context);
        }
    }

    /// Looks the registry up for extensions that add the language of `name`.
    pub(crate) fn find_extension(&self, name: &str) {
        if let Some(host) = self.runtime.extensions() {
            host.find_for_file(&self.context, name);
        }
    }

    pub(crate) fn reload_extensions(&self) {
        if let Some(host) = self.runtime.extensions() {
            host.reload_all(&self.context);
        }
    }

    /// The commands extensions declare: the name to run and the title.
    pub(crate) fn commands(&self) -> Vec<(String, String)> {
        self.runtime.extensions().map(|host| host.commands()).unwrap_or_default()
    }

    pub(crate) fn run_command(&self, command: &str) {
        if let Some(host) = self.runtime.extensions() {
            host.run_command(&self.context, command);
        }
    }

    /// Makes a set of text changes in the window's documents, all or none.
    pub(crate) fn commit(
        &self,
        workspace: &mut Workspace,
        transaction: &TextTransaction,
    ) -> Result<(), String> {
        let mut done = Ok(());
        self.context.lend(|app| {
            std::mem::swap(&mut app.workspace, workspace);
            done = crate::app::workspace_edits::commit(app, transaction, &Default::default())
                .map(|_| ())
                .map_err(|error| error.message);
            std::mem::swap(&mut app.workspace, workspace);
        });
        done
    }

    /// Answers a write an extension asked for.
    pub(crate) fn written(
        &self,
        write: &crate::features::extensions::input::Write,
        status: loog_extension_host::WriteStatus,
    ) {
        if let Some(host) = self.runtime.extensions() {
            host.written(write.extension.clone(), write.generation, write.ticket, status);
        }
    }

    /// Copies the documents again the next time, after the copy and the window parted.
    pub(crate) fn mirror_again(&mut self) {
        self.mirrored = Default::default();
    }

    /// Runs what a code action asks of the service that offered it.
    pub(crate) fn execute_command(&self, source: u64, raw: &serde_json::Value) {
        if let Some(host) = self.runtime.extensions() {
            host.execute_provider_command(source, raw);
        }
    }

    /// Diagnostics and colors published for a document as it is.
    pub(crate) fn results(
        &self,
        workspace: &Workspace,
        id: crate::domain::identity::FileId,
    ) -> DocumentResults {
        let Some(document) = workspace.core.documents.get(&id) else {
            return DocumentResults::default();
        };
        let Some(services) = self.runtime.language_services() else {
            return DocumentResults::default();
        };
        services.results(document.meta.resource.clone(), &document.stamp(id))
    }

    pub(crate) fn request(&self, spec: RequestSpec) -> Option<RequestHandle> {
        Some(self.runtime.language_services()?.request(spec))
    }

    pub(crate) fn saved(&self, saved: crate::domain::document::SaveSnapshot) {
        if let Some(services) = self.runtime.language_services() {
            services.saved_document(saved);
        }
    }
}

/// The state of a document as language servers are told of it.
pub(crate) fn lsp_stamp(stamp: &crate::domain::document::DocumentStamp) -> Stamp {
    Stamp { incarnation: stamp.incarnation, version: stamp.version }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caret_that_only_moved_reaches_the_services() {
        let mut services = Services::offline();
        let mut workspace = Workspace::new();
        workspace.open_path("caret.txt".into(), "some text".into());
        services.mirror(&workspace, &[]);
        workspace.active_editor_mut().unwrap().set_cursor(4);
        services.mirror(&workspace, &[]);
        let mut seen = None;
        services.context.lend(|app| seen = app.workspace.active_editor().map(|editor| editor.cursor()));
        assert_eq!(seen, Some(4));
    }

    /// Starts the real host on the packages of `LOOG_TEST_EXTENSIONS`, with its
    /// cache and trust list in a temporary folder, and waits for a language
    /// server to find the mistake in a Rust file.
    #[test]
    fn installed_extensions_load_and_a_language_server_answers() {
        let Some(installed) = std::env::var_os("LOOG_TEST_EXTENSIONS") else { return };
        let root = std::env::temp_dir().join(format!("loog-host-{}", std::process::id()));
        std::fs::create_dir_all(root.join("project/src")).unwrap();
        let project = std::fs::canonicalize(root.join("project")).unwrap();
        std::fs::write(
            project.join("Cargo.toml"),
            "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n",
        )
        .unwrap();
        std::fs::write(project.join("src/main.rs"), "fn main() {\n    let x: u32 = \"\";\n}\n")
            .unwrap();
        crate::infrastructure::language_packs::initialize();

        let mut services = Services::offline();
        let trust = services.runtime.trust().clone();
        trust.attach(root.join("trust.json"));
        let host = crate::app::extensions::host::ExtensionHost::start(
            services.context.clone(),
            services.application.clone(),
            root.join("cache"),
            trust.clone(),
            None,
        )
        .unwrap();
        for package in crate::infrastructure::extensions::state::folders(Path::new(&installed), false)
        {
            match host.load_package(&package) {
                Ok(id) => println!("loaded {id}"),
                Err(error) => println!("refused {}: {error}", package.display()),
            }
        }
        services.context.update(|app| host.start_language_resources(app));
        services.runtime.install_extensions(host);
        let listed = services.extension_frame().unwrap();
        assert!(!listed.installed.is_empty(), "nothing was loaded");
        println!("{} installed, {} in the registry", listed.installed.len(), listed.available.len());

        let mut workspace = Workspace::new();
        let roots = vec![project.clone()];
        trust.trust(&project).unwrap();
        let id = crate::app::documents::open(
            &mut workspace,
            project.join("src/main.rs"),
            crate::app::workspace::OpenMode::Permanent,
        );
        workspace.core.set_language_rules(
            crate::domain::language::Registry::builtin(),
            Default::default(),
        );
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(90);
        loop {
            services.mirror(&workspace, &roots);
            for message in services.drain().messages {
                println!("{}", message.text);
            }
            let found = services.results(&workspace, id).diagnostics;
            if let Some(found) = found.filter(|list| !list.is_empty()) {
                println!("{}", found[0].message);
                break;
            }
            if std::time::Instant::now() > limit {
                println!("no diagnostics arrived");
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        drop(services);
        let _ = std::fs::remove_dir_all(&root);
    }
}
