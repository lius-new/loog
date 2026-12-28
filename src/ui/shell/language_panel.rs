//! The language services panel: the services that are installed and how each is
//! doing, to restart, stop or start, and those the registry offers for the
//! files that are open.

use super::controls::{link, styled_face};
use super::highlighting::tag;
use super::*;
use crate::features::language_services_menu::{build, Input, Menu, State};
use crate::features::localization::{tr, tr_with};
use crate::ui::kit::text_top;
use loog_ui::display::{badge, Badge};
use loog_ui::forms::{ButtonStyle, Size, Variant};

const WIDTH: f32 = 560.0;
const PAD: f32 = 14.0;
const HEADER: f32 = 28.0;
const ROW: f32 = 32.0;
const NOTE: f32 = 24.0;
const FOOT: f32 = 28.0;
const BUTTON: f32 = 24.0;
const RESTART: f32 = 76.0;
const SWITCH: f32 = 64.0;
const SIZE: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ServiceHit {
    Restart(usize),
    Switch(usize),
    Install(usize),
    Extensions,
}

fn state_ink(state: State) -> Color {
    match state {
        State::Ready => c().git.added,
        State::Working => c().accent,
        State::Failed => c().error,
        State::Starting => c().warning,
        State::Idle | State::Stopped => c().text_faint,
    }
}

/// The short mark of a language: the one Loog knows it by, else from its name.
fn mark(language: &str) -> String {
    crate::domain::language::Registry::builtin()
        .languages()
        .iter()
        .find(|known| &*known.name == language)
        .map(|known| known.badge.to_string())
        .unwrap_or_else(|| crate::features::highlight_menu::badge_text(language, &[]))
}

/// A bordered button; one that cannot be pressed is dim and takes no press.
fn action(shell: &mut Shell, canvas: &mut Canvas<'_>, r: Rect, label: &str, hit: Option<ServiceHit>) {
    let style = ButtonStyle { variant: Variant::Outline, size: Size::Xs, disabled: hit.is_none(), ..Default::default() };
    styled_face(canvas, &mut shell.controls.ui, r, label, style);
    if let Some(hit) = hit {
        shell.hits.push(r, Hit::Services(hit));
    }
}

fn language_mark(shell: &mut Shell, canvas: &mut Canvas<'_>, x: f32, y: f32, language: &str) {
    let at = Rect::new(x, y + (ROW - 18.0) / 2.0, 38.0, 18.0);
    let style = Badge { most: Some(at.w), ..tag(language) };
    badge(canvas, &mut shell.controls.ui, loog_ui::kit::place_id(at, 24), at.x, at.y, &mark(language), style);
}

impl Shell {
    pub(super) fn open_language_panel(&mut self) {
        self.popup = None;
        self.palette = None;
        self.highlighting = None;
        self.language_panel = true;
        if let Some(services) = &self.language.services {
            services.refresh_registry(false);
        }
    }

    fn service_menu(&self) -> Menu {
        let mut open: Vec<(String, usize)> = Vec::new();
        for document in self.workspace.core.documents.values().filter(|d| d.is_text()) {
            let name = document.meta.lang.name();
            match open.iter_mut().find(|(known, _)| known == name) {
                Some((_, count)) => *count += 1,
                None => open.push((name.to_owned(), 1)),
            }
        }
        let active = self.workspace.active_meta().map(|meta| meta.lang.name().to_owned());
        let candidates = self.language.services.as_ref().and_then(|services| services.service_candidates());
        build(Input {
            services: &self.language_services(),
            active_language: active.as_deref(),
            open_languages: &open,
            candidates: candidates.as_deref().unwrap_or_default(),
        })
    }

    pub(super) fn service_hit(&mut self, hit: ServiceHit) {
        let menu = self.service_menu();
        if hit == ServiceHit::Extensions {
            self.language_panel = false;
            self.run(Command::Do(Action::OpenExtensions));
            return;
        }
        let Some(services) = &self.language.services else { return };
        match hit {
            ServiceHit::Restart(at) => {
                if let Some(row) = menu.installed.get(at) {
                    services.restart(&row.extension);
                }
            }
            ServiceHit::Switch(at) => {
                if let Some(row) = menu.installed.get(at) {
                    if row.state.is_on() {
                        services.set_enabled(&row.extension, false);
                    } else {
                        services.turn_on(&row.extension);
                    }
                }
            }
            ServiceHit::Install(at) => {
                if let Some(offer) = menu.recommended.get(at) {
                    services.install(&offer.extension);
                }
            }
            ServiceHit::Extensions => {}
        }
    }

    pub(super) fn draw_language_panel(&mut self, canvas: &mut Canvas<'_>) {
        let open = self.language_panel;
        let menu = self.service_menu();
        let installed = if menu.installed.is_empty() { NOTE } else { menu.installed.len() as f32 * ROW };
        let mut height = 1.0 + HEADER + installed + 4.0 + 1.0 + FOOT;
        if !menu.recommended.is_empty() {
            height += 1.0 + HEADER + menu.recommended.len() as f32 * ROW + 4.0;
        }
        let width = WIDTH.min(self.window.0 - 24.0);
        let top = (self.window.1 * 0.13).max(36.0).min((self.window.1 - height - 12.0).max(0.0));
        let card = Rect::new((self.window.0 - width) * 0.5, top, width, height);

        self.draw_modal(canvas, "language-services", card, false, open, |this, canvas| {
            this.hits.push(card, Hit::Panel);
            let left = card.x + PAD;
            let right = card.x + card.w - PAD;
            let room = right - left;
            let mut y = card.y + 1.0;
            let header = |canvas: &mut Canvas<'_>, y: f32, text: &str| {
                canvas.text(left, text_top(Rect::new(left, y, room, HEADER), 11.0), 11.0, c().text_faint, text);
            };
            let rule = |canvas: &mut Canvas<'_>, y: f32| loog_ui::display::rule(canvas, Rect::new(card.x + 1.0, y, card.w - 2.0, 1.0), c().border);

            header(canvas, y, &tr_with("INSTALLED · {count}", &[("count", &menu.installed.len().to_string())]));
            y += HEADER;
            if menu.installed.is_empty() {
                canvas.text(left, y + 4.0, SIZE, c().text_dim, tr("No language service is installed."));
                y += NOTE;
            }
            for (at, row) in menu.installed.iter().enumerate() {
                let line = Rect::new(left, y, room, ROW);
                language_mark(this, canvas, left, y, &row.language);
                let switch = Rect::new(right - SWITCH, y + (ROW - BUTTON) / 2.0, SWITCH, BUTTON);
                let restart = Rect::new(switch.x - 6.0 - RESTART, switch.y, RESTART, BUTTON);
                let name = left + 48.0;
                // The note, such as why it failed, else how it is doing.
                let note = if row.note.is_empty() { tr(row.state.label()).to_owned() } else { row.note.clone() };
                let noted = canvas.text_width(11.0, &note).min((restart.x - 12.0 - name - 120.0).max(0.0));
                let from = restart.x - 12.0 - noted;
                canvas.text_fit(name, text_top(line, SIZE), (from - 8.0 - name).max(0.0), SIZE, c().text_soft, &row.name);
                canvas.text_fit(from, text_top(line, 11.0), noted + 1.0, 11.0, state_ink(row.state), &note);
                let can_restart = !matches!(row.state, State::Starting | State::Stopped);
                action(this, canvas, restart, tr("Restart"), can_restart.then_some(ServiceHit::Restart(at)));
                let label = if row.state.is_on() { tr("Stop") } else { tr("Start") };
                let can_switch = row.state != State::Starting;
                action(this, canvas, switch, label, can_switch.then_some(ServiceHit::Switch(at)));
                y += ROW;
            }
            y += 4.0;

            if !menu.recommended.is_empty() {
                rule(canvas, y);
                y += 1.0;
                header(canvas, y, &tr_with("RECOMMENDED · {count}", &[("count", &menu.recommended.len().to_string())]));
                y += HEADER;
                for (at, offer) in menu.recommended.iter().enumerate() {
                    let line = Rect::new(left, y, room, ROW);
                    language_mark(this, canvas, left, y, &offer.language);
                    let install = Rect::new(right - RESTART, y + (ROW - BUTTON) / 2.0, RESTART, BUTTON);
                    let name = left + 48.0;
                    let noted = canvas.text_width(11.0, &offer.note);
                    let from = install.x - 12.0 - noted;
                    canvas.text_fit(name, text_top(line, SIZE), (from - 8.0 - name).max(0.0), SIZE, c().text_soft, &offer.name);
                    canvas.text(from, text_top(line, 11.0), 11.0, c().text_faint, &offer.note);
                    let label = if offer.installing { tr("Installing…") } else { tr("Install") };
                    action(this, canvas, install, label, (!offer.installing).then_some(ServiceHit::Install(at)));
                    y += ROW;
                }
                y += 4.0;
            }

            rule(canvas, y);
            let foot = Rect::new(left, y, room, FOOT);
            canvas.text(left, text_top(foot, 11.0), 11.0, c().text_dim, tr("Esc Close"));
            let words = tr("Open Extensions page");
            let wide = loog_ui::forms::button_width(canvas, words, link());
            let button = Rect::new(right + 8.0 - wide, y + 3.0, wide, FOOT - 6.0);
            styled_face(canvas, &mut this.controls.ui, button, words, link());
            this.hits.push(button, Hit::Services(ServiceHit::Extensions));
        });
    }
}
