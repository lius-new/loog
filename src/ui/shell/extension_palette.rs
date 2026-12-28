//! The command palette as extensions use it: the lists they open and answer for,
//! and the files they ask to be chosen.

use crate::features::localization::tr;
use super::super::palette::{Choice, Item, Palette, Session};
use super::*;
use crate::app::palette::{Asked, FilePick};
use loog_extension_host::{
    PaletteAccepted, PaletteActivity, PaletteChoice, PaletteCommand, PaletteEvent,
    PaletteFilePicked, PaletteInput, PaletteMode, PaletteTrigger, PaletteView,
};

impl Shell {
    pub(super) fn take_palette_requests(&mut self, asked: Vec<Asked>, picks: Vec<FilePick>) {
        for Asked { owner, generation, command } in asked {
            match command {
                PaletteCommand::Open { session, view } => {
                    // One session at a time: the one this replaces hears that it ended.
                    self.palette = None;
                    self.tell_palette();
                    let mut list = Palette::new(Vec::new(), "");
                    list.session = Some(Session {
                        owner,
                        generation,
                        id: session,
                        mode: view.mode,
                        tags: Vec::new(),
                        note: None,
                        reported: String::new(),
                        inactive: view.mode == PaletteMode::Browse,
                        choices: Vec::new(),
                    });
                    show(&mut list, view);
                    self.open_session = list.session.as_ref().map(Session::identity);
                    self.popup = None;
                    self.prompt = None;
                    self.palette = Some(list);
                }
                PaletteCommand::Update { session, view } => {
                    if let Some(list) = self.session_palette(&owner, generation, session) {
                        show(list, view);
                    }
                }
                PaletteCommand::Close { session } => {
                    if self.session_palette(&owner, generation, session).is_some() {
                        // The extension ended it: there is nobody left to tell.
                        self.palette = None;
                        self.open_session = None;
                    }
                }
                _ => {}
            }
        }
        self.file_picks.extend(picks);
        self.ask_for_file();
    }

    fn session_palette(&mut self, owner: &str, generation: u64, id: u64) -> Option<&mut Palette> {
        self.palette.as_mut().filter(|list| {
            list.session
                .as_ref()
                .is_some_and(|s| s.owner == owner && s.generation == generation && s.id == id)
        })
    }

    fn send_palette(&self, owner: &str, generation: u64, event: PaletteEvent) {
        if let Some(services) = &self.language.services {
            services.palette_event(owner, generation, event);
        }
    }

    /// Tells a session that was closed that it is over, and a browsing one what
    /// has been typed since it last heard.
    pub(super) fn tell_palette(&mut self) {
        let showing = self
            .palette
            .as_ref()
            .and_then(|list| list.session.as_ref())
            .map(Session::identity);
        if self.open_session != showing {
            if let Some((owner, generation, id)) = self.open_session.take() {
                self.send_palette(&owner, generation, PaletteEvent::Cancelled(id));
            }
        }
        let Some(list) = &mut self.palette else { return };
        let Some(session) = &mut list.session else { return };
        if session.mode != PaletteMode::Browse || list.field.text() == session.reported {
            return;
        }
        session.reported = list.field.text().to_owned();
        // A path being typed chooses no row.
        session.inactive = true;
        let input = PaletteInput { session: session.id, text: session.reported.clone() };
        let (owner, generation) = (session.owner.clone(), session.generation);
        self.send_palette(&owner, generation, PaletteEvent::Input(input));
    }

    /// The person answered an open session with the row at `row`, or with no row.
    /// The palette stays until the extension says what comes next.
    pub(super) fn answer_session(&mut self, row: Option<usize>, trigger: PaletteTrigger) {
        let Some(list) = &mut self.palette else { return };
        let choice = row.and_then(|row| list.choice(row)).and_then(|choice| match choice {
            Choice::Picked(id) => Some(id),
            _ => None,
        });
        let text = list.field.text().to_owned();
        let Some(session) = &list.session else { return };
        let choice = match session.mode {
            // A filtered list answers with a row or not at all.
            PaletteMode::Choose if choice.is_none() => return,
            PaletteMode::Choose | PaletteMode::Browse => choice,
            PaletteMode::Text | PaletteMode::Secret => None,
        };
        let accepted = PaletteAccepted { session: session.id, choice, text, trigger };
        let (owner, generation) = (session.owner.clone(), session.generation);
        if session.mode == PaletteMode::Secret {
            list.field.set("");
        }
        self.send_palette(&owner, generation, PaletteEvent::Accepted(accepted));
    }

    /// Tab on a row of a browsing session completes it into the field.
    pub(super) fn complete_session(&mut self) {
        let Some(list) = &self.palette else { return };
        let Some(session) = &list.session else { return };
        if session.mode == PaletteMode::Choose {
            // Elsewhere Tab writes the row's title into the field.
            let title = list.shown.get(list.selected).map(|&i| list.items[i].title.clone());
            if let (Some(title), Some(list)) = (title, &mut self.palette) {
                list.field.set(&title);
                list.filter();
            }
            return;
        }
        if session.mode != PaletteMode::Browse || session.inactive {
            return;
        }
        let Some(Choice::Picked(id)) = list.choice(list.selected) else { return };
        let accepted = PaletteAccepted {
            session: session.id,
            choice: Some(id),
            text: list.field.text().to_owned(),
            trigger: PaletteTrigger::Enter,
        };
        let (owner, generation) = (session.owner.clone(), session.generation);
        self.send_palette(&owner, generation, PaletteEvent::Complete(accepted));
    }

    fn ask_for_file(&mut self) {
        if self.picking.is_some() {
            return;
        }
        let Some(pick) = self.file_picks.pop_front() else { return };
        self.picking = Some(pick);
        self.requests.push(Request::PickPaths {
            tag: EXTENSION_FILE,
            folder: false,
            multiple: false,
            filters: Vec::new(),
        });
    }

    pub(super) fn file_picked(&mut self, path: Option<PathBuf>) {
        if let Some(pick) = self.picking.take() {
            let picked = PaletteFilePicked {
                request: pick.request,
                path: path.map(|path| path.to_string_lossy().into_owned()),
            };
            self.send_palette(&pick.owner, pick.generation, PaletteEvent::File(picked));
        }
        self.ask_for_file();
    }
}

/// Puts a view an extension described into the list of its session.
fn show(list: &mut Palette, view: PaletteView) {
    let Some(session) = &mut list.session else { return };
    let kept = list
        .shown
        .get(list.selected)
        .and_then(|&index| session.choices.get(index))
        .map(|choice| choice.id.clone());
    // A new step, or another way of answering, starts an empty field.
    if session.mode != view.mode || session.tags != view.tags {
        list.field.set("");
        session.reported.clear();
    }
    if view.mode != PaletteMode::Browse {
        session.inactive = false;
    } else if session.mode != PaletteMode::Browse {
        session.inactive = true;
    }
    session.mode = view.mode;
    session.tags = view.tags;
    session.note = view.note.or_else(|| {
        (view.activity == PaletteActivity::Busy).then(|| tr("Working…").to_owned())
    });
    session.choices = grouped(view.choices);
    list.items = session
        .choices
        .iter()
        .map(|choice| Item {
            title: choice.title.clone(),
            detail: choice.detail.clone().unwrap_or_default(),
            shortcut: choice.trailing.clone().unwrap_or_default(),
            choice: Choice::Picked(choice.id.clone()),
        })
        .collect();
    list.placeholder = view.placeholder;
    list.field.masked = view.mode == PaletteMode::Secret;
    // Text the extension put there itself is not typing to report.
    if let Some(text) = view.text {
        list.field.set(&text);
        session.reported = text;
    }
    list.shown = (0..list.items.len()).collect();
    list.selected = 0;
    list.top = 0;
    list.filter();
    let wanted = view.selected.or(kept);
    let session = list.session.as_mut().expect("still the session's list");
    let found = wanted.and_then(|id| {
        list.shown.iter().position(|&index| session.choices[index].id == id)
    });
    if let Some(row) = found {
        session.inactive = false;
        list.selected = row;
        list.top = (row + 1).saturating_sub(draw::PALETTE_ROWS);
    }
}

/// Rows of one group stand together, groups in the order they first appear.
fn grouped(choices: Vec<PaletteChoice>) -> Vec<PaletteChoice> {
    let mut order: Vec<Option<String>> = Vec::new();
    for choice in &choices {
        if !order.contains(&choice.group) {
            order.push(choice.group.clone());
        }
    }
    let mut choices = choices;
    choices.sort_by_key(|choice| order.iter().position(|group| *group == choice.group));
    choices
}
