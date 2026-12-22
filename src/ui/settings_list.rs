//! The rows of Settings for ordered lists: encodings to try and file association rules.
//!
//! Each is a card with one line per entry, which can move up or down or be removed, and a
//! footer to add an entry: a list of the encodings not yet listed, or a pattern and a language
//! typed in, checked the way `settings.json` is when it loads.

use lgui::core::{CursorIcon, EventPolicy, UiEventContext};
use lgui::prelude::{Element, TextAlign, UiRect, VisualStyle, component, group, panel, text};

use crate::features::localization::tr;
use crate::features::settings::registry::{Def, Entry, List};
use crate::ui::components::divider;
use crate::ui::components::input::{
    self, AccessInputOptions, InputBinding, InputState, InputStyle,
};
use crate::ui::settings::RESET_W;
use crate::ui::settings_binding::{Binding, Command, Frame, SettingsUiState};
use crate::ui::settings_font::glyph_button;
use crate::ui::tabs::{TEXT_MARGIN, ellipsize, measure};
use crate::ui::theme;

const HEAD_H: f32 = 58.0;
const ENTRY_H: f32 = 32.0;
const FOOT_H: f32 = 48.0;
const ERROR_H: f32 = 20.0;
const FIELD_H: f32 = 26.0;
const BUTTON: f32 = 22.0;
const BUTTON_GAP: f32 = 4.0;
const ADD_W: f32 = 56.0;

fn entries(list: List, app: &Frame) -> Vec<Entry> {
    list.entries(&app.prefs)
}

fn card_height(count: usize) -> f32 {
    count.max(1) as f32 * ENTRY_H + 2.0
}

fn footer_height(list: List, app: &Frame) -> f32 {
    match list {
        List::Encodings => FOOT_H,
        List::Associations => {
            FOOT_H
                + if app.assoc_error.is_some() {
                    ERROR_H
                } else {
                    0.0
                }
        }
    }
}

pub fn height(list: List, app: &Frame) -> f32 {
    HEAD_H + card_height(entries(list, app).len()) + footer_height(list, app)
}

fn card_rect(row: UiRect, list: List, app: &Frame) -> UiRect {
    let top = row.top + HEAD_H;
    UiRect::new(
        row.left,
        top,
        row.right,
        top + card_height(entries(list, app).len()),
    )
}

/// The button of an encodings row that lists the encodings still available.
pub fn add_encoding_rect(row: UiRect, app: &Frame) -> UiRect {
    let card = card_rect(row, List::Encodings, app);
    let width = 28.0 + measure(tr("Add encoding"), theme::UI_SIZE, 400) + TEXT_MARGIN;
    let top = card.bottom + (FOOT_H - FIELD_H) / 2.0;
    UiRect::new(row.left, top, row.left + width, top + FIELD_H)
}

pub fn render(row: UiRect, def: &'static Def, list: List, app: &Frame, state: Binding) -> Element {
    let c = theme::c();
    let changed = def.is_changed(&app.prefs);
    let text_right = (row.right - RESET_W - 24.0).max(row.left);
    let mut element = panel(row, VisualStyle::default())
        .child(text(
            UiRect::new(row.left, row.top + 11.0, text_right, row.top + 29.0),
            tr(def.label),
            theme::sans(c.text, theme::UI_SIZE),
        ))
        .child(text(
            UiRect::new(row.left, row.top + 30.0, text_right, row.top + 48.0),
            ellipsize(
                tr(def.desc),
                (text_right - row.left).max(0.0),
                theme::SMALL + 1.0,
                400,
            ),
            theme::sans(c.text_dim, theme::SMALL + 1.0),
        ));
    if changed {
        let slot = UiRect::new(
            row.right - RESET_W,
            row.top + 8.0,
            row.right,
            row.top + 32.0,
        );
        let key = def.key;
        let click = state.clone();
        let mut style = theme::sans(c.accent, theme::UI_SIZE);
        style.align = TextAlign::Center;
        element = element.child(
            panel(slot, VisualStyle::default())
                .key(format!("settings-reset-{key}"))
                .event_policy(EventPolicy::INTERACTIVE)
                .cursor(CursorIcon::Pointer)
                .on_click(move |cx: &mut UiEventContext| {
                    click.run(Command::Reset(key));
                    cx.stop_propagation();
                })
                .child(text(slot, tr("Reset"), style)),
        );
    }

    let listed = entries(list, app);
    let card = card_rect(row, list, app);
    let mut card_element = theme::bordered(card, c.surface, c.border, 4.0, 1.0);
    if listed.is_empty() {
        card_element = card_element.child(text(
            UiRect::new(card.left + 12.0, card.top, card.right, card.top + ENTRY_H),
            tr("Nothing listed."),
            theme::sans(c.text_dim, theme::UI_SIZE),
        ));
    }
    let count = listed.len();
    for (index, entry) in listed.into_iter().enumerate() {
        let line = UiRect::new(
            card.left + 1.0,
            card.top + 1.0 + index as f32 * ENTRY_H,
            card.right - 1.0,
            card.top + 1.0 + (index + 1) as f32 * ENTRY_H,
        );
        card_element =
            card_element.child(entry_line(def.key, list, index, count, entry, line, &state));
    }
    element = element.child(card_element);

    let foot_top = card.bottom;
    element = match list {
        List::Encodings => element.child(add_encoding_button(add_encoding_rect(row, app), &state)),
        List::Associations => element.child(association_footer(row, foot_top, app, &state)),
    };
    element.child(divider::bottom_pixel(row, c.active_line))
}

fn entry_line(
    key: &'static str,
    list: List,
    index: usize,
    count: usize,
    entry: Entry,
    line: UiRect,
    state: &Binding,
) -> Element {
    let c = theme::c();
    let buttons_w = BUTTON * 3.0 + BUTTON_GAP * 2.0 + 12.0;
    let room = (line.width() - buttons_w - 12.0).max(0.0);
    let (main_w, detail_left) = if entry.detail.is_empty() {
        (room, line.left)
    } else {
        let main_w = room * 0.55;
        (main_w, line.left + 12.0 + main_w + 8.0)
    };
    let mut element = panel(line, VisualStyle::default()).child(text(
        UiRect::new(
            line.left + 12.0,
            line.top,
            line.left + 12.0 + main_w,
            line.bottom,
        ),
        ellipsize(&entry.main, main_w, theme::UI_SIZE, 400),
        theme::mono(c.text, theme::UI_SIZE),
    ));
    if !entry.detail.is_empty() {
        let detail_w = (line.right - buttons_w - detail_left).max(0.0);
        element = element.child(text(
            UiRect::new(detail_left, line.top, detail_left + detail_w, line.bottom),
            ellipsize(
                &format!("\u{2192} {}", entry.detail),
                detail_w,
                theme::UI_SIZE,
                400,
            ),
            theme::sans(c.text_dim, theme::UI_SIZE),
        ));
    }
    let top = line.top + (ENTRY_H - BUTTON) / 2.0;
    let right = line.right - 8.0;
    let buttons: [(&str, &str, bool); 3] = [
        ("arrow-up", "up", index > 0),
        ("arrow-down", "down", index + 1 < count),
        ("close", "remove", true),
    ];
    for (slot, (glyph, action, enabled)) in buttons.into_iter().enumerate() {
        let left = right - BUTTON * 3.0 - BUTTON_GAP * 2.0 + slot as f32 * (BUTTON + BUTTON_GAP);
        let rect = UiRect::new(left, top, left + BUTTON, top + BUTTON);
        let state = state.clone();
        element = element.child(glyph_button(
            rect,
            glyph,
            &format!("settings-list-{key}-{index}-{action}"),
            enabled,
            move || {
                state.run(match action {
                    "up" => Command::ListMove(list_key(list), index, true),
                    "down" => Command::ListMove(list_key(list), index, false),
                    _ => Command::ListRemove(list_key(list), index),
                });
            },
        ));
    }
    if index + 1 < count {
        element = element.child(divider::bottom_pixel(line, c.active_line));
    }
    element
}

fn list_key(list: List) -> &'static str {
    match list {
        List::Encodings => "encoding.candidates",
        List::Associations => "file_associations",
    }
}

fn add_encoding_button(rect: UiRect, state: &Binding) -> Element {
    let c = theme::c();
    let click = state.clone();
    let content = [
        theme::bordered(rect, c.surface, c.border, 4.0, 1.0),
        text(
            UiRect::new(rect.left + 10.0, rect.top, rect.right, rect.bottom),
            tr("Add encoding"),
            theme::sans(c.accent, theme::UI_SIZE),
        )
        .into(),
        crate::ui::tabs::icon(
            lgui::core::UiId::owned("settings-add-encoding-chevron"),
            "chevron-down",
            theme::icon_rect(UiRect::new(
                rect.right - 22.0,
                rect.top,
                rect.right - 4.0,
                rect.bottom,
            )),
            c.text_dim,
        ),
    ];
    crate::ui::components::button::face(
        rect,
        tr("Add encoding"),
        VisualStyle::default(),
        VisualStyle::default(),
        content,
        move |cx| {
            click.run(Command::ToggleSelect(list_key(List::Encodings)));
            cx.stop_propagation();
        },
    )
    .key("settings-add-encoding")
}

/// Pattern and language fields with an Add button, and why the last rule was refused.
fn association_footer(row: UiRect, top: f32, app: &Frame, state: &Binding) -> Element {
    let c = theme::c();
    let field_top = top + (FOOT_H - FIELD_H) / 2.0;
    let add = UiRect::new(row.right - ADD_W, field_top, row.right, field_top + FIELD_H);
    let fields_w = (add.left - 8.0 - row.left - 8.0).max(0.0);
    let pattern = UiRect::new(
        row.left,
        field_top,
        row.left + fields_w * 0.55,
        field_top + FIELD_H,
    );
    let language = UiRect::new(
        pattern.right + 8.0,
        field_top,
        add.left - 8.0,
        field_top + FIELD_H,
    );
    let mut element = group(row)
        .child(draft_input(
            pattern,
            state,
            |ui| &ui.assoc_pattern,
            |ui| &mut ui.assoc_pattern,
            tr("Pattern, such as *.conf or docs/**/*.txt"),
            "settings-assoc-pattern",
        ))
        .child(draft_input(
            language,
            state,
            |ui| &ui.assoc_language,
            |ui| &mut ui.assoc_language,
            tr("Language id"),
            "settings-assoc-language",
        ));
    let click = state.clone();
    let mut style = theme::sans(c.accent, theme::UI_SIZE);
    style.align = TextAlign::Center;
    element = element.child(
        theme::bordered(add, c.surface, c.border, 4.0, 1.0)
            .key("settings-assoc-add")
            .event_policy(EventPolicy::INTERACTIVE)
            .cursor(CursorIcon::Pointer)
            .on_click(move || click.run(Command::AddAssociation))
            .child(text(add, tr("Add"), style)),
    );
    if let Some(error) = &app.assoc_error {
        let line = UiRect::new(
            row.left,
            top + FOOT_H - 6.0,
            row.right,
            top + FOOT_H - 6.0 + ERROR_H,
        );
        element = element.child(text(
            line,
            ellipsize(error, line.width(), theme::SMALL + 1.0, 400),
            theme::sans(c.error_text, theme::SMALL + 1.0),
        ));
    }
    element
}

fn draft_input(
    rect: UiRect,
    state: &Binding,
    read: fn(&SettingsUiState) -> &InputState,
    write: fn(&mut SettingsUiState) -> &mut InputState,
    placeholder: &'static str,
    key: &'static str,
) -> Element {
    let c = theme::c();
    let state = state.clone();
    theme::bordered(rect, c.surface, c.border, 4.0, 1.0).child(
        component(
            UiRect::new(
                rect.left + 8.0,
                rect.top + 1.0,
                (rect.right - 8.0).max(rect.left + 8.0),
                rect.bottom - 1.0,
            ),
            move |cx, &inner| {
                let id = cx.use_stable_id();
                let focus = cx.focus_handle(id.clone());
                let submit = state.clone();
                let focused = state.clone();
                input::render_access(
                    inner,
                    id,
                    focus,
                    InputBinding::new_access(state.ui.clone(), read, write),
                    AccessInputOptions {
                        label: placeholder,
                        placeholder,
                        style: InputStyle {
                            text: theme::mono(theme::c().text, theme::UI_SIZE),
                            placeholder: theme::mono(theme::c().text_faint, theme::UI_SIZE),
                            caret: theme::c().text,
                            selection: theme::c().selection,
                        },
                        on_submit: Some(std::sync::Arc::new(move || {
                            submit.run(Command::AddAssociation);
                        })),
                        on_cancel: None,
                        on_blur: None,
                    },
                )
                .on_focus(move |_| focused.run(Command::FontFocus))
            },
        )
        .key(key),
    )
}
