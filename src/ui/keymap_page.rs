//! Keymap page shown in its own editor tab: every action with its key
//! bindings and a search box that can also record keystrokes.
//!
//! Bindings are changed in place: a row's tools record a new keystroke for it,
//! take it away or undo the changes. Each change is written to `keymap.json`,
//! which reloads at once.

use lgui::core::{
    CursorIcon, EventPolicy, UiElement, UiEventKind, UiFocusHandle, UiId, WheelUnit, clip,
};
use lgui::prelude::{Element, UiRect, VisualStyle, group, panel, text};

use crate::features::keys::actions::{ACTIONS, Action};
use crate::features::keys::chord::Keystroke;
use crate::features::keys::edit::{self, Row};
use crate::features::keys::rules::Keymap;
use crate::features::localization::{tr, tr_dynamic, tr_with};
use crate::ui::components::input::{self, AccessInputOptions, InputBinding, InputStyle};
use crate::ui::components::scrollbar;
use crate::ui::drawer::drawer_icon;
use crate::ui::keymap_binding::{Binding, Command, Editing};
use crate::ui::tabs::{TEXT_MARGIN, measure};
use crate::ui::theme;
use std::sync::Arc;

const MAX_PAGE_W: f32 = 880.0;
const PAGE_PAD_X: f32 = 32.0;
const PAGE_PAD_TOP: f32 = 36.0;
const HEADER_H: f32 = 64.0;
const TOOLBAR_H: f32 = 30.0;
const TOOLBAR_GAP: f32 = 16.0;
const ROW_H: f32 = 28.0;
/// The line under the row being edited, which says what its keystroke collides with.
const NOTE_H: f32 = 24.0;
const TOOL_W: f32 = 22.0;
const RECORD_W: f32 = 28.0;
const SCROLL_STEP: f32 = 24.0;
/// Column starts and widths as fractions of the table width.
const COLUMNS: [(f32, f32); 4] = [(0.0, 0.40), (0.40, 0.22), (0.62, 0.28), (0.90, 0.10)];

/// One line of the shortcut table.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ShortcutRow {
    action: String,
    description: &'static str,
    keys: String,
    /// Where the keys apply, as the page shows it.
    context: String,
    /// The title of the layer the binding comes from.
    source: String,
    /// The binding is the user's own.
    user: bool,
    keystrokes: Vec<Keystroke>,
    /// What changing the row edits; `None` for an action that needs an argument.
    edit: Option<Row>,
    /// Whether the user changed something about this action that can be undone.
    resettable: bool,
    /// Another action has the same keys in the same context.
    conflict: bool,
    /// The searchable text of the row, lowercase, built once with the row.
    haystack: String,
}

impl ShortcutRow {
    /// Whether every whitespace-separated term of `query` appears somewhere
    /// in the row, ignoring case.
    fn matches(&self, query: &str) -> bool {
        self.matches_terms(&terms(query))
    }

    fn matches_terms(&self, terms: &[String]) -> bool {
        terms
            .iter()
            .all(|term| self.haystack.contains(term.as_str()))
    }
}

/// The rows of `keymap`, rebuilt only when the keymap itself is replaced: building
/// them walks every binding, and the page draws a frame for each scroll step.
fn cached_rows(keymap: &Arc<Keymap>) -> Arc<Vec<ShortcutRow>> {
    type Cached = Option<(Arc<Keymap>, Arc<Vec<ShortcutRow>>)>;
    static CACHE: std::sync::Mutex<Cached> = std::sync::Mutex::new(None);
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((owner, rows)) = cache.as_ref() {
        if Arc::ptr_eq(owner, keymap) {
            return rows.clone();
        }
    }
    let rows = Arc::new(shortcut_rows(keymap));
    *cache = Some((keymap.clone(), rows.clone()));
    rows
}

/// The lowercase whitespace-separated terms of a search.
fn terms(query: &str) -> Vec<String> {
    query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// Every action in catalog order with each of its active bindings; actions
/// without a binding get one row so they stay discoverable.
fn shortcut_rows(keymap: &Keymap) -> Vec<ShortcutRow> {
    let lower = edit::lower(keymap);
    let built_in: std::collections::HashSet<Action> = lower
        .listed()
        .into_iter()
        .filter_map(|at| lower.entry(at).action)
        .collect();
    // One pass over the entries, not one per action: a keymap can hold tens of
    // thousands of them.
    let mut by_action: std::collections::HashMap<&'static str, Vec<_>> = Default::default();
    for at in keymap.listed() {
        if let Some(action) = keymap.entry(at).action {
            by_action.entry(action.name()).or_default().push(at);
        }
    }
    let mut rows = Vec::new();
    for meta in ACTIONS {
        let start = rows.len();
        for &at in by_action
            .get(meta.name)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let entry = keymap.entry(at);
            let Some(bound) = entry.action else {
                continue;
            };
            let action = match bound {
                Action::ActivateItem(index) => format!("{} {index}", meta.name),
                Action::VimKeys(keys) => format!("{} {}", meta.name, keys.keys()),
                Action::RunExtension(command) | Action::ExtensionKey(command) => {
                    format!("{} {}", meta.name, command.id())
                }
                _ => meta.name.to_owned(),
            };
            let Some(row) = Row::of(keymap, at) else {
                continue;
            };
            rows.push(ShortcutRow {
                action,
                description: meta.description,
                keys: Keystroke::sequence_label(&entry.keys),
                context: row.place.to_string(),
                source: keymap.layer_info(at).title.clone(),
                user: row.is_user(),
                keystrokes: entry.keys.clone(),
                resettable: row.is_user(),
                edit: Some(row),
                conflict: false,
                haystack: String::new(),
            });
        }
        if rows.len() == start {
            let action = Action::from_name(meta.name).ok();
            rows.push(ShortcutRow {
                action: meta.name.to_owned(),
                description: meta.description,
                keys: "—".to_owned(),
                context: String::new(),
                source: String::new(),
                user: false,
                keystrokes: Vec::new(),
                edit: action.map(|action| Row {
                    action,
                    place: edit::default_place(action, &lower),
                    keys: Vec::new(),
                    layer: lower
                        .layers()
                        .first()
                        .map(|layer| layer.info.id.clone())
                        .unwrap_or_default(),
                }),
                // Built-in keys the user switched off come back.
                resettable: action.is_some_and(|action| built_in.contains(&action)),
                conflict: false,
                haystack: String::new(),
            });
        }
    }
    // A row collides when another action has the same keys in the same place.
    let mut owners: std::collections::HashMap<(&[Keystroke], &str), (&str, bool)> =
        Default::default();
    for row in &rows {
        if row.keystrokes.is_empty() {
            continue;
        }
        let slot = owners
            .entry((&row.keystrokes, &row.context))
            .or_insert((&row.action, false));
        if slot.0 != row.action {
            slot.1 = true;
        }
    }
    let marks = rows
        .iter()
        .map(|row| {
            !row.keystrokes.is_empty()
                && owners[&(row.keystrokes.as_slice(), row.context.as_str())].1
        })
        .collect::<Vec<_>>();
    for (row, conflict) in rows.iter_mut().zip(marks) {
        row.conflict = conflict;
        row.haystack = format!(
            "{} {} {} {} {}",
            row.description, row.action, row.keys, row.context, row.source
        )
        .to_lowercase();
    }
    rows
}

fn content_height(rows: usize, extra: f32) -> f32 {
    PAGE_PAD_TOP + HEADER_H + TOOLBAR_H + TOOLBAR_GAP + (rows + 2) as f32 * ROW_H + extra
}

/// `surface_id` is the surface id of the pane: the focused pane's carries the keyboard, so a
/// page opened where an editor had it keeps it instead of leaving the keys with nothing.
pub fn render(
    rect: UiRect,
    state: Binding,
    surface_id: UiId,
    search_id: UiId,
    search_focus: UiFocusHandle,
) -> Element {
    let app = state.frame();
    let ui = state.ui.get();
    let query = ui.search.text().to_owned();
    let all = cached_rows(&app.keymap);
    let recorded = ui.recording.then(|| ui.recorder.keys().to_vec());
    let words = terms(&query);
    let rows = all
        .iter()
        .filter(|row| match &recorded {
            Some(keys) => keys.is_empty() || row.keystrokes.starts_with(keys),
            None => row.matches_terms(&words),
        })
        .collect::<Vec<_>>();
    let editing = ui.editing.clone();
    let editing_at = editing.as_ref().and_then(|editing| {
        rows.iter()
            .position(|row| row.edit.as_ref() == Some(&editing.row))
    });
    let extra = if editing_at.is_some() { NOTE_H } else { 0.0 };
    let total = content_height(rows.len(), extra);
    let max_scroll = (total - rect.height()).max(0.0);
    let scroll_y = app.scroll.1.clamp(0.0, max_scroll);

    let page_w = (rect.width() - PAGE_PAD_X * 2.0).clamp(0.0, MAX_PAGE_W);
    let page_left = rect.left + (rect.width() - page_w) / 2.0;
    let page_right = page_left + page_w;
    let mut top = rect.top + PAGE_PAD_TOP - scroll_y;

    let wheel_state = state.clone();
    let hover_state = state.clone();
    let mut page = Element::new(move |cx| {
        UiElement::panel(surface_id.clone(), rect, VisualStyle::filled(theme::c().bg))
            .children(cx.children)
    })
    .event_policy(EventPolicy::INTERACTIVE)
    .on_wheel(move |cx, delta| {
        let step = match delta.unit {
            WheelUnit::Lines => delta.y * SCROLL_STEP * 3.0,
            WheelUnit::Pixels => delta.y,
        };
        wheel_state.run(Command::Scroll {
            delta: step,
            max: max_scroll,
        });
        cx.stop_propagation();
    })
    // Rows stop the moves over them, so this one means the pointer left the rows.
    .on_event(UiEventKind::PointerMove, move |_cx, _payload| {
        set_hover(&hover_state, None);
    });

    let mut content = group(rect);
    let title_w = measure(tr("Keymap"), 18.0, 700);
    content = content.child(text(
        UiRect::new(
            page_left,
            top,
            page_left + title_w + TEXT_MARGIN,
            top + 26.0,
        ),
        tr("Keymap"),
        theme::mono_bold(theme::c().text_bright, 18.0),
    ));
    let location = app.location;
    content = content.child(text(
        UiRect::new(page_left, top + 28.0, page_right, top + 48.0),
        location,
        theme::sans(theme::c().text_dim, theme::UI_SIZE),
    ));
    top += HEADER_H;

    // Toolbar: the search box across the full width.
    content = toolbar(
        content,
        page_left,
        page_right,
        top,
        &state,
        (search_focus, search_id),
    );
    top += TOOLBAR_H + TOOLBAR_GAP;

    content = content.child(table(
        UiRect::new(page_left, top, page_right, top),
        Table {
            rows: &rows,
            all: &all,
            view: rect,
            query: &query,
            recording: recorded.is_some(),
            editing: editing.as_ref(),
            hover: ui.hover,
            state: &state,
        },
    ));

    page = page.child(content);
    if let Some(thumb) = scrollbar::PageThumb::new(rect, total, scroll_y) {
        page = page.child(scrollbar_thumb(thumb, &state));
    }
    clip(rect, 0.0, 0.0).child(page)
}

/// The draggable thumb over the page's right edge; the track stays invisible.
fn scrollbar_thumb(thumb: scrollbar::PageThumb, state: &Binding) -> Element {
    let (down, drag, up) = (state.clone(), state.clone(), state.clone());
    thumb.element(
        "keymap-scrollbar-thumb",
        move |grab| down.ui.update(|ui| ui.scrollbar_grab = Some(grab)),
        move |y| {
            if let Some(grab) = drag.ui.get().scrollbar_grab {
                drag.run(Command::ScrollTo {
                    offset: thumb.scroll_at(y, grab),
                });
            }
        },
        move || up.ui.update(|ui| ui.scrollbar_grab = None),
    )
}

fn set_hover(state: &Binding, next: Option<usize>) {
    state.ui.try_update(move |ui| {
        if ui.hover == next {
            return false;
        }
        ui.hover = next;
        true
    });
}

/// The search box, across the full width. The box has the
/// record toggle at its right end; while it is on, the box shows the keystrokes
/// pressed instead of the text field.
fn toolbar(
    content: Element,
    page_left: f32,
    page_right: f32,
    top: f32,
    state: &Binding,
    (search_focus, search_id): (UiFocusHandle, UiId),
) -> Element {
    let c = theme::c();
    let ui = state.ui.get();
    let search = UiRect::new(page_left, top, page_right, top + TOOLBAR_H);
    let border = if ui.recording || ui.search.focused {
        c.accent
    } else {
        c.border
    };
    let record = UiRect::new(
        (search.right - RECORD_W - 1.0).max(search.left),
        search.top + 1.0,
        search.right - 1.0,
        search.bottom - 1.0,
    );
    let inner = UiRect::new(
        search.left + 4.0,
        search.top + 1.0,
        (record.left - 2.0).max(search.left + 4.0),
        search.bottom - 1.0,
    );
    let mut field = theme::bordered(search, c.surface, border, 4.0, 1.0);
    field = if ui.recording {
        let keys = ui.recorder.label();
        let (label, style) = if keys.is_empty() {
            (
                tr("Press desired key combination").to_owned(),
                theme::mono(c.text_faint, theme::SMALL),
            )
        } else {
            (keys, theme::mono_bold(c.accent, theme::SMALL))
        };
        field.child(text(
            UiRect::new(inner.left + 6.0, inner.top, inner.right, inner.bottom),
            label,
            style,
        ))
    } else {
        field.child(search_input(inner, state.clone(), search_focus, search_id))
    };
    let toggle = state.clone();
    field = field.child(icon_button(
        "keymap-record-keys".to_owned(),
        "menu-keyboard",
        record,
        ui.recording,
        move || toggle.run(Command::ToggleRecording),
    ));
    content.child(field)
}

/// A small icon button: dim, brighter under the pointer, accent while `active`.
/// It never fills its background.
fn icon_button(
    name: String,
    icon: &'static str,
    rect: UiRect,
    active: bool,
    click: impl Fn() + Send + Sync + 'static,
) -> Element {
    let icon_id = UiId::owned(format!("{name}-icon"));
    Element::new(move |cx| {
        let c = theme::c();
        let color = if active {
            c.accent
        } else if cx.context.interaction_flags(&cx.id).hovered {
            c.text
        } else {
            c.text_dim
        };
        let icon = cx.compile(drawer_icon(
            icon_id.clone(),
            icon,
            theme::icon_rect(rect),
            color,
        ));
        UiElement::panel(cx.id, rect, VisualStyle::default()).children([icon])
    })
    .key(name)
    .event_policy(EventPolicy::INTERACTIVE)
    .cursor(CursorIcon::Pointer)
    .on_click(click)
}

/// What the table needs besides its rows.
struct Table<'a> {
    rows: &'a [&'a ShortcutRow],
    /// The part of the screen the page shows; rows outside it are not built.
    view: UiRect,
    /// Every row, to find what a keystroke collides with.
    all: &'a [ShortcutRow],
    query: &'a str,
    recording: bool,
    editing: Option<&'a Editing>,
    hover: Option<usize>,
    state: &'a Binding,
}

fn table(area: UiRect, data: Table<'_>) -> Element {
    let Table {
        rows,
        view,
        all,
        query,
        recording,
        editing,
        hover,
        state,
    } = data;
    let c = theme::c();
    let width = area.width();
    let cell = |top: f32, column: usize| {
        let (start, span) = COLUMNS[column];
        UiRect::new(
            area.left + width * start,
            top,
            area.left + width * (start + span) - 8.0,
            top + ROW_H,
        )
    };
    let mut top = area.top;
    let mut table = group(UiRect::new(
        area.left,
        area.top,
        area.right,
        area.top + (rows.len() + 1) as f32 * ROW_H,
    ));
    let heading = theme::mono(c.text_dim, theme::SMALL).tracking(0.8);
    for (column, title) in [tr("COMMAND"), tr("KEYBINDING"), tr("WHEN"), tr("SOURCE")]
        .into_iter()
        .enumerate()
    {
        table = table.child(text(cell(top, column), title, heading));
    }
    table = table.child(crate::ui::components::divider::bottom(UiRect::new(
        area.left,
        top,
        area.right,
        top + ROW_H,
    )));
    top += ROW_H;

    if rows.is_empty() {
        let message = if recording {
            tr("Nothing is bound to these keys.").to_owned()
        } else {
            tr_with(
                "No actions or bindings match “{query}”.",
                &[("query", query)],
            )
        };
        table = table.child(text(
            UiRect::new(area.left, top, area.right, top + ROW_H),
            message,
            theme::sans(c.text_dim, theme::UI_SIZE),
        ));
    }
    for (index, row) in rows.iter().enumerate() {
        let editing_here = editing.filter(|editing| row.edit.as_ref() == Some(&editing.row));
        let height = ROW_H + if editing_here.is_some() { NOTE_H } else { 0.0 };
        // Only the rows near the screen become elements; the rest only add their height.
        if top + height < view.top - ROW_H * 4.0 || top > view.bottom + ROW_H * 4.0 {
            top += height;
            continue;
        }
        let shown = editing_here.is_some() || hover == Some(index);
        let rect = UiRect::new(area.left, top, area.right, top + height);
        let fill = if editing_here.is_some() {
            VisualStyle::filled(c.surface)
        } else if shown {
            VisualStyle::filled(c.active_line)
        } else {
            VisualStyle::default()
        };
        let hover_state = state.clone();
        let mut element = panel(rect, fill)
            .key(format!("keymap-row-{index}"))
            .event_policy(EventPolicy::INTERACTIVE)
            .on_event(UiEventKind::PointerMove, move |cx, _payload| {
                set_hover(&hover_state, Some(index));
                cx.stop_propagation();
            });

        // The tools of a row sit at the right end of its first column.
        let first = cell(top, 0);
        let mut tools = Vec::new();
        if shown {
            if let Some(edit) = &row.edit {
                let (icon, name) = if row.keystrokes.is_empty() {
                    ("plus", "add")
                } else {
                    ("keymap-edit", "edit")
                };
                tools.push((icon, name, Command::Edit(edit.clone())));
                if row.resettable {
                    tools.push(("discard", "reset", Command::Reset(edit.clone())));
                }
                if !row.keystrokes.is_empty() {
                    tools.push(("close", "unbind", Command::Unbind(edit.clone())));
                }
            }
        }
        let tools_left = first.right - tools.len() as f32 * TOOL_W;
        let description_right = if tools.is_empty() {
            first.right
        } else {
            tools_left - 4.0
        };
        element = element.child(text(
            UiRect::new(first.left, top, description_right, top + ROW_H),
            row.description,
            theme::sans(c.text, theme::UI_SIZE),
        ));
        for (slot, (icon, name, command)) in tools.into_iter().enumerate() {
            let left = tools_left + slot as f32 * TOOL_W;
            let state = state.clone();
            element = element.child(icon_button(
                format!("keymap-{name}-{index}"),
                icon,
                UiRect::new(left, top + 3.0, left + TOOL_W, top + ROW_H - 3.0),
                false,
                move || state.run(command.clone()),
            ));
        }

        let keys = cell(top, 1);
        if let Some(editing) = editing_here {
            let pending = editing.recorder.label();
            let (label, style) = if pending.is_empty() {
                (
                    tr("Press desired key combination").to_owned(),
                    theme::mono(c.text_faint, theme::SMALL),
                )
            } else {
                (pending, theme::mono_bold(c.accent, theme::SMALL))
            };
            let boxed = UiRect::new(keys.left, top + 3.0, keys.right, top + ROW_H - 3.0);
            element = element.child(theme::bordered(boxed, c.bg, c.accent, 4.0, 1.0).child(text(
                UiRect::new(boxed.left + 6.0, boxed.top, boxed.right - 4.0, boxed.bottom),
                label,
                style,
            )));
            element = element.child(text(
                UiRect::new(first.left, top + ROW_H, area.right, top + height),
                edit_note(row, editing, all),
                theme::sans(c.text_dim, theme::SMALL + 1.0),
            ));
        } else {
            let color = if row.keystrokes.is_empty() {
                c.text_ghost
            } else if row.user {
                c.accent
            } else {
                c.text_soft
            };
            element = element.child(text(
                keys,
                row.keys.clone(),
                theme::mono_bold(color, theme::SMALL),
            ));
            if row.conflict {
                let at = keys.left + measure(&row.keys, theme::SMALL, 700) + 10.0;
                element = element.child(text(
                    UiRect::new(at, top, at + 16.0, top + ROW_H),
                    "!",
                    theme::mono_bold(c.warning, theme::SMALL),
                ));
            }
            if let Some(edit) = &row.edit {
                // Clicking the keystroke starts changing it.
                let start = state.clone();
                let edit = edit.clone();
                element = element.child(
                    panel(
                        UiRect::new(keys.left, top, keys.right, top + ROW_H),
                        VisualStyle::default(),
                    )
                    .key(format!("keymap-keys-{index}"))
                    .event_policy(EventPolicy::INTERACTIVE)
                    .cursor(CursorIcon::Pointer)
                    .on_click(move || start.run(Command::Edit(edit.clone()))),
                );
            }
        }

        element = element
            .child(text(
                cell(top, 2),
                if row.context.is_empty() {
                    row.action.clone()
                } else {
                    format!("{} · {}", row.context, row.action)
                },
                theme::mono(c.text_muted, theme::SMALL),
            ))
            .child(text(
                cell(top, 3),
                tr_dynamic(&row.source),
                theme::mono(if row.user { c.accent } else { c.text_dim }, theme::SMALL),
            ))
            .child(panel(
                UiRect::new(area.left, top + height - 1.0, area.right, top + height),
                VisualStyle::filled(c.active_line),
            ));
        table = table.child(element);
        top += height;
    }
    table
}

/// The line under a row being edited: what to do, or what the keys collide with.
fn edit_note(row: &ShortcutRow, editing: &Editing, all: &[ShortcutRow]) -> String {
    let keys = editing.recorder.keys();
    if keys.is_empty() {
        return tr("Press the keystroke, then Enter to keep it or Esc to cancel. A second key within a second makes a sequence.").to_owned();
    }
    let label = editing.recorder.label();
    let others = |same_context: bool| {
        all.iter()
            .filter(|other| {
                other.keystrokes == keys
                    && other.action != row.action
                    && (other.context == editing.row.place.to_string()) == same_context
            })
            .map(|other| {
                if same_context {
                    other.description.to_owned()
                } else {
                    format!("{} ({})", other.description, other.context)
                }
            })
            .collect::<Vec<_>>()
    };
    let same = others(true);
    if !same.is_empty() {
        return tr_with(
            "{keys} already runs {actions} here. Enter keeps both; the one you write wins.",
            &[("keys", &label), ("actions", &same.join(", "))],
        );
    }
    let elsewhere = others(false);
    if !elsewhere.is_empty() {
        return tr_with(
            "{keys} also runs {actions}. The deeper context wins.",
            &[("keys", &label), ("actions", &elsewhere.join(", "))],
        );
    }
    tr("Not used anywhere else. Enter to keep it.").to_owned()
}

fn search_input(rect: UiRect, state: Binding, focus: UiFocusHandle, id: UiId) -> Element {
    let cancel = state.clone();
    input::render_access(
        rect,
        id,
        focus,
        InputBinding::new_access(state.ui, |ui| &ui.search, |ui| &mut ui.search),
        AccessInputOptions {
            label: tr("Filter key bindings"),
            placeholder: tr("Filter by action, keystroke or context"),
            style: InputStyle {
                text: theme::mono(theme::c().text, theme::SMALL),
                placeholder: theme::mono(theme::c().text_faint, theme::SMALL),
                caret: theme::c().text_faint,
                selection: theme::c().accent,
            },
            on_submit: None,
            on_cancel: Some(Arc::new(move || cancel.run(Command::ClearSearch))),
            on_blur: None,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::keys::active::builtin;
    use crate::features::keys::focus_path::VOCABULARY;
    use crate::features::keys::load::{Origin, base_layer, load, vim_layer};

    /// The built-in keymap with the user's file `source` above it.
    fn with_user(source: &str) -> Keymap {
        let user = load(source, Origin::User, &VOCABULARY).unwrap();
        assert!(user.problems.is_empty(), "{:?}", user.problems);
        Keymap::new(vec![base_layer(), vim_layer(), user.layer])
    }

    #[test]
    fn rows_list_every_action_and_reflect_overrides() {
        let rows = shortcut_rows(&builtin());
        for meta in ACTIONS {
            assert!(
                rows.iter().any(|row| row.action.starts_with(meta.name)),
                "{} is missing",
                meta.name
            );
        }
        assert!(rows.iter().any(|row| row.action == "pane.activate 7"));
        let unbound = rows
            .iter()
            .find(|row| row.action == "workspace.clone_repository")
            .unwrap();
        assert_eq!(unbound.keys, "—");

        let rows = shortcut_rows(&with_user(
            r#"{ "rules": [{ "scope": "editor",
                "bind": { "alt+r": "editor.redo" }, "unbind": ["mod+y"] }] }"#,
        ));
        let redo = rows
            .iter()
            .filter(|row| row.action == "editor.redo")
            .collect::<Vec<_>>();
        // Ctrl+Shift+Z stays, Ctrl+Y is switched off, Alt+R is the user's.
        assert_eq!(redo.len(), 2, "{redo:?}");
        assert!(
            redo.iter()
                .any(|row| row.user && row.source == "Your keymap")
        );
        assert!(redo.iter().all(|row| row.keys != "Ctrl+Y"));
    }

    #[test]
    fn filter_matches_every_term_across_columns() {
        let rows = shortcut_rows(&builtin());
        let undo = rows.iter().find(|row| row.action == "editor.undo").unwrap();
        assert!(undo.matches(""));
        assert!(undo.matches("UNDO"));
        assert!(undo.matches("editor undo"));
        assert!(undo.matches("loog"));
        assert!(!undo.matches("undo terminal"));
        let terminal = rows.iter().filter(|row| row.matches("terminal.")).count();
        assert!(terminal >= 3);
    }

    #[test]
    fn rows_know_what_editing_them_changes() {
        let rows = shortcut_rows(&builtin());
        let undo = rows.iter().find(|row| row.action == "editor.undo").unwrap();
        let edit = undo.edit.as_ref().expect("a plain action can be edited");
        assert_eq!(edit.action, Action::Undo);
        assert_eq!(edit.place.to_string(), "editor");
        assert!(!undo.resettable && !undo.conflict);

        let unbound = rows
            .iter()
            .find(|row| row.action == "workspace.clone_repository")
            .unwrap();
        let edit = unbound.edit.as_ref().unwrap();
        assert!(edit.keys.is_empty());
        assert!(!unbound.resettable);
    }

    #[test]
    fn user_rows_can_be_reset_and_switched_off_defaults_come_back() {
        let rows = shortcut_rows(&with_user(
            r#"{ "rules": [{ "scope": "editor",
                "bind": { "alt+r": "editor.undo" }, "unbind": ["mod+z"] }] }"#,
        ));
        let own = rows
            .iter()
            .find(|row| row.action == "editor.undo" && row.user)
            .unwrap();
        assert!(own.resettable);
        // Every built-in key of the action was kept apart from the one switched off.
        assert!(
            !rows
                .iter()
                .any(|row| row.action == "editor.undo" && row.keys == "Ctrl+Z")
        );
    }

    #[test]
    fn two_actions_on_the_same_keys_in_one_place_are_flagged() {
        let rows = shortcut_rows(&with_user(
            r#"{ "rules": [{ "scope": "editor", "bind": { "mod+z": "editor.redo" } }] }"#,
        ));
        // The key label depends on the platform (Ctrl+Z, Cmd+Z), so take it from the user's row.
        let own = rows
            .iter()
            .find(|row| row.action == "editor.redo" && row.user)
            .unwrap();
        let clashing = rows
            .iter()
            .filter(|row| row.keys == own.keys && row.context == "editor")
            .collect::<Vec<_>>();
        assert!(clashing.len() >= 2 && clashing.iter().all(|row| row.conflict));
    }
}
