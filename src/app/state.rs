//! What extensions and language services read and change. The window owns the
//! open documents; it lends them here while their work runs.

use super::notifications::Handler;
use super::workspace::Workspace;
use crate::domain::identity::FileId;
use crate::domain::notification_center::Raise;
use crate::features::keys::actions::Action;
use std::collections::BTreeMap;

/// Left, top, width and height in the window's units.
pub(crate) type Area = [f32; 4];

#[derive(Clone, Default)]
pub(crate) struct Explorer {
    pub(crate) model: crate::features::explorer::model::ExplorerModel,
    pub(crate) resources: crate::features::resource_tree::Tree,
}

#[derive(Clone, Default)]
pub(crate) struct LanguageUi {
    pub(crate) next_transaction: u64,
    pub(crate) transactions: BTreeMap<u64, Vec<FileId>>,
    pub(crate) rect: Option<Area>,
}

#[derive(Clone, Default)]
pub(crate) struct Editor {
    pub(crate) language: LanguageUi,
}

#[derive(Clone, Default)]
pub(crate) struct ExtensionsUi {
    pub(crate) selected: Option<String>,
    pub(crate) confirming: Option<String>,
    /// What the list is narrowed to, when the application asked for it.
    pub(crate) search: String,
}

impl ExtensionsUi {
    pub(crate) fn show_installed(&mut self, id: String) {
        self.search.clear();
        self.selected = Some(id);
    }
}

/// Something to show the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Message {
    pub(crate) text: String,
    pub(crate) failed: bool,
}

#[derive(Default, Clone)]
pub(crate) struct Drawer {
    pub(crate) visible: bool,
}

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) workspace: Workspace,
    pub(crate) explorer: Explorer,
    pub(crate) preferences: crate::features::settings::model::Model,
    pub(crate) editor: Editor,
    pub(crate) extensions_ui: ExtensionsUi,
    pub(crate) extension_input: crate::features::extensions::input::Input,
    pub(crate) extension_widgets: crate::features::extensions::ui::Model,
    pub(crate) keymap: crate::features::keys::session::Session,
    /// What has been said and not yet shown.
    pub(crate) messages: Vec<Message>,
    pub(crate) drawer: Drawer,
    /// What extensions asked of the command palette, for the window to do.
    pub(crate) palette_asked: Vec<super::palette::Asked>,
    pub(crate) file_picks: Vec<super::palette::FilePick>,
    /// Files the save participants are done with, and whether to write them.
    /// Extensions whose previews are to stop; none means all of them.
    pub(crate) retired_previews: Vec<Option<String>>,
    pub(crate) saves_ready: Vec<(crate::domain::identity::FileId, bool)>,
    pub(crate) published: BTreeMap<String, super::palette::Published>,
    /// Changes to files waiting for the window to make them.
    pub(crate) edits: Vec<super::language_ui::edit::Request>,
    /// Places to go to.
    pub(crate) jumps: Vec<super::language_ui::navigate::Place>,
    /// Commands of the window that an extension asked for.
    pub(crate) actions: Vec<Action>,
    /// What extensions asked of the recent list.
    pub(crate) recent_asked: Vec<crate::ui::recents::Asked>,
}

impl AppState {
    pub(crate) fn new(preferences: crate::features::settings::model::Model) -> Self {
        AppState {
            workspace: Workspace::new(),
            explorer: Explorer::default(),
            preferences,
            editor: Editor::default(),
            extensions_ui: ExtensionsUi::default(),
            extension_input: Default::default(),
            extension_widgets: Default::default(),
            keymap: Default::default(),
            messages: Vec::new(),
            drawer: Drawer::default(),
            palette_asked: Default::default(),
            file_picks: Vec::new(),
            saves_ready: Vec::new(),
            retired_previews: Vec::new(),
            published: BTreeMap::new(),
            edits: Vec::new(),
            jumps: Vec::new(),
            actions: Vec::new(),
            recent_asked: Vec::new(),
        }
    }

    fn say(&mut self, text: impl Into<String>, failed: bool) {
        self.messages.push(Message { text: text.into(), failed });
    }

    pub(crate) fn show_toast(&mut self, text: impl Into<String>) {
        self.say(text, false);
    }

    pub(crate) fn show_success(&mut self, text: impl Into<String>) {
        self.say(text, false);
    }

    pub(crate) fn show_error(&mut self, text: impl Into<String>) {
        self.say(text, true);
    }

    pub(crate) fn report_failure(
        &mut self,
        _source: &str,
        _label: &str,
        title: impl Into<String>,
        detail: impl Into<String>,
    ) {
        let (title, detail) = (title.into(), detail.into());
        self.say(format!("{title}: {detail}"), true);
    }

    pub(crate) fn report_extension_failure(
        &mut self,
        id: &str,
        title: impl Into<String>,
        detail: impl Into<String>,
    ) {
        let (title, detail) = (title.into(), detail.into());
        self.say(format!("{id}: {title}: {detail}"), true);
    }

    pub(crate) fn notify(&mut self, raise: Raise) {
        let failed = raise.severity == crate::domain::notification_center::Severity::Error;
        self.say(format!("{}: {}", raise.source, raise.title), failed);
    }

    /// The window has no notification center yet: actions cannot be offered.
    pub(crate) fn notify_owned(
        &mut self,
        raise: Raise,
        _handlers: Vec<(String, Handler)>,
        _dismissed: Option<Handler>,
    ) {
        self.notify(raise);
    }

    /// The window has no notification center yet, so the actions are dropped.
    pub(crate) fn notify_with(&mut self, raise: Raise, _handlers: Vec<(String, Handler)>) {
        self.notify(raise);
    }

    pub(crate) fn withdraw_notification(&mut self, _owner: &str, _key: &str) {}

    pub(crate) fn withdraw_owner(&mut self, owner: &str) {
        self.published.remove(owner);
    }

    pub(crate) fn apply(&mut self, action: Action) {
        self.actions.push(action);
    }

    /// Returns whether the language of any open document changed.
    pub(crate) fn refresh_language_rules(&mut self) -> bool {
        use crate::domain::language::{LanguageRules, Registry, PATH_CASE_INSENSITIVE};
        use crate::features::settings::rules::FileAssociation;
        let user: Vec<_> = self
            .preferences
            .values()
            .file_associations
            .iter()
            .map(FileAssociation::spec)
            .collect();
        let registry = Registry::builtin();
        let (rules, _) = LanguageRules::compile(
            &registry,
            PATH_CASE_INSENSITIVE,
            self.explorer.model.roots(),
            &user,
            &[],
        );
        self.workspace.set_language_rules(registry, std::sync::Arc::new(rules))
    }
}
