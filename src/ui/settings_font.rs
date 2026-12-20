//! The "Font family" rows of Settings → Editor and Settings → Terminal.
//!
//! A font family is an ordered stack, like CSS `font-family`: the first
//! installed font draws each character and later ones fill what it lacks. The
//! built-in monospace stack is always appended, so the card ends in a locked
//! row. Fonts come from the list of installed families, each drawn in its own
//! face, and a name that is not installed is marked instead of silently
//! ignored.

use lgui::core::{
    AnimProperty, AnimationBinding, Color, CursorIcon, EventPolicy, PointerButton, TextStyle,
    UiElement, UiEventContext, UiId, WheelUnit,
};
use lgui::prelude::{
    Element, ShadowStyle, TextAlign, UiRect, VisualStyle, component, group, panel, text,
};

use crate::features::localization::{tr, tr_with};
use crate::ui::components::input::{
    self, AccessInputOptions, InputBinding, InputState, InputStyle,
};
use crate::ui::components::{divider, scrollbar};
use crate::ui::font_catalog;
use crate::ui::fonts::{self, parse_stack};
use crate::ui::highlight_menu::mix;
use crate::ui::settings::{FontTarget, SWITCH_H, SWITCH_W, switch};
use crate::ui::settings_binding::{Binding, Command, Frame, SettingsUiState};
use crate::ui::tabs::{TEXT_MARGIN, ellipsize, icon, measure, measure_sans};
use crate::ui::theme;

/// Label and description above the card.
const HEADER: f32 = 56.0;
const ROW: f32 = 34.0;
const TAIL: f32 = 46.0;
const ADD: f32 = 34.0;
const BUTTON: f32 = 22.0;
const BUTTON_GAP: f32 = 4.0;
const PILL_H: f32 = 18.0;
const SEARCH_H: f32 = 26.0;
const PICKER_PAD: f32 = 8.0;
const RESULT: f32 = 28.0;
/// Rows of the "Add font" list in view at once; the rest scroll.
pub const VISIBLE_ROWS: usize = 8;
const PICKER_FOOT: f32 = 32.0;
const STATUS: f32 = 28.0;
const FOOTER: f32 = 14.0;
const POPOVER_GAP: f32 = 4.0;
// The window schedules a frame for hover animations, including on PointerLeave.
const HOVER_FRAME: AnimationBinding =
    AnimationBinding::new(AnimProperty::Hover, 0.0, 1.0).duration(1.0, 1.0);
fn follow_label() -> &'static str {
    tr("Same as editor font")
}
const SAMPLE: &str = "Aa 0O 1l {}";

/// The stack a row shows and whether it can be edited. The terminal shows
/// the editor's stack, read-only, while it follows the editor.
struct View {
    stack: Vec<String>,
    editable: bool,
}

fn view(target: FontTarget, app: &Frame) -> View {
    let editor = parse_stack(&app.prefs.editor_font.family);
    match target {
        FontTarget::Editor => View {
            stack: editor,
            editable: true,
        },
        FontTarget::Terminal => {
            let own = parse_stack(&app.prefs.terminal_font.family);
            if own.is_empty() && !app.fonts.terminal_custom {
                View {
                    stack: editor,
                    editable: false,
                }
            } else {
                View {
                    stack: own,
                    editable: true,
                }
            }
        }
    }
}

/// What the open "Add font" list shows.
struct Choices {
    /// The rows in view.
    shown: Vec<&'static str>,
    /// Every family the filter leaves, and the index of the first one in view.
    total: usize,
    offset: usize,
    filtered: bool,
    /// A typed name no installed family contains, offered as is.
    typed: Option<String>,
}

fn choices(app: &Frame, view: &View) -> Choices {
    let all = font_catalog::matches(&app.fonts.filter, &view.stack);
    let typed = Some(app.fonts.filter.trim())
        .filter(|name| !name.is_empty() && all.is_empty())
        .map(str::to_owned);
    let offset = app.fonts.scroll.min(all.len().saturating_sub(VISIBLE_ROWS));
    Choices {
        total: all.len(),
        offset,
        filtered: !app.fonts.filter.trim().is_empty(),
        shown: all.into_iter().skip(offset).take(VISIBLE_ROWS).collect(),
        typed,
    }
}

fn picker_open(target: FontTarget, app: &Frame, view: &View) -> bool {
    view.editable && app.fonts.picker == Some(target)
}

fn picker_height(choices: &Choices) -> f32 {
    let results = choices.shown.len().max(1) as f32 * RESULT;
    PICKER_PAD + SEARCH_H + PICKER_PAD + results + PICKER_FOOT
}

fn card_height(view: &View) -> f32 {
    let names = view.stack.len().max(1) as f32 * ROW;
    let add = if view.editable { ADD } else { 0.0 };
    names + add + TAIL + 2.0
}

pub fn height(target: FontTarget, app: &Frame) -> f32 {
    let view = view(target, app);
    HEADER + card_height(&view) + status_height(&view) + FOOTER
}

/// The card of a font row placed at `row`.
fn card_rect(row: UiRect, view: &View) -> UiRect {
    let top = row.top + HEADER;
    UiRect::new(row.left, top, row.right, top + card_height(view))
}

/// The open "Add font" list of the font row placed at `row`, floating over
/// the page below the whole card, or above it when it would run past `page`.
/// It sits outside the row, so opening it moves nothing.
pub fn popover(
    page: UiRect,
    row: UiRect,
    target: FontTarget,
    app: &Frame,
    state: Binding,
) -> Option<Element> {
    let view = view(target, app);
    if !picker_open(target, app, &view) {
        return None;
    }
    let card = card_rect(row, &view);
    let choices = choices(app, &view);
    let height = picker_height(&choices);
    let below = card.bottom + POPOVER_GAP;
    let top = if below + height > page.bottom - POPOVER_GAP
        && card.top - POPOVER_GAP - height >= page.top + POPOVER_GAP
    {
        card.top - POPOVER_GAP - height
    } else {
        below
    };
    let area = UiRect::new(row.left, top, row.right, top + height);
    let close = state.clone();
    Some(
        picker(area, target, &choices, &state)
            .z_index(2)
            .on_outside_pointer(move |_, _, _| close.run(Command::FontPicker(target)))
            .shadow(
                ShadowStyle::new(Color::BLACK)
                    .alpha(theme::c().shadow_alpha)
                    .offset(0.0, 2.0)
                    .blur(6.0),
            )
            .event_policy(EventPolicy::INTERACTIVE),
    )
}

/// The status line only says something once the list has fonts; an empty
/// list already explains itself in its first row.
fn status_height(view: &View) -> f32 {
    if view.stack.is_empty() { 0.0 } else { STATUS }
}

pub fn render(row: UiRect, target: FontTarget, app: &Frame, state: Binding) -> Element {
    let view = view(target, app);
    let (mut root, right) = header_controls(row, target, &view, &state);
    let text_right = right.max(row.left);
    root = root
        .child(text(
            UiRect::new(row.left, row.top + 11.0, text_right, row.top + 29.0),
            tr("Font family"),
            theme::sans(theme::c().text, theme::UI_SIZE),
        ))
        .child(text(
            UiRect::new(row.left, row.top + 30.0, text_right, row.top + 48.0),
            ellipsize(
                tr("Tried in order, top to bottom. The first installed font draws each character."),
                (text_right - row.left).max(0.0),
                theme::SMALL + 1.0,
                400,
            ),
            theme::sans(theme::c().text_dim, theme::SMALL + 1.0),
        ));

    let card = UiRect::new(
        row.left,
        row.top + HEADER,
        row.right,
        row.top + HEADER + card_height(&view),
    );
    let list = font_list(card, target, app, &view, &state);
    root = root.child(list);

    if !view.stack.is_empty() {
        root = root.child(status_line(
            UiRect::new(
                row.left,
                card.bottom + 4.0,
                row.right,
                card.bottom + STATUS - 4.0,
            ),
            &view.stack,
        ));
    }
    root.child(divider::bottom_pixel(row, theme::c().active_line))
}

/// Header controls, right to left: the terminal's follow switch, then Reset.
fn header_controls(
    row: UiRect,
    target: FontTarget,
    view: &View,
    state: &Binding,
) -> (Element, f32) {
    let mut right = row.right;
    let mut root = group(row);

    // Header controls, right to left: the terminal's follow switch, then Reset.
    if target == FontTarget::Terminal {
        let label_w = measure(follow_label(), theme::UI_SIZE, 400) + TEXT_MARGIN;
        let area = UiRect::new(
            right - SWITCH_W - 8.0 - label_w,
            row.top + 8.0,
            right,
            row.top + 32.0,
        );
        let follow = !view.editable;
        let toggle = state.clone();
        let mut label_style = theme::sans(theme::c().text_muted, theme::UI_SIZE);
        label_style.align = TextAlign::Right;
        root = root.child(
            panel(area, VisualStyle::default())
                .key("settings-font-follow")
                .event_policy(EventPolicy::INTERACTIVE)
                .cursor(CursorIcon::Pointer)
                .on_click(move || toggle.run(Command::FontFollow(!follow)))
                .child(text(
                    UiRect::new(
                        area.left,
                        row.top + 11.0,
                        right - SWITCH_W - 8.0,
                        row.top + 29.0,
                    ),
                    follow_label(),
                    label_style,
                ))
                .child(switch(
                    UiRect::new(
                        right - SWITCH_W,
                        row.top + 12.0,
                        right,
                        row.top + 12.0 + SWITCH_H,
                    ),
                    follow,
                )),
        );
        right = area.left - 16.0;
    }
    if view.editable && !view.stack.is_empty() {
        let width = measure(tr("Reset"), theme::UI_SIZE, 400) + TEXT_MARGIN;
        let link = UiRect::new(right - width, row.top + 11.0, right, row.top + 29.0);
        let reset = state.clone();
        let mut style = theme::sans(theme::c().accent, theme::UI_SIZE);
        style.align = TextAlign::Right;
        root = root.child(
            panel(link, VisualStyle::default())
                .key(format!("settings-font-reset-{target:?}"))
                .event_policy(EventPolicy::INTERACTIVE)
                .cursor(CursorIcon::Pointer)
                .on_click(move || reset.run(Command::FontReset(target)))
                .child(text(link, tr("Reset"), style)),
        );
        right = link.left - 16.0;
    }
    (root, right)
}

/// The stack of families with its add row and tail.
fn font_list(
    card: UiRect,
    target: FontTarget,
    app: &Frame,
    view: &View,
    state: &Binding,
) -> Element {
    let mut list = theme::bordered(card, theme::c().surface, theme::c().border, 6.0, 1.0);
    let (left, inner_right) = (card.left + 1.0, card.right - 1.0);
    let line = |list: Element, top: f32| {
        list.child(divider::top_pixel(
            UiRect::new(left, top, inner_right, top),
            theme::c().border,
        ))
    };
    let mut top = card.top + 1.0;

    if view.stack.is_empty() {
        list = list.child(text(
            UiRect::new(left + 12.0, top, inner_right - 12.0, top + ROW),
            tr("No custom fonts. The built-in fonts below are used."),
            theme::sans(theme::c().text_dim, theme::UI_SIZE),
        ));
        top += ROW;
    }
    let first_installed = view
        .stack
        .iter()
        .position(|name| font_catalog::is_installed(name));
    for (index, name) in view.stack.iter().enumerate() {
        if index > 0 {
            list = line(list, top);
        }
        let item = UiRect::new(left, top, inner_right, top + ROW);
        let status = if !font_catalog::is_installed(name) {
            Status::Missing
        } else if first_installed == Some(index) {
            Status::Primary
        } else {
            Status::Fallback
        };
        list = list.child(family_row(
            item,
            target,
            index,
            Family {
                name,
                status,
                count: view.stack.len(),
                editable: view.editable,
            },
            state,
        ));
        top += ROW;
    }

    if view.editable {
        list = line(list, top);
        let area = UiRect::new(left, top, inner_right, top + ADD);
        let open = picker_open(target, app, view);
        let mut style = theme::sans(theme::c().accent, theme::UI_SIZE);
        style.align = TextAlign::Left;
        // While the list is open, pressing this row closes it, which the
        // list's outside-press handler already does.
        let mut add =
            panel(area, VisualStyle::default()).key(format!("settings-font-add-{target:?}"));
        if !open {
            let press = state.clone();
            add = add
                .event_policy(EventPolicy::INTERACTIVE)
                .cursor(CursorIcon::Pointer)
                .on_click(move || press.run(Command::FontPicker(target)));
        }
        list = list.child(add.child(text(
            UiRect::new(area.left + 12.0, area.top, area.right, area.bottom),
            "+ Add font",
            style,
        )));
        top = area.bottom;
    }
    list = line(list, top);
    list = list.child(tail(
        UiRect::new(left, top, inner_right, top + TAIL),
        target,
        !view.stack.is_empty(),
    ));
    list
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    /// The first installed font: it draws every character it has.
    Primary,
    /// Installed, used only for characters the fonts above it lack.
    Fallback,
    /// Not installed on this computer, so skipped.
    Missing,
}

/// A font family in the list: its name, its role, how many fonts the stack holds and whether it can change.
struct Family<'a> {
    name: &'a str,
    status: Status,
    count: usize,
    editable: bool,
}

fn family_row(
    row: UiRect,
    target: FontTarget,
    index: usize,
    family: Family<'_>,
    state: &Binding,
) -> Element {
    let Family {
        name,
        status,
        count,
        editable,
    } = family;
    let (tag, tag_color) = match status {
        Status::Primary => (
            tr("Primary"),
            mix(theme::c().accent, theme::c().text_bright, 0.55),
        ),
        Status::Fallback => (tr("Fallback"), theme::c().text_muted),
        Status::Missing => (tr("Not installed"), theme::c().warning),
    };
    let actions_w = if editable {
        BUTTON * 3.0 + BUTTON_GAP * 2.0 + 8.0
    } else {
        0.0
    };
    let right = row.right - 8.0;
    let icon_w = if status == Status::Missing { 14.0 } else { 0.0 };
    let tag_w = measure_sans(tag, theme::SMALL, 400) + 16.0 + icon_w;
    let tag_right = right - actions_w;
    let tag_left = (tag_right - tag_w).max(row.left);
    let name_left = row.left + 36.0;
    let name_right = (tag_left - 12.0).max(name_left);

    let mut index_style = theme::mono(theme::c().text_ghost, theme::SMALL);
    index_style.align = TextAlign::Center;
    let name_style = if status == Status::Missing {
        theme::sans(theme::c().text_dim, theme::UI_SIZE)
    } else {
        TextStyle::new(
            if editable {
                theme::c().text_bright
            } else {
                theme::c().text_muted
            },
            theme::UI_SIZE + 1.0,
            400,
        )
        .font_families(fonts::families(name))
    };
    let item = group(row)
        .child(text(
            UiRect::new(row.left + 12.0, row.top, row.left + 30.0, row.bottom),
            (index + 1).to_string(),
            index_style,
        ))
        .child(text(
            UiRect::new(name_left, row.top, name_right, row.bottom),
            ellipsize(
                name,
                (name_right - name_left).max(0.0),
                theme::UI_SIZE + 1.0,
                400,
            ),
            name_style,
        ))
        .child(pill(
            UiRect::new(
                tag_left,
                row.top + (ROW - PILL_H) / 2.0,
                tag_right,
                row.top + (ROW + PILL_H) / 2.0,
            ),
            tag,
            tag_color,
            (status == Status::Missing).then_some("warning"),
            format!("settings-font-{target:?}-{index}-tag"),
        ));
    if !editable {
        return item;
    }
    row_buttons(item, row, target, index, count, state)
}

/// Move up, move down and remove.
fn row_buttons(
    mut item: Element,
    row: UiRect,
    target: FontTarget,
    index: usize,
    count: usize,
    state: &Binding,
) -> Element {
    let right = row.right - 8.0;
    let top = row.top + (ROW - BUTTON) / 2.0;
    let buttons: [(&str, &str, bool, Command); 3] = [
        (
            "arrow-up",
            "up",
            index > 0,
            Command::FontMove(target, index, true),
        ),
        (
            "arrow-down",
            "down",
            index + 1 < count,
            Command::FontMove(target, index, false),
        ),
        ("close", "remove", true, Command::FontRemove(target, index)),
    ];
    for (slot, (glyph, action, enabled, command)) in buttons.into_iter().enumerate() {
        let left = right - BUTTON * 3.0 - BUTTON_GAP * 2.0 + slot as f32 * (BUTTON + BUTTON_GAP);
        let rect = UiRect::new(left, top, left + BUTTON, top + BUTTON);
        let state = state.clone();
        item = item.child(glyph_button(
            rect,
            glyph,
            &format!("settings-font-{target:?}-{index}-{action}"),
            enabled,
            move || state.run(command_clone(&command)),
        ));
    }
    item
}

/// `Command` is not `Clone`; the font commands are small and rebuilt here.
fn command_clone(command: &Command) -> Command {
    match command {
        Command::FontMove(target, index, up) => Command::FontMove(*target, *index, *up),
        Command::FontRemove(target, index) => Command::FontRemove(*target, *index),
        _ => unreachable!("only font row commands are cloned"),
    }
}

/// A small icon button; `icon_key` names a registered icon.
pub(super) fn glyph_button(
    rect: UiRect,
    icon_key: &'static str,
    key: &str,
    enabled: bool,
    click: impl Fn() + Send + Sync + 'static,
) -> Element {
    let color = if enabled {
        theme::c().text_muted
    } else {
        theme::c().text_ghost
    };
    let mut button = panel(rect, VisualStyle::default().radius(4.0)).key(key);
    if enabled {
        button = button
            .event_policy(EventPolicy::INTERACTIVE)
            .cursor(CursorIcon::Pointer)
            .on_click(move |cx: &mut UiEventContext| {
                click();
                cx.stop_propagation();
            });
    }
    button.child(icon(
        UiId::owned(format!("{key}-icon")),
        icon_key,
        theme::icon_rect(rect),
        color,
    ))
}

/// A rounded status tag: `color` text, optionally led by an icon, on a faint
/// tint of the same color.
fn pill(
    rect: UiRect,
    label: &'static str,
    color: Color,
    icon_key: Option<&'static str>,
    id: String,
) -> Element {
    let mut style = theme::sans(color, theme::SMALL);
    style.align = TextAlign::Center;
    let mut left = rect.left;
    let mut element = panel(
        rect,
        VisualStyle::filled(mix(theme::c().surface, color, 0.16)).radius(rect.height() / 2.0),
    );
    if let Some(icon_key) = icon_key {
        let size = 12.0;
        let top = rect.top + (rect.height() - size) / 2.0;
        element = element.child(icon(
            UiId::owned(format!("{id}-icon")),
            icon_key,
            UiRect::new(rect.left + 7.0, top, rect.left + 7.0 + size, top + size),
            color,
        ));
        left += 12.0;
    }
    element.child(text(
        UiRect::new(left, rect.top, rect.right, rect.bottom),
        label,
        style,
    ))
}

/// The locked last row: the built-in stack every font stack falls back to,
/// drawn without a fill so the card's rounded bottom corners stay intact,
/// each name marked by whether it is installed. Once the list above has fonts
/// of its own (`custom`) the names are left out, so the row cannot be read as
/// a second set of fonts in use.
fn tail(row: UiRect, target: FontTarget, custom: bool) -> Element {
    let size = theme::SMALL + 1.0;
    let label = tr("Built-in fallback");
    let lock = UiRect::new(
        row.left + 12.0,
        row.top + 9.0,
        row.left + 24.0,
        row.top + 21.0,
    );
    let label_left = lock.right + 6.0;
    let label_w = measure_sans(label, size, 600) + 2.0;
    let mut element = group(row)
        .child(icon(
            UiId::owned(format!("settings-font-tail-lock-{target:?}")),
            "lock",
            lock,
            theme::c().text_faint,
        ))
        .child(text(
            UiRect::new(
                label_left,
                row.top + 7.0,
                label_left + label_w,
                row.top + 23.0,
            ),
            label,
            theme::sans_semibold(theme::c().text_muted, size),
        ));
    let mut left = label_left + label_w + 12.0;
    for name in theme::MONO_FAMILIES.iter().filter(|_| !custom) {
        let width = name.chars().count() as f32 * size * 0.6 + TEXT_MARGIN;
        if left + 12.0 + width > row.right - 12.0 {
            break;
        }
        let dot = if font_catalog::is_installed(name) {
            theme::c().git.added_text
        } else {
            theme::c().text_faint
        };
        let dot_top = row.top + 15.0 - 3.0;
        element = element
            .child(panel(
                UiRect::new(left, dot_top, left + 6.0, dot_top + 6.0),
                VisualStyle::filled(dot).radius(3.0),
            ))
            .child(text(
                UiRect::new(
                    left + 12.0,
                    row.top + 7.0,
                    left + 12.0 + width,
                    row.top + 23.0,
                ),
                *name,
                theme::mono(theme::c().text, size),
            ));
        left += 12.0 + width + 8.0;
    }
    element.child(text(
        UiRect::new(label_left, row.top + 25.0, row.right - 12.0, row.top + 41.0),
        if custom {
            tr("Only used for characters the fonts above do not have.")
        } else {
            tr("Always last, so text never loses a monospace font.")
        },
        theme::sans(theme::c().text_faint, size),
    ))
}

fn picker(area: UiRect, target: FontTarget, choices: &Choices, state: &Binding) -> Element {
    let mut root = picker_card(area, state);
    let search = UiRect::new(
        area.left + 12.0,
        area.top + PICKER_PAD,
        area.right - 12.0,
        area.top + PICKER_PAD + SEARCH_H,
    );
    root = picker_search(root, search, target, state);

    root = picker_results(root, area, search, choices, target, state);

    picker_footer(root, area, choices, target, state)
}

/// The card; the wheel scrolls the list by rows.
fn picker_card(area: UiRect, state: &Binding) -> Element {
    let wheel = state.clone();

    theme::bordered(area, theme::c().sidebar, theme::c().border, 6.0, 1.0).on_wheel(
        move |cx, delta| {
            let rows = match delta.unit {
                WheelUnit::Lines => -delta.y,
                WheelUnit::Pixels => -delta.y / RESULT,
            };
            // At least one row per notch, whichever way it turns.
            let rows = if rows > 0.0 {
                rows.ceil()
            } else {
                rows.floor()
            };
            wheel.run(Command::FontPickerScroll(rows as i32));
            cx.stop_propagation();
        },
    )
}

/// The filter box, focused on mount.
fn picker_search(
    mut root: Element,
    search: UiRect,
    target: FontTarget,
    state: &Binding,
) -> Element {
    type Read = fn(&SettingsUiState) -> &InputState;
    type Write = fn(&mut SettingsUiState) -> &mut InputState;
    let (read, write): (Read, Write) = (|ui| &ui.font_filter, |ui| &mut ui.font_filter);
    let input_state = state.clone();
    root = root.child(
        theme::bordered(search, theme::c().surface, theme::c().border, 4.0, 1.0).child(
            component(
                UiRect::new(
                    search.left + 6.0,
                    search.top + 1.0,
                    (search.right - 6.0).max(search.left + 6.0),
                    search.bottom - 1.0,
                ),
                move |cx, &rect| {
                    let id = cx.use_stable_id();
                    let focus = cx.focus_handle(id.clone());
                    let mounted = focus.clone();
                    cx.use_effect((), move || {
                        mounted.focus();
                    });
                    let submit = input_state.clone();
                    let cancel = input_state.clone();
                    let focused = input_state.clone();
                    input::render_access(
                        rect,
                        id,
                        focus,
                        InputBinding::new_access(input_state.ui.clone(), read, write),
                        AccessInputOptions {
                            label: tr("Search installed fonts"),
                            placeholder: tr("Search installed fonts"),
                            style: InputStyle {
                                text: theme::mono(theme::c().text, theme::UI_SIZE),
                                placeholder: theme::mono(theme::c().text_faint, theme::UI_SIZE),
                                caret: theme::c().text,
                                selection: theme::c().selection,
                            },
                            on_submit: Some(std::sync::Arc::new(move || {
                                submit.run(Command::FontAddTyped(target))
                            })),
                            on_cancel: Some(std::sync::Arc::new(move || {
                                cancel.run(Command::FontPicker(target))
                            })),
                            on_blur: None,
                        },
                    )
                    .on_focus(move |_| focused.run(Command::FontFocus))
                },
            )
            .key("settings-font-filter"),
        ),
    );
    root
}

/// The installed fonts that match, or why there are none, with a scrollbar when more exist.
fn picker_results(
    mut root: Element,
    area: UiRect,
    search: UiRect,
    choices: &Choices,
    target: FontTarget,
    state: &Binding,
) -> Element {
    let mut top = search.bottom + PICKER_PAD;
    let result_rect = |top: f32| UiRect::new(area.left, top, area.right, top + RESULT);
    for name in &choices.shown {
        let rect = result_rect(top);
        let pick = state.clone();
        let family = (*name).to_owned();
        let style = TextStyle::new(theme::c().text, theme::UI_SIZE + 1.0, 400)
            .font_families(fonts::families(name));
        let mut sample = TextStyle::new(theme::c().text_faint, theme::UI_SIZE, 400)
            .font_families(fonts::families(name));
        sample.align = TextAlign::Right;
        root = root.child(
            hover_row(rect)
                .key(format!("settings-font-pick-{name}"))
                .cursor(CursorIcon::Pointer)
                .on_click(move || pick.run(Command::FontAdd(target, family.clone())))
                .child(text(
                    UiRect::new(rect.left + 12.0, rect.top, rect.right - 156.0, rect.bottom),
                    *name,
                    style,
                ))
                .child(text(
                    UiRect::new(rect.right - 148.0, rect.top, rect.right - 20.0, rect.bottom),
                    SAMPLE,
                    sample,
                )),
        );
        top += RESULT;
    }
    if choices.shown.is_empty() {
        let rect = result_rect(top);
        match &choices.typed {
            Some(typed) => {
                let pick = state.clone();
                let family = typed.clone();
                let label = tr_with(
                    "Add \u{201c}{typed}\u{201d} anyway \u{2014} it is not installed on this computer",
                    &[("typed", typed)],
                );
                root = root.child(
                    hover_row(rect)
                        .key("settings-font-pick-typed")
                        .cursor(CursorIcon::Pointer)
                        .on_click(move || pick.run(Command::FontAdd(target, family.clone())))
                        .child(text(
                            UiRect::new(rect.left + 12.0, rect.top, rect.right - 12.0, rect.bottom),
                            ellipsize(&label, (rect.width() - 24.0).max(0.0), theme::UI_SIZE, 400),
                            theme::sans(theme::c().warning, theme::UI_SIZE),
                        )),
                );
            }
            None => {
                root = root.child(text(
                    UiRect::new(rect.left + 12.0, rect.top, rect.right - 12.0, rect.bottom),
                    tr("No more installed fonts to add."),
                    theme::sans(theme::c().text_dim, theme::UI_SIZE),
                ));
            }
        }
        top += RESULT;
    }
    if choices.total > VISIBLE_ROWS {
        let track = UiRect::new(
            area.right - 1.0 - scrollbar::SIZE,
            search.bottom + PICKER_PAD,
            area.right - 1.0,
            top,
        );
        root = root.child(list_scrollbar(track, choices, state));
    }
    root
}

/// Footer: how many fonts the list holds on the left, Cancel on the right.
fn picker_footer(
    root: Element,
    area: UiRect,
    choices: &Choices,
    target: FontTarget,
    state: &Binding,
) -> Element {
    // Footer: how many fonts the list holds on the left, Cancel on the right.
    let foot = UiRect::new(
        area.left,
        area.bottom - PICKER_FOOT,
        area.right,
        area.bottom,
    );
    let count = if choices.filtered {
        tr_with("{count} matches", &[("count", &choices.total.to_string())])
    } else {
        tr_with(
            "{count} installed fonts",
            &[("count", &choices.total.to_string())],
        )
    };
    let count_rect = UiRect::new(foot.left + 12.0, foot.top, foot.left + 200.0, foot.bottom);
    let cancel_w = measure(tr("Cancel"), theme::SMALL + 1.0, 400) + TEXT_MARGIN;
    let cancel_rect = UiRect::new(
        foot.right - 12.0 - cancel_w,
        foot.top,
        foot.right - 12.0,
        foot.bottom,
    );
    let cancel = state.clone();
    let mut cancel_style = theme::sans(theme::c().text_muted, theme::SMALL + 1.0);
    cancel_style.align = TextAlign::Right;
    root.child(divider::top_pixel(
        UiRect::new(area.left, foot.top, area.right, foot.top),
        theme::c().border,
    ))
    .child(text(
        count_rect,
        count,
        theme::sans(theme::c().text_dim, theme::SMALL + 1.0),
    ))
    .child(
        panel(cancel_rect, VisualStyle::default())
            .key("settings-font-cancel")
            .event_policy(EventPolicy::INTERACTIVE)
            .cursor(CursorIcon::Pointer)
            .on_click(move || cancel.run(Command::FontPicker(target)))
            .child(text(cancel_rect, tr("Cancel"), cancel_style)),
    )
}

/// A row of the "Add font" list: it takes the surface color under the pointer,
/// like the rows of other lists.
fn hover_row(rect: UiRect) -> Element {
    Element::new(move |cx| {
        let hovered = cx.context.interaction_flags(&cx.id).hovered;
        let style = if hovered {
            VisualStyle::filled(theme::c().surface)
        } else {
            VisualStyle::default()
        };
        UiElement::panel(cx.id, rect, style).children(cx.children)
    })
    .event_policy(EventPolicy::INTERACTIVE)
    .animation(HOVER_FRAME)
}

/// The list's scrollbar, in the shared look: a faint thumb that darkens while
/// pressed. Pressing or dragging the track or the thumb puts the thumb's
/// center under the pointer.
fn list_scrollbar(track: UiRect, choices: &Choices, state: &Binding) -> Element {
    let length = track.height();
    let thumb = (length * VISIBLE_ROWS as f32 / choices.total as f32)
        .max(scrollbar::MIN_THUMB_LENGTH)
        .min(length);
    let travel = (length - thumb).max(0.0);
    let last = choices.total.saturating_sub(VISIBLE_ROWS);
    let thumb_top = track.top + travel * choices.offset as f32 / last.max(1) as f32;
    let row_at = move |y: f32| {
        if travel > 0.0 {
            (((y - track.top - thumb * 0.5) / travel).clamp(0.0, 1.0) * last as f32).round()
                as usize
        } else {
            0
        }
    };
    let (down, drag) = (state.clone(), state.clone());
    let track_hit = scrollbar::track(track)
        .key("settings-font-scrollbar-track")
        .event_policy(EventPolicy::INTERACTIVE)
        .on_pointer_down_with_button(move |cx, pointer, button| {
            if button == PointerButton::Left {
                down.run(Command::FontPickerScrollTo(row_at(pointer.point.y)));
                cx.stop_propagation();
            }
        });
    let thumb_hit = scrollbar::thumb(UiRect::new(
        track.left + scrollbar::INSET,
        thumb_top,
        track.right - scrollbar::INSET,
        thumb_top + thumb,
    ))
    .key("settings-font-scrollbar-thumb")
    .event_policy(EventPolicy::INTERACTIVE)
    .on_pointer_down_with_button(|cx, _, _| cx.stop_propagation())
    .on_pointer_drag(move |cx, pointer| {
        drag.run(Command::FontPickerScrollTo(row_at(pointer.point.y)));
        cx.stop_propagation();
    });
    group(track).child(track_hit).child(thumb_hit)
}

/// One line saying which font draws the text and which names are skipped;
/// `stack` is never empty.
fn status_line(rect: UiRect, stack: &[String]) -> Element {
    let installed: Vec<&str> = stack
        .iter()
        .map(String::as_str)
        .filter(|name| font_catalog::is_installed(name))
        .collect();
    let missing = stack.len() - installed.len();
    let (message, color) = if installed.is_empty() {
        (
            tr("None of these fonts is installed here. Text uses the built-in stack.").to_owned(),
            theme::c().warning,
        )
    } else if missing == 0 {
        (
            tr_with(
                "Drawing with {fonts}, then the built-in fonts.",
                &[("fonts", &installed.join(", then "))],
            ),
            theme::c().text_dim,
        )
    } else {
        (
            tr_with(
                "Drawing with {fonts}. {missing} not installed here and skipped.",
                &[
                    ("fonts", &installed.join(", then ")),
                    ("missing", &missing.to_string()),
                ],
            ),
            theme::c().warning,
        )
    };
    group(rect).child(text(
        rect,
        ellipsize(&message, rect.width().max(0.0), theme::SMALL + 1.0, 400),
        theme::sans(color, theme::SMALL + 1.0),
    ))
}
