//! The "Font family" rows of Settings.
//!
//! A font family is an ordered stack, like CSS `font-family`: the first
//! installed font draws the text, and the built-in monospace stack is always
//! appended, so the card ends in a locked row. Fonts come from the list of
//! installed families, each drawn in its own face, and a name that is not
//! installed is marked instead of silently ignored.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::controls::{button_face, theme};
use super::settings_page::{Change, SettingsHit};
use super::*;
use crate::features::localization::{tr, tr_with};
use crate::features::settings::font::{parse_stack, FontSettings};
use crate::features::settings::registry::{self, Custom, Kind};
use crate::infrastructure::settings_filesystem::Settings;
use crate::ui::code::{Code, DEFAULT_FAMILIES};
use crate::ui::icons;
use crate::ui::kit::text_top;
use loog_ui::display::{badge, badge_width, Badge};
use loog_ui::forms::{ButtonStyle, Listing, Variant};
use loog_ui::kit::{hot, place_id};

/// Label and description above the card.
const HEADER: f32 = 56.0;
const ROW: f32 = 34.0;
const TAIL: f32 = 46.0;
const BUTTON: f32 = 22.0;
const STATUS: f32 = 28.0;
const FOOTER: f32 = 14.0;
const FACE_SIZE: u16 = 13;
const SAMPLE: &str = "Aa 0O 1l {}";

/// Whose stack a row edits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FontTarget {
    Editor,
    Terminal,
    Interface,
}

/// What a font row is asked to do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FontAct {
    /// Opens the list of installed fonts.
    Add,
    Up(usize),
    Down(usize),
    Remove(usize),
    Reset,
    /// Makes a row follow the editor's stack, or edit its own.
    Follow,
}

#[derive(Default)]
pub(super) struct Fonts {
    /// The installed families, read when first needed.
    installed: Option<Rc<Vec<String>>>,
    /// The faces that names have been drawn in.
    faces: Rc<RefCell<HashMap<String, Code>>>,
    /// Which rows keep a stack of their own though it is empty, by target.
    pub(super) custom: [bool; 3],
}

impl FontTarget {
    pub(super) fn of(kind: Kind) -> Option<FontTarget> {
        match kind {
            Kind::Custom(Custom::EditorFontFamily) => Some(FontTarget::Editor),
            Kind::Custom(Custom::TerminalFontFamily) => Some(FontTarget::Terminal),
            Kind::Custom(Custom::UiFontFamily) => Some(FontTarget::Interface),
            _ => None,
        }
    }

    fn key(self) -> &'static str {
        match self {
            FontTarget::Editor => "editor_font.family",
            FontTarget::Terminal => "terminal_font.family",
            FontTarget::Interface => "ui_font_family",
        }
    }
}

/// The stack a row shows and whether it can be edited. The terminal and the
/// interface show the editor's, read-only, while they follow the editor.
fn view(settings: &Settings, custom: bool, target: FontTarget) -> (Vec<String>, bool) {
    let editor = parse_stack(&settings.editor_font.family);
    let own = match target {
        FontTarget::Editor => return (editor, true),
        FontTarget::Terminal => parse_stack(&settings.terminal_font.family),
        FontTarget::Interface => parse_stack(&settings.ui_font_family),
    };
    if own.is_empty() && !custom {
        (editor, false)
    } else {
        (own, true)
    }
}

fn card_height(rows: usize, editable: bool) -> f32 {
    rows.max(1) as f32 * ROW + if editable { ROW } else { 0.0 } + TAIL + 2.0
}

pub(super) fn height(settings: &Settings, custom: bool, target: FontTarget) -> f32 {
    let (stack, editable) = view(settings, custom, target);
    let status = if stack.is_empty() { 0.0 } else { STATUS };
    HEADER + card_height(stack.len(), editable) + status + FOOTER
}

/// `text` in the face of the family `name`, on one line of `r`.
fn in_face(faces: &RefCell<HashMap<String, Code>>, canvas: &mut Canvas<'_>, name: &str, text: &str, r: Rect, color: Color) {
    let mut faces = faces.borrow_mut();
    if !faces.contains_key(name) {
        let font = FontSettings { family: name.to_owned(), size: FACE_SIZE, weight: 400, line_height: 160 };
        match Code::new(&font) {
            Ok(code) => {
                faces.insert(name.to_owned(), code);
            }
            Err(_) => return canvas.text_fit(r.x, text_top(r, UI_SIZE), r.w, UI_SIZE, color, text),
        }
    }
    let Some(code) = faces.get_mut(name) else { return };
    code.resize(canvas.scale());
    let line = code.shape(text);
    let baseline = r.y + r.h * 0.5 + f32::from(FACE_SIZE) * 0.36;
    canvas.clip(r, |canvas| canvas.line_glyphs(r.x, baseline, &line, color));
}

impl Shell {
    fn installed_fonts(&mut self) -> Rc<Vec<String>> {
        let fonts = &mut self.pages.settings.fonts;
        fonts
            .installed
            .get_or_insert_with(|| Rc::new(crate::infrastructure::svg_options::font_families()))
            .clone()
    }

    pub(super) fn draw_font_stack(
        &mut self,
        canvas: &mut Canvas<'_>,
        index: usize,
        target: FontTarget,
        note: &str,
        row: Rect,
        targets: &mut Vec<(Rect, SettingsHit)>,
    ) {
        let def = &registry::defs()[index];
        let custom = self.pages.settings.fonts.custom[target as usize];
        let (stack, editable) = view(&self.settings, custom, target);
        let act = |act| SettingsHit::Font(target, act);
        let installed = self.installed_fonts();
        let has = |name: &str| installed.iter().any(|font| font.eq_ignore_ascii_case(name.trim()));
        let faces = self.pages.settings.fonts.faces.clone();

        // Header controls, right to left: the follow switch, then Reset.
        let mut right = row.x + row.w;
        if target != FontTarget::Editor {
            let words = tr("Same as editor font");
            let wide = canvas.text_width(UI_SIZE, words);
            let area = Rect::new(right - 44.0 - wide, row.y + 8.0, 44.0 + wide, 24.0);
            let look = hot(&mut self.controls.ui, place_id(area, 40), words, area);
            canvas.text(area.x, text_top(area, UI_SIZE), UI_SIZE, c().text_dim, words);
            let spot = Rect::new(right - 36.0, area.y, 36.0, area.h);
            loog_ui::forms::switch_mark(canvas, &mut self.controls.ui, place_id(area, 41), spot, !editable, look);
            targets.push((area, act(FontAct::Follow)));
            right = area.x - 16.0;
        }
        if editable && !stack.is_empty() {
            let wide = canvas.text_width(UI_SIZE, tr("Reset")) + 16.0;
            let link = Rect::new(right - wide, row.y + 8.0, wide, 24.0);
            button_face(canvas, &mut self.controls.ui, link, tr("Reset"), Variant::Ghost);
            targets.push((link, act(FontAct::Reset)));
            right = link.x - 16.0;
        }
        let room = (right - row.x).max(0.0);
        canvas.text(row.x, row.y + 8.0, UI_SIZE, c().text, tr(def.label));
        let after = row.x + canvas.text_width(UI_SIZE, tr(def.label)) + 8.0;
        canvas.text_fit(after, row.y + 9.0, (right - after).max(0.0), 11.0, c().text_faint, note);
        canvas.text_fit(row.x, row.y + 29.0, room, 12.0, c().text_dim, tr(def.desc));

        let card = Rect::new(row.x, row.y + HEADER, row.w, card_height(stack.len(), editable));
        loog_ui::kit::framed(canvas, &theme(), card, 6.0, c().surface);
        let line = |canvas: &mut Canvas<'_>, y: f32| loog_ui::display::rule(canvas, Rect::new(card.x + 1.0, y, card.w - 2.0, 1.0), c().border);
        let mut top = card.y + 1.0;
        if stack.is_empty() {
            let r = Rect::new(card.x + 13.0, top, card.w - 26.0, ROW);
            let words = if target != FontTarget::Editor && !parse_stack(&self.settings.editor_font.family).is_empty() {
                tr("No fonts of its own. The editor's fonts are used.")
            } else {
                tr("No custom fonts. The built-in fonts below are used.")
            };
            canvas.text_fit(r.x, text_top(r, UI_SIZE), r.w, UI_SIZE, c().text_dim, words);
            top += ROW;
        }
        let first = stack.iter().position(|name| has(name));
        for (at, name) in stack.iter().enumerate() {
            if at > 0 {
                line(canvas, top);
            }
            let item = Rect::new(card.x + 1.0, top, card.w - 2.0, ROW);
            let number = (at + 1).to_string();
            canvas.text(item.x + 14.0, text_top(item, 11.0), 11.0, c().text_faint, &number);
            let buttons = if editable { BUTTON * 3.0 + 16.0 } else { 8.0 };
            let (words, variant) = if !has(name) {
                (tr("Not installed"), Variant::Outline)
            } else if first == Some(at) {
                (tr("Primary"), Variant::Default)
            } else {
                (tr("Fallback"), Variant::Secondary)
            };
            let tag = Badge { variant, small: true, ..Default::default() };
            let wide = badge_width(canvas, words, tag);
            let tag_x = item.x + item.w - buttons - wide;
            badge(canvas, &mut self.controls.ui, place_id(item, 42), tag_x, item.y + 9.0, words, tag);
            let spot = Rect::new(item.x + 36.0, item.y, (tag_x - item.x - 48.0).max(0.0), ROW);
            if has(name) {
                let ink = if editable { c().text_bright } else { c().text_dim };
                in_face(&faces, canvas, name, name, spot, ink);
            } else {
                canvas.text_fit(spot.x, text_top(spot, UI_SIZE), spot.w, UI_SIZE, c().text_faint, name);
            }
            if editable {
                let moves = [
                    (icondata::VsArrowUp, tr("Move up"), at > 0, FontAct::Up(at)),
                    (icondata::VsArrowDown, tr("Move down"), at + 1 < stack.len(), FontAct::Down(at)),
                    (icondata::VsClose, tr("Remove"), true, FontAct::Remove(at)),
                ];
                for (slot, (icon, label, enabled, does)) in moves.into_iter().enumerate() {
                    let x = item.x + item.w - 8.0 - BUTTON * 3.0 - 8.0 + slot as f32 * (BUTTON + 4.0);
                    let r = Rect::new(x, item.y + (ROW - BUTTON) * 0.5, BUTTON, BUTTON);
                    let ui = &mut self.controls.ui;
                    canvas.opacity(if enabled { 1.0 } else { 0.35 }, |canvas| {
                        loog_ui::forms::icon_button(canvas, ui, place_id(r, 43), r, label, false, |canvas, x, y, ink| {
                            icons::draw(canvas, icon, x, y, 13.0, ink);
                        });
                    });
                    if enabled {
                        targets.push((r, act(does)));
                    }
                }
            }
            top += ROW;
        }

        let add = editable.then(|| {
            line(canvas, top);
            let r = Rect::new(card.x + 1.0, top, card.w - 2.0, ROW);
            top += ROW;
            r
        });
        if let Some(r) = add {
            let id = loog_ui::core::id(&format!("font add {target:?}"));
            let hit = act(FontAct::Add);
            // The library opens the list, so the press on the row is its own.
            self.controls.list_of(id);
            self.controls.named(id, Hit::Settings(self.workspace.active_pane(), hit));
            let button = Rect::new(r.x + 4.0, r.y + 4.0, r.w - 8.0, r.h - 8.0);
            let style = ButtonStyle { variant: Variant::Ghost, leading: true, ..Default::default() };
            loog_ui::forms::opener(canvas, &mut self.controls.ui, id, button, tr("+ Add font"), style);
            targets.push((r, hit));
            self.font_list(canvas, def.key, id, r, &stack);
        }

        line(canvas, top);
        let tail = Rect::new(card.x + 1.0, top, card.w - 2.0, TAIL);
        icons::draw(canvas, icondata::VsLock, tail.x + 17.0, tail.y + 15.0, 12.0, c().text_faint);
        let label = tr("Built-in fallback");
        let left = tail.x + 29.0;
        canvas.text(left, tail.y + 8.0, 12.0, c().text_dim, label);
        let mut x = left + canvas.text_width(12.0, label) + 16.0;
        if stack.is_empty() {
            for name in DEFAULT_FAMILIES {
                let wide = canvas.text_width(12.0, name);
                if x + 12.0 + wide > tail.x + tail.w - 12.0 {
                    break;
                }
                let dot = if has(name) { c().accent } else { c().text_faint };
                canvas.round(Rect::new(x, tail.y + 12.0, 6.0, 6.0), 3.0, dot);
                canvas.text(x + 12.0, tail.y + 8.0, 12.0, c().text, name);
                x += 12.0 + wide + 16.0;
            }
        }
        let words = if stack.is_empty() {
            tr("Always last, so text never loses a monospace font.")
        } else {
            tr("Only used for characters the fonts above do not have.")
        };
        canvas.text_fit(left, tail.y + 26.0, tail.x + tail.w - 12.0 - left, 12.0, c().text_faint, words);

        if !stack.is_empty() {
            let found: Vec<&str> = stack.iter().map(String::as_str).filter(|name| has(name)).collect();
            let missing = stack.len() - found.len();
            let fonts = found.join(", then ");
            let (message, color) = if found.is_empty() {
                let words = tr("None of these fonts is installed here. Text uses the built-in stack.");
                (words.to_owned(), c().warning)
            } else if missing == 0 {
                (tr_with("Drawing with {fonts}, then the built-in fonts.", &[("fonts", &fonts)]), c().text_dim)
            } else {
                let words = tr_with(
                    "Drawing with {fonts}. {missing} not installed here and skipped.",
                    &[("fonts", &fonts), ("missing", &missing.to_string())],
                );
                (words, c().warning)
            };
            canvas.text_fit(row.x, card.y + card.h + 8.0, row.w, 12.0, color, &message);
        }
        loog_ui::display::rule(canvas, Rect::new(row.x, row.y + row.h - 1.0, row.w, 1.0), c().active_line);
    }

    /// The list of installed fonts that the "Add font" row opens.
    fn font_list(
        &mut self,
        canvas: &mut Canvas<'_>,
        key: &'static str,
        id: loog_ui::core::Id,
        anchor: Rect,
        stack: &[String],
    ) {
        let query = loog_ui::forms::search_query(&self.controls.ui, id).trim().to_owned();
        let wanted = query.to_lowercase();
        let installed = self.installed_fonts();
        let mut shown: Vec<String> = installed
            .iter()
            .filter(|name| wanted.is_empty() || name.to_lowercase().contains(&wanted))
            .filter(|name| !stack.iter().any(|taken| taken.eq_ignore_ascii_case(name)))
            .cloned()
            .collect();
        let count = shown.len().to_string();
        let foot = if wanted.is_empty() {
            tr_with("{count} installed fonts", &[("count", &count)])
        } else {
            tr_with("{count} matches", &[("count", &count)])
        };
        // A typed name no installed family has is offered as it is.
        let typed = shown.is_empty() && !query.is_empty();
        if typed {
            shown.push(query.clone());
        }
        let listing = Listing {
            placeholder: tr("Search installed fonts").to_owned(),
            rows: shown.len(),
            empty: tr("No more installed fonts to add.").to_owned(),
            foot,
            cancel: tr("Cancel").to_owned(),
        };
        let shown = Rc::new(shown);
        let rows = shown.clone();
        let faces = self.pages.settings.fonts.faces.clone();
        let picked = loog_ui::forms::search_list(canvas, &mut self.controls.ui, id, anchor, listing, move |canvas, _, r, at| {
            let Some(name) = rows.get(at) else { return };
            let words = Rect::new(r.x + 12.0, r.y, (r.w - 180.0).max(0.0), r.h);
            if typed {
                let label = tr_with(
                    "Add \u{201c}{typed}\u{201d} anyway \u{2014} it is not installed on this computer",
                    &[("typed", name)],
                );
                canvas.text_fit(words.x, text_top(r, UI_SIZE), r.w - 24.0, UI_SIZE, c().warning, &label);
                return;
            }
            in_face(&faces, canvas, name, name, words, c().text);
            let sample = Rect::new(r.x + r.w - 156.0, r.y, 144.0, r.h);
            in_face(&faces, canvas, name, SAMPLE, sample, c().text_faint);
        });
        if let Some(name) = picked.and_then(|at| shown.get(at).cloned()) {
            let mut next = stack.to_vec();
            next.push(name);
            self.change_setting(key, Change::Stack(next));
            canvas.animate();
        } else if !self.controls.ui.is_open(place_popup(id)) {
            // Faces loaded to show the list are let go with it.
            self.pages.settings.fonts.faces.borrow_mut().retain(|name, _| stack.contains(name));
        }
    }

    /// A button of a font row was pressed.
    pub(super) fn font_act(&mut self, target: FontTarget, act: FontAct) {
        let custom = self.pages.settings.fonts.custom[target as usize];
        let (mut stack, editable) = view(&self.settings, custom, target);
        match act {
            FontAct::Add => return,
            FontAct::Up(at) if at > 0 && at < stack.len() => stack.swap(at, at - 1),
            FontAct::Down(at) if at + 1 < stack.len() => stack.swap(at, at + 1),
            FontAct::Remove(at) if at < stack.len() => {
                stack.remove(at);
            }
            FontAct::Reset => stack.clear(),
            FontAct::Follow => {
                // Following drops the row's own; otherwise it starts as the editor's.
                stack = if editable { Vec::new() } else { parse_stack(&self.settings.editor_font.family) };
                self.pages.settings.fonts.custom[target as usize] = !editable;
            }
            _ => return,
        }
        self.change_setting(target.key(), Change::Stack(stack));
    }
}

/// The popup the list named `id` opens.
fn place_popup(id: loog_ui::core::Id) -> loog_ui::core::Id {
    loog_ui::core::part(id, 100)
}
