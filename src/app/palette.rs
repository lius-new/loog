//! The command palette: opening it, moving through it and running a command.
//!
//! The palette lists every command by name (see `features::palette`), filtered
//! by what is typed into its field. Choosing one closes the palette and then
//! performs the command exactly as its key binding would.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use loog_extension_host::{PaletteActivity, PaletteCommand, PaletteMode, PaletteView};

use crate::app::context::AppContext;
use crate::app::key_actions::{self, KeyEnv};
use crate::app::state::AppState;
use crate::features::localization::{self, tr};
use crate::features::palette::{self, Entry, Hit, Target};
use crate::features::settings::theme_id::ThemeId;
use crate::ui::components::input::InputState;
use crate::ui::components::state_access::StateAccess;
use crate::ui::palette::{Activity, Binding, Command, Frame, Item, Row};

/// Rows (headers included) the list shows at once.
pub const VISIBLE_ROWS: usize = 12;
const RECENT_LIMIT: usize = 8;

/// How an extension's session takes its answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SessionMode {
    /// Rows to filter and choose from.
    #[default]
    Choose,
    /// Free text.
    Text,
    /// Free text that is never shown.
    Secret,
    /// Free text beside rows the extension keeps: nothing is filtered or regrouped here.
    Browse,
}

/// A session an extension has open in the palette. The palette shows what the
/// extension last said and answers with the row or text the user gave; it
/// never interprets either.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub owner: String,
    pub generation: u64,
    pub id: u64,
    pub mode: SessionMode,
    pub tags: Vec<String>,
    pub activity: Activity,
}

/// The entries one extension added to the command list.
#[derive(Clone, Debug)]
pub struct Published {
    pub generation: u64,
    pub entries: Vec<loog_extension_host::PaletteEntry>,
}

/// What the user did that an extension is waiting to hear about.
#[derive(Clone, Debug)]
pub struct Answer {
    pub owner: String,
    pub generation: u64,
    pub event: loog_extension_host::PaletteEvent,
}

#[derive(Clone, Default)]
pub struct PaletteState {
    pub visible: bool,
    pub input: InputState,
    /// Index into the hits for `query`.
    pub selected: usize,
    /// First list row (headers included) in view.
    pub top: usize,
    /// The text `selected` and `top` were chosen under; other text starts over.
    pub query: String,
    /// Whether the terminal had focus when the palette opened.
    pub restore_terminal: bool,
    /// Ids of the commands run most recently, newest first.
    pub recent: Vec<String>,
    pub entries: Arc<Vec<Entry>>,
    /// What the empty field asks for.
    pub placeholder: String,
    /// The session an extension has open, if the palette shows one.
    pub session: Option<Session>,
    /// What extensions added to the command list. Unlike `entries` it outlives one opening.
    pub published: Arc<BTreeMap<String, Published>>,
    /// Sessions that ended without an answer, to be told to their extension.
    pub ended: Vec<Session>,
    /// The row the pointer last moved over, which shows its action mark; keys clear it.
    pub hovered: Option<usize>,
    /// The text the extension of a browsing session was last told, or set itself.
    pub reported: String,
    /// No row is active: a browsing session starts so, and typing a path puts it back,
    /// until the keys, the pointer or the extension choose a row.
    pub inactive: bool,
}

/// What the list draws, top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    Header(String),
    Hit(usize),
}

impl PaletteState {
    /// Whether the open session is a browsing one, whose rows are the extension's to order.
    fn browsing(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.mode == SessionMode::Browse)
    }

    fn hits(&self) -> Vec<Hit> {
        if self.browsing() {
            return (0..self.entries.len())
                .map(|index| Hit {
                    index,
                    positions: Vec::new(),
                })
                .collect();
        }
        palette::search(&self.entries, self.input.text(), &self.recent)
    }

    /// Selection and scroll as they apply to the text now in the field.
    fn view(&self) -> (usize, usize) {
        // What is typed in a browsing session is a path, not a filter: the rows stay put.
        if self.query == self.input.text() || self.browsing() {
            (self.selected, self.top)
        } else {
            (0, 0)
        }
    }

    /// The group a match is listed under. Recently run commands form their own
    /// group, but only while nothing is typed and no extension session is open.
    fn group_of(&self, hit: &Hit) -> String {
        let entry = &self.entries[hit.index];
        let typed = !self.input.text().trim().is_empty();
        if !typed && self.session.is_none() && self.recent.contains(&entry.id) {
            "Recent".to_owned()
        } else {
            entry.category.clone()
        }
    }

    fn lines(&self, hits: &[Hit]) -> Vec<Line> {
        let groups: Vec<String> = hits.iter().map(|hit| self.group_of(hit)).collect();
        // A typed query is named by group too once its matches come from more than one.
        let typed = !self.input.text().trim().is_empty();
        let grouped =
            self.browsing() || !typed || groups.iter().any(|group| Some(group) != groups.first());
        let mut lines = Vec::with_capacity(hits.len() * 2);
        let mut last: Option<&String> = None;
        for (position, group) in groups.iter().enumerate() {
            if grouped && !group.is_empty() && last != Some(group) {
                lines.push(Line::Header(group.clone()));
            }
            last = Some(group);
            lines.push(Line::Hit(position));
        }
        lines
    }

    /// Move the selection `delta` rows, wrapping, and keep it in view.
    pub fn move_selection(&mut self, delta: isize) {
        // The keys have taken over from the pointer.
        if delta != 0 {
            self.hovered = None;
        }
        let hits = self.hits();
        let (mut selected, top) = self.view();
        self.query = self.input.text().to_owned();
        if hits.is_empty() {
            self.selected = 0;
            self.top = 0;
            return;
        }
        let count = hits.len() as isize;
        if delta == 0 && (self.inactive || self.browsing()) {
            // A redraw of rows the person may have scrolled: nothing is brought into view,
            // the position only stays inside the list.
            self.selected = self.selected.min(hits.len() - 1);
            self.top = top.min(self.lines(&hits).len().saturating_sub(VISIBLE_ROWS));
            return;
        }
        if self.inactive {
            // The first step in lands on the first or last row.
            self.inactive = false;
            selected = if delta == 1 { count as usize - 1 } else { 0 };
        }
        // One step wraps around the ends; a page stops at them.
        self.selected = if delta.abs() == 1 {
            (selected as isize + delta).rem_euclid(count) as usize
        } else {
            (selected as isize + delta).clamp(0, count - 1) as usize
        };
        let lines = self.lines(&hits);
        self.top = window(&lines, self.selected, top);
    }

    /// The wheel moves the list under the pointer, `lines` at a time. The active row stays
    /// the one it was, in view or not.
    pub fn scroll_list(&mut self, down: bool) {
        const STEP: usize = 3;
        let hits = self.hits();
        let (selected, top) = self.view();
        let last = self.lines(&hits).len().saturating_sub(VISIBLE_ROWS);
        self.hovered = None;
        self.query = self.input.text().to_owned();
        self.selected = selected;
        self.top = if down {
            (top + STEP).min(last)
        } else {
            top.saturating_sub(STEP)
        };
    }

    pub fn close(&mut self) {
        self.visible = false;
        self.input.clear();
        self.input.masked = false;
        self.selected = 0;
        self.top = 0;
        self.query.clear();
        self.entries = Arc::default();
        self.hovered = None;
        self.inactive = false;
        self.reported.clear();
        // Closing is an answer in itself: the extension is told it was cancelled.
        if let Some(session) = self.session.take() {
            self.ended.push(session);
        }
    }

    /// Whether the open session takes text with no rows beside it.
    fn takes_text(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| matches!(session.mode, SessionMode::Text | SessionMode::Secret))
    }

    /// Select the row of an extension's session with this id and scroll to it, when it is there.
    /// The list moves only as far as needed when `keep_scroll`, else the row lands from the top.
    fn select_row(&mut self, id: Option<&str>, keep_scroll: bool) {
        let Some(id) = id else { return };
        let hits = self.hits();
        let Some(position) = hits.iter().position(
            |hit| matches!(&self.entries[hit.index].target, Target::Choice(meta) if meta.id == id),
        ) else {
            return;
        };
        self.hovered = None;
        self.inactive = false;
        self.query = self.input.text().to_owned();
        self.selected = position;
        let lines = self.lines(&hits);
        // Unless asked to keep it, start from the top so the row lands in view rather
        // than keeping an old scroll.
        self.top = window(&lines, position, if keep_scroll { self.top } else { 0 });
    }

    /// What the user typed into a browsing session since the extension last heard of it.
    fn take_typed(&mut self) -> Option<Answer> {
        let session = self
            .session
            .as_ref()
            .filter(|session| session.mode == SessionMode::Browse)?;
        if self.input.text() == self.reported {
            return None;
        }
        self.reported = self.input.text().to_owned();
        // A path being typed chooses no row; the extension may name one that matches it.
        self.inactive = true;
        Some(Answer {
            owner: session.owner.clone(),
            generation: session.generation,
            event: loog_extension_host::PaletteEvent::Input(loog_extension_host::PaletteInput {
                session: session.id,
                text: self.reported.clone(),
            }),
        })
    }
}

/// First line shown so the selected hit is in view, starting from `top`.
fn window(lines: &[Line], selected: usize, top: usize) -> usize {
    let at = lines
        .iter()
        .position(|line| *line == Line::Hit(selected))
        .unwrap_or(0);
    // Keep the group header above the first row of a group in view too.
    let at_top = if at > 0 && matches!(lines[at - 1], Line::Header(_)) {
        at - 1
    } else {
        at
    };
    let top = top.min(lines.len().saturating_sub(VISIBLE_ROWS));
    if at_top < top {
        at_top
    } else if at >= top + VISIBLE_ROWS {
        at + 1 - VISIBLE_ROWS
    } else {
        top
    }
}

fn read<R: Default>(state: &AppContext, f: impl FnOnce(&AppState) -> R) -> R {
    let mut out = R::default();
    state.try_update(|app| {
        out = f(app);
        false
    });
    out
}

pub fn is_open(env: &KeyEnv) -> bool {
    read(&env.state, |app| app.palette.visible)
}

/// The highlighted theme is only a rendering override until it is confirmed.
pub(crate) fn display_theme(app: &AppState) -> ThemeId {
    let palette = &app.palette;
    if palette.visible
        && palette
            .entries
            .first()
            .is_some_and(|entry| matches!(entry.target, Target::Theme(_)))
        && let Some(hit) = palette.hits().get(palette.view().0)
        && let Target::Theme(id) = palette.entries[hit.index].target
    {
        return id;
    }
    app.preferences.values().theme
}

/// Show the palette, with the catalog as it is right now.
pub fn open(state: &AppContext) {
    let extension_commands = state
        .services()
        .and_then(|runtime| runtime.extensions())
        .map(|host| host.commands())
        .unwrap_or_default();
    let retained = state
        .services()
        .and_then(|runtime| runtime.extensions())
        .map(|host| host.retained_rows())
        .unwrap_or_default();
    let language = state.get().workspace.active_document().and_then(|file| {
        state
            .get()
            .workspace
            .documents
            .get(&file)
            .map(|document| document.meta.lang.definition().name.to_string())
    });
    let runnables = state
        .services()
        .and_then(|runtime| runtime.extensions())
        .map(|host| host.runnable_rows(language.as_deref()))
        .unwrap_or_default();
    // The "Open as" command is listed only for a file that has another form to open in, and
    // named after it.
    let source = state
        .get()
        .workspace
        .active()
        .and_then(|view| super::file_preview::choice(state, view));
    state.update(move |app| {
        app.close_overlays_for_palette();
        let restore_terminal = app.terminal.ui.terminal_focused;
        let palette = &mut app.palette;
        palette.close();
        let mut published = published_entries(&palette.published);
        published.extend(retained_entries(&retained, &palette.published));
        published.extend(runnable_entries(&runnables));
        let mut entries = palette::catalog_with(&extension_commands, published);
        let source_id = crate::features::keys::actions::Action::ToggleSource.name();
        match source {
            None => entries.retain(|entry| entry.id != source_id),
            Some(choice) => {
                if let Some(entry) = entries.iter_mut().find(|entry| entry.id == source_id) {
                    entry.title = choice.title;
                }
            }
        }
        palette.entries = Arc::new(entries);
        palette.placeholder = tr("Search commands").to_owned();
        palette.restore_terminal = restore_terminal;
        palette.visible = true;
    });
}

/// The rows kept for extensions that are not running. An extension that is publishing rows of
/// its own is running, and its rows are the ones shown.
fn retained_entries(
    retained: &[(String, Vec<loog_extension_host::PaletteEntry>)],
    published: &BTreeMap<String, Published>,
) -> Vec<Entry> {
    retained
        .iter()
        .filter(|(owner, _)| !published.contains_key(owner))
        .flat_map(|(owner, entries)| {
            entries.iter().map(move |entry| Entry {
                id: format!("{owner}:{}", entry.id),
                title: entry.title.clone(),
                category: entry.category.clone(),
                description: entry.detail.clone().unwrap_or_default(),
                target: Target::RetainedEntry {
                    owner: owner.clone(),
                    id: entry.id.clone(),
                },
            })
        })
        .collect()
}

/// The rows extensions added to the command list, in owner order.
fn published_entries(published: &BTreeMap<String, Published>) -> Vec<Entry> {
    published
        .iter()
        .flat_map(|(owner, published)| {
            published.entries.iter().map(move |entry| Entry {
                id: format!("{owner}:{}", entry.id),
                title: entry.title.clone(),
                category: entry.category.clone(),
                description: entry.detail.clone().unwrap_or_default(),
                target: Target::ExtensionEntry {
                    owner: owner.clone(),
                    generation: published.generation,
                    id: entry.id.clone(),
                },
            })
        })
        .collect()
}

/// The rows of a session's choices.
fn choice_entries(view: &PaletteView) -> Vec<Entry> {
    view.choices
        .iter()
        .map(|choice| Entry {
            id: choice.id.clone(),
            title: choice.title.clone(),
            category: choice.group.clone().unwrap_or_default(),
            description: choice.detail.clone().unwrap_or_default(),
            target: Target::Choice(Box::new(palette::ChoiceMeta {
                id: choice.id.clone(),
                trailing: choice.trailing.clone(),
                depth: choice.depth,
                expanded: choice.expanded,
                icon: choice.icon.map(|icon| match icon {
                    loog_extension_host::PaletteIcon::Folder => palette::RowIcon::Folder,
                    loog_extension_host::PaletteIcon::File => palette::RowIcon::File,
                }),
                action: choice.action.clone(),
                dim: choice.dim,
            })),
        })
        .collect()
}

fn session_of(owner: &str, generation: u64, id: u64, view: &PaletteView) -> Session {
    Session {
        owner: owner.to_owned(),
        generation,
        id,
        mode: match view.mode {
            PaletteMode::Choose => SessionMode::Choose,
            PaletteMode::Text => SessionMode::Text,
            PaletteMode::Secret => SessionMode::Secret,
            PaletteMode::Browse => SessionMode::Browse,
        },
        tags: view.tags.clone(),
        activity: match view.activity {
            PaletteActivity::Idle => Activity::Idle,
            PaletteActivity::Busy => Activity::Busy,
            PaletteActivity::Failed => Activity::Failed,
        },
    }
}

/// Apply what an extension asked of the palette, in order. Returns the file
/// dialogs it asked for, which only the caller can show.
pub fn apply_commands(
    app: &mut AppState,
    owner: &str,
    generation: u64,
    commands: Vec<PaletteCommand>,
) -> Vec<(u64, String)> {
    let mut dialogs = Vec::new();
    for command in commands {
        match command {
            PaletteCommand::Entries(entries) => {
                let published = Arc::make_mut(&mut app.palette.published);
                if entries.is_empty() {
                    published.remove(owner);
                } else {
                    published.insert(
                        owner.to_owned(),
                        Published {
                            generation,
                            entries,
                        },
                    );
                }
            }
            // Kept for later by the extension service, which knows the package's version; a
            // request to keep rows never reaches the palette.
            PaletteCommand::Retain(_) => {}
            PaletteCommand::Open { session, view } => {
                app.close_overlays_for_palette();
                let restore_terminal = app.terminal.ui.terminal_focused;
                let palette = &mut app.palette;
                palette.restore_terminal = restore_terminal;
                palette.session = Some(session_of(owner, generation, session, &view));
                palette.input.masked = view.mode == PaletteMode::Secret;
                palette.entries = Arc::new(choice_entries(&view));
                palette.placeholder = view.placeholder;
                // The extension put this text there itself: it is not typing to report.
                if let Some(text) = view.text {
                    palette.input.set_text(text.clone());
                    palette.reported = text;
                }
                palette.visible = true;
                // A browsing session starts with no row active unless the extension names one.
                palette.inactive = view.mode == PaletteMode::Browse;
                palette.select_row(view.selected.as_deref(), false);
            }
            PaletteCommand::Update { session, view } => {
                let palette = &mut app.palette;
                let current = palette.session.as_ref().is_some_and(|open| {
                    open.owner == owner && open.generation == generation && open.id == session
                });
                if !current {
                    continue;
                }
                let next = session_of(owner, generation, session, &view);
                // A new step, or a different way of answering, starts a fresh field.
                if palette
                    .session
                    .as_ref()
                    .is_some_and(|open| open.mode != next.mode || open.tags != next.tags)
                {
                    palette.input.clear();
                    palette.input.masked = next.mode == SessionMode::Secret;
                }
                let was_browsing = palette.browsing();
                palette.session = Some(next);
                // Entering a browsing step starts with no row active; other steps always have one.
                if !palette.browsing() {
                    palette.inactive = false;
                } else if !was_browsing {
                    palette.inactive = true;
                }
                palette.entries = Arc::new(choice_entries(&view));
                palette.placeholder = view.placeholder;
                if let Some(text) = view.text {
                    palette.input.set_text(text.clone());
                    palette.reported = text;
                }
                palette.move_selection(0);
                palette.select_row(view.selected.as_deref(), true);
            }
            PaletteCommand::Close { session } => {
                let palette = &mut app.palette;
                let current = palette.session.as_ref().is_some_and(|open| {
                    open.owner == owner && open.generation == generation && open.id == session
                });
                if current {
                    // The extension ended it: there is nobody left to tell.
                    palette.session = None;
                    palette.close();
                }
            }
            PaletteCommand::PickFile { request, title } => dialogs.push((request, title)),
        }
    }
    dialogs
}

/// The answers waiting for extensions: sessions that were closed or replaced.
pub fn take_answers(app: &mut AppState) -> Vec<Answer> {
    std::mem::take(&mut app.palette.ended)
        .into_iter()
        .map(|session| Answer {
            owner: session.owner,
            generation: session.generation,
            event: loog_extension_host::PaletteEvent::Cancelled(session.id),
        })
        .collect()
}

/// Tell a browsing session what has been typed into the field since it last heard.
/// Typing changes the field through the input, which cannot call out, so this runs
/// each time the palette is drawn, which the typing causes.
fn tell_typing(state: &AppContext) {
    let mut answer = None;
    state.try_update(|app| {
        answer = app.palette.take_typed();
        false
    });
    send(state, answer.into_iter().collect());
}

/// Tell extensions about sessions that ended since the last time.
pub fn flush_ended(state: &AppContext) {
    let mut answers = Vec::new();
    state.try_update(|app| {
        answers = take_answers(app);
        false
    });
    send(state, answers);
}

/// Hand `answers` to the extensions they are for.
fn send(state: &AppContext, answers: Vec<Answer>) {
    if answers.is_empty() {
        return;
    }
    let Some(host) = state.services().and_then(|runtime| runtime.extensions()) else {
        return;
    };
    for answer in answers {
        host.palette_event(&answer.owner, answer.generation, answer.event);
    }
}

/// The built-in and extension themes that can be chosen now.
fn theme_entries(current: ThemeId) -> Vec<Entry> {
    ThemeId::all()
        .map(|id| {
            let theme = id.theme();
            Entry {
                id: format!("theme:{}", theme.id),
                title: theme.name.to_owned(),
                category: tr("Theme").to_owned(),
                description: if id == current {
                    tr("Current theme").to_owned()
                } else {
                    theme.id.to_owned()
                },
                target: Target::Theme(id),
            }
        })
        .collect()
}

/// Show the palette listing the themes instead of the commands, with the
/// current theme selected.
pub fn open_themes(state: &AppContext) {
    state.update(|app| {
        app.close_overlays_for_palette();
        let restore_terminal = app.terminal.ui.terminal_focused;
        let current = app.preferences.values().theme;
        let selected = ThemeId::all().position(|id| id == current).unwrap_or(0);
        let palette = &mut app.palette;
        palette.close();
        palette.entries = Arc::new(theme_entries(current));
        palette.placeholder = tr("Search themes").to_owned();
        palette.restore_terminal = restore_terminal;
        palette.visible = true;
        palette.selected = selected;
        palette.move_selection(0);
    });
}

/// The application's own text and every display language a package offers.
fn language_entries(current: Option<&str>) -> Vec<Entry> {
    let chosen = |tag: &str| current.is_some_and(|c| c.eq_ignore_ascii_case(tag));
    let current_note = tr("Current language").to_owned();
    let mut entries = vec![Entry {
        id: "language:".to_owned(),
        title: "English".to_owned(),
        category: tr("Language").to_owned(),
        description: if current.is_none() {
            current_note.clone()
        } else {
            tr("Default").to_owned()
        },
        target: Target::Language(None),
    }];
    entries.extend(
        localization::available()
            .into_iter()
            .map(|(tag, label)| Entry {
                id: format!("language:{tag}"),
                description: if chosen(&tag) {
                    current_note.clone()
                } else {
                    tag.clone()
                },
                title: label,
                category: tr("Language").to_owned(),
                target: Target::Language(Some(tag)),
            }),
    );
    entries
}

/// Show the palette listing the display languages, with the current one selected.
pub fn open_languages(state: &AppContext) {
    state.update(|app| {
        app.close_overlays_for_palette();
        let restore_terminal = app.terminal.ui.terminal_focused;
        let current = app.preferences.values().ui_language.clone();
        let entries = language_entries(current.as_deref());
        let selected = entries
            .iter()
            .position(|entry| {
                matches!(&entry.target, Target::Language(tag)
                    if tag.as_deref().map(str::to_ascii_lowercase)
                        == current.as_deref().map(str::to_ascii_lowercase))
            })
            .unwrap_or(0);
        let palette = &mut app.palette;
        palette.close();
        palette.entries = Arc::new(entries);
        palette.placeholder = tr("Search display languages").to_owned();
        palette.restore_terminal = restore_terminal;
        palette.visible = true;
        palette.selected = selected;
        palette.move_selection(0);
    });
}

/// Replace the field's text with the selected command's name. In a browsing session
/// the extension decides what the row completes to, so it is asked.
pub fn complete(state: &AppContext) -> bool {
    let mut answer = None;
    state.update(|app| {
        let hits = app.palette.hits();
        let (selected, _) = app.palette.view();
        if app.palette.browsing() {
            let active = (!app.palette.inactive)
                .then(|| hits.get(selected))
                .flatten();
            answer = browse_answer(
                app,
                active,
                loog_extension_host::PaletteTrigger::Enter,
                true,
            );
        } else if let Some(hit) = hits.get(selected) {
            let title = app.palette.entries[hit.index].title.clone();
            app.palette.input.set_text(title);
        }
    });
    send(state, answer.into_iter().collect());
    true
}

/// What a browsing session is told when the user answers with `hit` selected, or with
/// no row at all. `complete` is the Tab key rather than an answer.
fn browse_answer(
    app: &AppState,
    hit: Option<&Hit>,
    trigger: loog_extension_host::PaletteTrigger,
    complete: bool,
) -> Option<Answer> {
    let session = app.palette.session.as_ref()?;
    let choice = hit.and_then(|hit| match &app.palette.entries[hit.index].target {
        Target::Choice(meta) => Some(meta.id.clone()),
        _ => None,
    });
    if complete && choice.is_none() {
        return None;
    }
    let accepted = loog_extension_host::PaletteAccepted {
        session: session.id,
        choice,
        text: app.palette.input.text().to_owned(),
        trigger,
    };
    Some(Answer {
        owner: session.owner.clone(),
        generation: session.generation,
        event: if complete {
            loog_extension_host::PaletteEvent::Complete(accepted)
        } else {
            loog_extension_host::PaletteEvent::Accepted(accepted)
        },
    })
}

/// Run the selected command.
pub fn confirm(env: &KeyEnv) -> bool {
    // With no row active Enter answers with the field alone.
    let position = read(&env.state, |app| {
        if app.palette.inactive {
            usize::MAX
        } else {
            app.palette.view().0
        }
    });
    run(env, position)
}

/// Close the palette, then run the command at `position` in the hits.
pub fn run(env: &KeyEnv, position: usize) -> bool {
    run_with(env, position, loog_extension_host::PaletteTrigger::Enter)
}

/// [`run`], told how the user chose: by Enter, by a click on the row or on its action mark.
pub fn run_with(
    env: &KeyEnv,
    position: usize,
    trigger: loog_extension_host::PaletteTrigger,
) -> bool {
    // An open session takes the answer; the palette stays up until the extension
    // says what comes next.
    let mut session: Option<Option<Answer>> = None;
    env.state
        .update(|app| session = session_answer(app, position, trigger));
    if let Some(answer) = session {
        send(&env.state, answer.into_iter().collect());
        return true;
    }
    let mut chosen: Option<Target> = None;
    env.state.update(|app| chosen = take_chosen(app, position));
    if let Some(target) = chosen {
        run_target(env, target);
    }
    true
}

/// What an open session answers to a choice: `None` when no session is open,
/// `Some(None)` when it is open but the choice means nothing to it.
fn session_answer(
    app: &mut AppState,
    position: usize,
    trigger: loog_extension_host::PaletteTrigger,
) -> Option<Option<Answer>> {
    let session = app.palette.session.clone()?;
    let text = app.palette.input.text().to_owned();
    if session.mode == SessionMode::Browse {
        let hits = app.palette.hits();
        return Some(browse_answer(app, hits.get(position), trigger, false));
    }
    let choice = if session.mode == SessionMode::Choose {
        let hits = app.palette.hits();
        let Some(hit) = hits.get(position) else {
            return Some(None);
        };
        match &app.palette.entries[hit.index].target {
            Target::Choice(meta) => Some(meta.id.clone()),
            _ => return Some(None),
        }
    } else {
        None
    };
    if session.mode == SessionMode::Secret {
        app.palette.input.clear();
    }
    Some(Some(Answer {
        owner: session.owner,
        generation: session.generation,
        event: loog_extension_host::PaletteEvent::Accepted(loog_extension_host::PaletteAccepted {
            session: session.id,
            choice,
            text,
            trigger,
        }),
    }))
}

/// Remembers the entry at `position` as recent and closes the palette.
fn take_chosen(app: &mut AppState, position: usize) -> Option<Target> {
    let hits = app.palette.hits();
    let entry = &app.palette.entries[hits.get(position)?.index];
    let chosen = (entry.id.clone(), entry.target.clone());
    // Themes and languages are lists of their own, not commands to come back to.
    if !matches!(entry.target, Target::Theme(_) | Target::Language(_)) {
        let recent = &mut app.palette.recent;
        recent.retain(|id| *id != entry.id);
        recent.insert(0, entry.id.clone());
        recent.truncate(RECENT_LIMIT);
    }
    app.palette.close();
    Some(chosen.1)
}

fn run_target(env: &KeyEnv, target: Target) {
    match target {
        Target::Action(action) => {
            key_actions::perform(env, action);
        }
        Target::Theme(id) => env
            .state
            .update(move |app| app.preferences.values_mut().theme = id),
        Target::Language(tag) => env
            .state
            .update(move |app| crate::app::display_language::set(app, tag)),
        Target::ExtensionEntry {
            owner,
            generation,
            id,
        } => send(
            &env.state,
            vec![Answer {
                owner,
                generation,
                event: loog_extension_host::PaletteEvent::Entry(id),
            }],
        ),
        // The extension is not running: starting it and handing it the id is the host's job.
        Target::RetainedEntry { owner, id } => match env
            .state
            .services()
            .and_then(|runtime| runtime.extensions())
        {
            Some(host) => host.choose_retained_entry(&env.state, &owner, &id),
            None => env
                .state
                .update(|app| app.show_error("Extensions are not available")),
        },
        Target::Runnable {
            owner,
            generation,
            set,
            id,
        } => match env
            .state
            .services()
            .and_then(|runtime| runtime.extensions())
        {
            Some(host) => host.run_runnable(&env.state, &owner, generation, &set, &id),
            None => env
                .state
                .update(|app| app.show_error("Extensions are not available")),
        },
        // A choice only means something to the session it belongs to.
        Target::Choice(_) => {}
        Target::Extension(id) => match env
            .state
            .services()
            .and_then(|runtime| runtime.extensions())
        {
            Some(host) => host.run_command(&env.state, &id),
            None => env
                .state
                .update(|app| app.show_error("Extensions are not available")),
        },
    }
}

/// `Ctrl+Shift+P` as the chips `Ctrl`, `Shift`, `P`.
fn key_chips(label: &str) -> Vec<String> {
    let mut chips = Vec::new();
    let mut parts = label.split('+').peekable();
    while let Some(part) = parts.next() {
        if part.is_empty() {
            // "Ctrl++" splits as "Ctrl", "", "": the key is the plus itself.
            if parts.peek().is_some_and(|next| next.is_empty()) {
                parts.next();
            }
            chips.push("+".to_owned());
        } else {
            chips.push(part.to_owned());
        }
    }
    chips
}

fn item_row(
    palette: &PaletteState,
    keymap: &crate::features::keys::rules::Keymap,
    focus: &crate::app::keymap_context::Focus,
    position: usize,
    hit: &Hit,
    selected: bool,
) -> Item {
    let entry = &palette.entries[hit.index];
    let keys = match &entry.target {
        Target::Action(action) => keymap
            .shortcut_for(*action, &focus.env())
            .or_else(|| keymap.any_shortcut(*action))
            .map(|keys| {
                key_chips(&crate::features::keys::chord::Keystroke::sequence_label(
                    keys,
                ))
            })
            .unwrap_or_default(),
        Target::Extension(_)
        | Target::Theme(_)
        | Target::Language(_)
        | Target::ExtensionEntry { .. }
        | Target::RetainedEntry { .. }
        | Target::Runnable { .. }
        | Target::Choice(_) => Vec::new(),
    };
    let meta = match &entry.target {
        Target::Choice(meta) => Some(meta),
        _ => None,
    };
    Item {
        index: position,
        title: entry.title.clone(),
        category: entry.category.clone(),
        description: entry.description.clone(),
        keys,
        positions: hit.positions.clone(),
        selected,
        extension: matches!(
            entry.target,
            Target::Extension(_)
                | Target::ExtensionEntry { .. }
                | Target::RetainedEntry { .. }
                | Target::Runnable { .. }
                | Target::Choice(_)
        ),
        trailing: meta.and_then(|meta| meta.trailing.clone()),
        depth: meta.map_or(0, |meta| meta.depth),
        expanded: meta.and_then(|meta| meta.expanded),
        icon: meta.and_then(|meta| meta.icon),
        action: meta.and_then(|meta| meta.action.clone()),
        dim: meta.is_some_and(|meta| meta.dim),
        hovered: palette.hovered == Some(position),
    }
}

fn frame(app: &AppState) -> Frame {
    let palette = &app.palette;
    let hits = palette.hits();
    let (selected, top) = palette.view();
    let (tags, activity) = palette
        .session
        .as_ref()
        .map(|session| (session.tags.clone(), session.activity.clone()))
        .unwrap_or_default();
    let placeholder = palette.placeholder.clone();
    let input_empty = palette.input.text().is_empty();
    let nothing_to_list =
        palette.session.is_some() && hits.is_empty() && palette.input.text().trim().is_empty();
    if palette.takes_text() || nothing_to_list {
        // The field is the whole answer, or the session has no rows yet: there is
        // nothing to count or list.
        return Frame {
            rows: Vec::new(),
            position: String::new(),
            empty: None,
            placeholder,
            tags,
            activity,
            input_empty,
        };
    }
    if hits.is_empty() {
        return Frame {
            rows: Vec::new(),
            position: "0".to_owned(),
            empty: Some(palette.input.text().trim().to_owned()),
            placeholder,
            tags,
            activity,
            input_empty,
        };
    }
    let lines = palette.lines(&hits);
    let inactive = palette.inactive;
    // The list stays where the keys, the wheel or the extension put it: bringing the active
    // row into view is done when it changes, not on every draw, or the wheel would be undone.
    let top = top.min(lines.len().saturating_sub(VISIBLE_ROWS));
    let keymap = crate::features::keys::active::current();
    // The palette is a dialog, so its keys are those of the editor behind it.
    let focus = crate::app::keymap_context::editor_focus(app);
    let rows = lines
        .iter()
        .skip(top)
        .take(VISIBLE_ROWS)
        .map(|line| match line {
            Line::Header(label) => Row::Header(label.clone()),
            Line::Hit(position) => Row::Item(item_row(
                palette,
                &keymap,
                &focus,
                *position,
                &hits[*position],
                !inactive && *position == selected,
            )),
        })
        .collect();
    Frame {
        rows,
        position: if inactive {
            hits.len().to_string()
        } else {
            format!("{} / {}", selected + 1, hits.len())
        },
        empty: None,
        placeholder,
        tags,
        activity,
        input_empty,
    }
}

/// The palette as the UI sees it. `env` runs a chosen command, so clicking a
/// row does what pressing Enter on it does.
pub fn binding(state: &AppContext, env: KeyEnv) -> Binding {
    let reader = state.clone();
    let writer = state.clone();
    let env = Mutex::new(env);
    Binding::new(
        StateAccess::project(
            state.model(),
            |app| &app.palette.input,
            |app| &mut app.palette.input,
        ),
        move || {
            let frame = read(&reader, frame);
            tell_typing(&reader);
            frame
        },
        move |command| match command {
            Command::Close => {
                writer.update(|app| app.palette.close());
                flush_ended(&writer);
            }
            Command::Scroll(down) => writer.update(|app| app.palette.scroll_list(down)),
            Command::Hover(position) => {
                writer.try_update(|app| {
                    let palette = &mut app.palette;
                    if !palette.visible {
                        return false;
                    }
                    let moved = palette.hovered != Some(position);
                    palette.hovered = Some(position);
                    if palette.view().0 == position && !palette.inactive {
                        return moved;
                    }
                    let (_, top) = palette.view();
                    palette.inactive = false;
                    palette.query = palette.input.text().to_owned();
                    palette.selected = position;
                    palette.top = top;
                    true
                });
            }
            Command::Unhover => {
                writer.try_update(|app| std::mem::take(&mut app.palette.hovered).is_some());
            }
            Command::Run(position) | Command::Action(position) => {
                let env = env
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .clone();
                let trigger = if matches!(command, Command::Action(_)) {
                    loog_extension_host::PaletteTrigger::Action
                } else {
                    loog_extension_host::PaletteTrigger::Click
                };
                run_with(&env, position, trigger);
            }
        },
    )
}

#[cfg(test)]
mod tests;

/// The items extensions offer to run, listed under the extension's name and the item's group.
fn runnable_entries(rows: &[super::extensions::RunnableRow]) -> Vec<Entry> {
    rows.iter()
        .map(|row| {
            let mut category = row.owner_name.clone();
            for name in &row.item.group {
                category.push_str(" › ");
                category.push_str(name);
            }
            Entry {
                id: format!("{}:{}:{}", row.owner, row.set, row.item.id),
                title: row.item.label.clone(),
                category,
                description: row.item.detail.clone().unwrap_or_default(),
                target: Target::Runnable {
                    owner: row.owner.clone(),
                    generation: row.generation,
                    set: row.set.clone(),
                    id: row.item.id.clone(),
                },
            }
        })
        .collect()
}
