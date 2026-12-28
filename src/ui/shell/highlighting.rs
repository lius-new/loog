//! The highlighting panel of the status bar's language: the languages in use,
//! the ones Loog has syntax for, and those the registry offers to install.

use loog_ui::display::opened;
use loog_ui::kit::disclosure_of;
use super::*;
use super::super::kit::{text_top, Field};
use crate::features::localization::tr_with;
use crate::domain::language::Registry;
use crate::features::highlight_menu::{self, Input, Installed, Language, Offer};

const WIDTH: f32 = 560.0;
const PAD: f32 = 14.0;
const HEADER: f32 = 28.0;
const BADGE: f32 = 22.0;
const GAP: f32 = 8.0;
const ROW: f32 = 30.0;
const NOTE: f32 = 24.0;
const MORE: f32 = 34.0;
const FOOT: f32 = 28.0;
const MOST_ROWS: usize = 8;
const SIZE: f32 = 12.0;

#[derive(Clone)]
pub(crate) struct Highlighting {
    /// The filter of the last group.
    pub(super) field: Field,
    more_open: bool,
}

/// The languages Loog has syntax for now.
fn installed() -> Vec<Installed> {
    Registry::builtin()
        .languages()
        .iter()
        .filter(|language| {
            language.name.as_ref() != crate::domain::language::PLAIN_TEXT
                && language.variants.iter().any(|variant| variant.grammar.is_some())
        })
        .map(|language| Installed {
            name: language.name.to_string(),
            display: language.display_name.to_string(),
            badge: language.badge.to_string(),
        })
        .collect()
}

/// The colour of a language's badge, the same every time.
fn tint(key: &str) -> Color {
    let theme = c();
    let colors = [theme.accent, theme.warning, theme.error, Color::rgb(theme.ansi[2]), Color::rgb(theme.ansi[6])];
    colors[key.bytes().map(usize::from).sum::<usize>() % colors.len()]
}

fn badge(canvas: &mut Canvas<'_>, r: Rect, text: &str, key: &str) {
    let color = tint(key);
    canvas.round(r, 4.0, c().surface.mix(color, 0.18));
    let wide = canvas.text_width(SIZE, text);
    canvas.text(r.x + (r.w - wide) * 0.5, text_top(r, SIZE), SIZE, color, text);
}

/// Places badges in rows within `room`, and says how high they are.
fn flow(canvas: &mut Canvas<'_>, languages: &[Language], room: f32) -> (Vec<Rect>, f32) {
    let (mut x, mut y) = (0.0, 0.0);
    let places: Vec<Rect> = languages
        .iter()
        .map(|language| {
            let wide = (canvas.text_width(SIZE, &language.badge) + 16.0).max(42.0);
            if x > 0.0 && x + wide > room {
                (x, y) = (0.0, y + BADGE + GAP);
            }
            let place = Rect::new(x, y, wide, BADGE);
            x += wide + GAP;
            place
        })
        .collect();
    let height = if languages.is_empty() { NOTE } else { y + BADGE + GAP };
    (places, height)
}

impl Shell {
    pub(super) fn open_highlighting(&mut self) {
        self.popup = None;
        self.palette = None;
        self.highlighting = Some(Highlighting { field: Field::default(), more_open: true });
        if let Some(services) = &self.language.services {
            services.refresh_registry(false);
        }
    }

    fn highlight_offers(&self, filter: &str) -> (highlight_menu::Menu, bool) {
        let installed = installed();
        let mut languages = Vec::new();
        let mut files = Vec::new();
        for document in self.workspace.core.documents.values().filter(|d| d.is_text()) {
            let name = document.meta.lang.name().to_owned();
            if !languages.contains(&name) {
                languages.push(name);
            }
            files.push(document.meta.name.clone());
        }
        let candidates = self.language.services.as_ref().and_then(|services| services.language_candidates());
        let ready = candidates.is_some();
        let menu = highlight_menu::build(Input {
            installed: &installed,
            open_languages: &languages,
            open_files: &files,
            candidates: candidates.as_deref().unwrap_or_default(),
            filter,
        });
        (menu, ready)
    }

    pub(super) fn highlight_hit(&mut self, hit: HighlightHit) {
        match hit {
            HighlightHit::ToggleMore => {
                if let Some(panel) = &mut self.highlighting {
                    panel.more_open = !panel.more_open;
                }
            }
            HighlightHit::Install(row) => {
                let filter = self.highlighting.as_ref().map_or_else(String::new, |panel| panel.field.text().to_owned());
                let (menu, _) = self.highlight_offers(&filter);
                let offer = menu.recommended.iter().chain(menu.more.iter().take(MOST_ROWS)).nth(row);
                if let (Some(offer), Some(services)) = (offer, &self.language.services) {
                    services.install(&offer.extension);
                }
            }
            HighlightHit::Extensions => {
                self.highlighting = None;
                self.run(Command::Do(Action::OpenExtensions));
            }
            HighlightHit::Field => {}
        }
    }

    pub(super) fn draw_highlighting(&mut self, canvas: &mut Canvas<'_>) {
        let open = self.highlighting.is_some();
        if open {
            self.highlighting_leaving = self.highlighting.clone();
        }
        let Some(panel) = self.highlighting_leaving.clone() else { return };
        let (menu, ready) = self.highlight_offers(panel.field.text());
        let filtering = !panel.field.edit.text().trim().is_empty();
        let shown = panel.more_open || filtering;
        let width = WIDTH.min(self.window.0 - 24.0);
        let room = width - PAD * 2.0;
        let (active_at, active_high) = flow(canvas, &menu.active, room);
        let (all_at, all_high) = flow(canvas, &menu.all, room);
        let recommended_high = match menu.recommended.len() {
            0 => 0.0,
            count => 1.0 + HEADER + count as f32 * ROW + 4.0,
        };
        let rows = menu.more.len().min(MOST_ROWS);
        // Worked out shut or not, so that it can shut in view.
        let note = if !ready {
            Some(tr("The extension registry is not available yet."))
        } else if menu.more.is_empty() {
            Some(if filtering {
                tr("No language matches that.")
            } else {
                tr("Every language of the registry is installed.")
            })
        } else {
            (menu.more.len() > MOST_ROWS).then(|| tr("More match; keep typing to narrow the list."))
        };
        let listed = rows as f32 * ROW + if note.is_some() { NOTE } else { 0.0 };
        let unfolded = opened(&mut self.controls.ui, loog_ui::core::id("highlight-more"), shown);
        let more_high = MORE + (listed * unfolded).round();
        let height = 1.0 + HEADER + active_high + 1.0 + HEADER + all_high + recommended_high + 1.0 + more_high + FOOT;
        let top = (self.window.1 * 0.13).max(36.0).min((self.window.1 - height - 12.0).max(0.0));
        let card = Rect::new((self.window.0 - width) * 0.5, top, width, height);

        let there = self.draw_modal(canvas, "highlighting", card, false, open, |this, canvas| {
        this.hits.push(card, Hit::Panel);

        let left = card.x + PAD;
        let mut y = card.y + 1.0;
        let header = |canvas: &mut Canvas<'_>, y: f32, text: &str| {
            let r = Rect::new(left, y, room, HEADER);
            canvas.text(left, text_top(r, 11.0), 11.0, c().text_faint, text);
        };
        let rule = |canvas: &mut Canvas<'_>, y: f32| canvas.fill(Rect::new(card.x + 1.0, y, card.w - 2.0, 1.0), c().border);
        // The name of the badge under the pointer goes to the footer.
        let mut named = None;
        for (title, languages, places, high, none) in [
            (
                tr_with("ACTIVE · {count}", &[("count", &menu.active.len().to_string())]),
                &menu.active,
                &active_at,
                active_high,
                tr("No open file has a language with syntax."),
            ),
            (
                tr_with("ALL · {count}", &[("count", &menu.all.len().to_string())]),
                &menu.all,
                &all_at,
                all_high,
                tr("No language has syntax yet."),
            ),
        ] {
            header(canvas, y, &title);
            y += HEADER;
            if languages.is_empty() {
                canvas.text(left, y + 4.0, SIZE, c().text_dim, none);
            }
            for (language, place) in languages.iter().zip(places) {
                let r = Rect::new(left + place.x, y + place.y, place.w, place.h);
                badge(canvas, r, &language.badge, &language.name);
                if this.controls.ui.pointed(loog_ui::kit::place_id(r, 23), &language.display, r) {
                    named = Some(language.display.clone());
                }
            }
            y += high;
            rule(canvas, y);
            y += 1.0;
        }

        let mut installs = 0;
        let mut offer = |shell: &mut Shell, canvas: &mut Canvas<'_>, y: f32, offer: &Offer| {
            let r = Rect::new(left, y, room, ROW);
            badge(canvas, Rect::new(left, y + 4.0, 42.0, BADGE), &offer.badge, &offer.key);
            canvas.text(left + 52.0, text_top(r, SIZE), SIZE, c().text_bright, &offer.name);
            let after = left + 62.0 + canvas.text_width(SIZE, &offer.name);
            canvas.text_fit(after, text_top(r, SIZE), (r.x + r.w - 90.0 - after).max(0.0), SIZE, c().text_dim, &offer.note);
            let text = if offer.installing { tr("Installing…") } else { tr("Install") };
            let wide = canvas.text_width(SIZE, text) + 20.0;
            let button = Rect::new(r.x + r.w - wide, y + 4.0, wide, BADGE);
            if !offer.installing {
                let look = loog_ui::kit::hot(&mut shell.controls.ui, loog_ui::kit::place_id(button, 22), text, button);
                loog_ui::kit::row_fill(canvas, &shell.controls.ui, button, 4.0, look, None);
                shell.hits.push(button, Hit::Highlighting(HighlightHit::Install(installs)));
            }
            let color = if offer.installing { c().text_dim } else { c().accent };
            canvas.text(button.x + 10.0, text_top(button, SIZE), SIZE, color, text);
            installs += 1;
        };
        if !menu.recommended.is_empty() {
            header(canvas, y, &tr_with("RECOMMENDED · {count}", &[("count", &menu.recommended.len().to_string())]));
            y += HEADER;
            for entry in &menu.recommended {
                offer(this, canvas, y, entry);
                y += ROW;
            }
            y += 4.0;
            rule(canvas, y);
            y += 1.0;
        }

        let title = tr_with("MORE · {count}", &[("count", &menu.more_total.to_string())]);
        let toggle = Rect::new(left, y, canvas.text_width(11.0, &title) + 26.0, MORE);
        let turned = Rect::new(left - 2.0, y + MORE * 0.5 - 8.0, 16.0, 16.0);
        let name = loog_ui::core::id("highlight-more-arrow");
        disclosure_of(canvas, &mut this.controls.ui, name, turned, 13.0, c().text_dim, shown);
        canvas.text(left + 18.0, text_top(toggle, 11.0), 11.0, c().text_faint, &title);
        this.hits.push(toggle, Hit::Highlighting(HighlightHit::ToggleMore));
        let field = Rect::new(card.x + card.w - PAD - 168.0, y + 5.0, 168.0, 24.0);
        panel.field.draw(canvas, &mut this.controls.ui, field, tr("Filter"));
        this.hits.push(field, Hit::Highlighting(HighlightHit::Field));
        y += MORE;
        // The list shows as far as it has unfolded, and takes presses only
        // while it is open.
        if unfolded > 0.0 {
            let view = Rect::new(left, y, room, (listed * unfolded).round());
            let taken = this.hits.len();
            let was = this.controls.ui.look_only(!shown);
            canvas.clip(view, |canvas| {
                let mut at = y;
                for entry in menu.more.iter().take(MOST_ROWS) {
                    offer(this, canvas, at, entry);
                    at += ROW;
                }
                if let Some(note) = note {
                    canvas.text(left, at + 4.0, SIZE, c().text_dim, note);
                }
            });
            this.controls.ui.look_only(was);
            if shown {
                this.hits.cut_below(taken, view.y + view.h);
            } else {
                this.hits.truncate(taken);
            }
            y += view.h;
        }

        rule(canvas, y);
        let foot = Rect::new(left, y, room, FOOT);
        let hint = named.unwrap_or_else(|| tr("Esc Close").to_owned());
        canvas.text(left, text_top(foot, 11.0), 11.0, c().text_dim, &hint);
        let link = tr("Open Extensions page");
        let wide = canvas.text_width(11.0, link);
        let button = Rect::new(foot.x + foot.w - wide - 4.0, y + 3.0, wide + 8.0, FOOT - 6.0);
        let look = loog_ui::kit::hot(&mut this.controls.ui, loog_ui::core::id("highlight-extensions"), link, button);
        loog_ui::kit::row_fill(canvas, &this.controls.ui, button, 4.0, look, None);
        canvas.text(button.x + 4.0, text_top(foot, 11.0), 11.0, c().accent, link);
        this.hits.push(button, Hit::Highlighting(HighlightHit::Extensions));
        });
        if !there {
            self.highlighting_leaving = None;
        }
    }
}
