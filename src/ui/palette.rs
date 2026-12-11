//! Command palette: a card centered near the top of the window with a search
//! field over a short list of commands.
//!
//! The view draws a `Frame` the app prepares and reports what the user did as
//! a `Command`; it knows nothing about how commands are found or run.
use std::sync::Arc;

use lgui::core::{
    CursorIcon, EventPolicy, SemanticRole, Semantics, UiEventKind, UiEventPayload, UiFocusHandle,
    UiId, clip,
};
use lgui::prelude::{Color, Element, ShadowStyle, TextAlign, UiRect, VisualStyle, panel, text};

use crate::features::localization::{tr, tr_with};

use crate::ui::components::input::{
    self, AccessInputOptions, InputBinding, InputState, InputStyle,
};
use crate::ui::components::state_access::StateAccess;
use crate::ui::tabs::measure;
use crate::ui::theme;

const CARD_W: f32 = 620.0;
const SIDE_MARGIN: f32 = 12.0;
const QUERY_H: f32 = 40.0;
const ROW_H: f32 = 26.0;
const HEADER_H: f32 = 22.0;
const LIST_PAD: f32 = 4.0;
const EMPTY_H: f32 = 64.0;
const FOOT_H: f32 = 28.0;
const PAD_X: f32 = 14.0;
const GLYPH: f32 = 16.0;
const CHIP_H: f32 = 18.0;
/// How far each level of a tree is indented.
const INDENT: f32 = 14.0;
/// The size of a tree row's arrow.
const ARROW: f32 = 12.0;
/// The size of the mark that opens a row.
const ACTION: f32 = 16.0;
const ACTION_ICON: &str = "folder-opened";

/// One command in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Position among the matches, which is what `Command` refers to.
    pub index: usize,
    pub title: String,
    pub category: String,
    pub description: String,
    /// The key binding's keys, e.g. `Ctrl`, `Shift`, `P`.
    pub keys: Vec<String>,
    /// Characters of `title` the query matched.
    pub positions: Vec<usize>,
    pub selected: bool,
    pub extension: bool,
    /// A word at the row's end that stands in for the category and the keys.
    pub trailing: Option<String>,
    /// How far a tree row is indented.
    pub depth: u8,
    /// A tree row's arrow: some, and turned down when true.
    pub expanded: Option<bool>,
    /// A tree row's folder or file mark, in place of the category mark.
    pub icon: Option<crate::features::palette::RowIcon>,
    /// The hint of the mark shown at the row's end while the pointer is over it.
    pub action: Option<String>,
    pub dim: bool,
    /// Whether the pointer is over the row.
    pub hovered: bool,
}

/// What the field's end shows about the work behind the list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Activity {
    #[default]
    Idle,
    Busy,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Header(String),
    Item(Item),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// The visible part of the list.
    pub rows: Vec<Row>,
    /// `3 / 22`, or `0` when nothing matches.
    pub position: String,
    /// The query that matched nothing.
    pub empty: Option<String>,
    /// What the empty field asks for: commands, themes.
    pub placeholder: String,
    /// Short labels before the field, the steps already taken.
    pub tags: Vec<String>,
    pub activity: Activity,
    /// Whether the field holds no text, so the placeholder shows.
    pub input_empty: bool,
}

pub enum Command {
    Close,
    /// Pointer over the match at this position.
    Hover(usize),
    /// The pointer is over none of the rows.
    Unhover,
    /// Choose the match at this position.
    Run(usize),
    /// The mark at the end of the match at this position was clicked.
    Action(usize),
    /// Wheel step: `true` moves down.
    Scroll(bool),
}

#[derive(Clone)]
pub struct Binding {
    input: StateAccess<InputState>,
    read: Arc<dyn Fn() -> Frame + Send + Sync>,
    execute: Arc<dyn Fn(Command) + Send + Sync>,
}

impl Binding {
    pub fn new(
        input: StateAccess<InputState>,
        read: impl Fn() -> Frame + Send + Sync + 'static,
        execute: impl Fn(Command) + Send + Sync + 'static,
    ) -> Self {
        Self {
            input,
            read: Arc::new(read),
            execute: Arc::new(execute),
        }
    }

    pub fn frame(&self) -> Frame {
        (self.read)()
    }

    pub fn run(&self, command: Command) {
        (self.execute)(command);
    }
}

/// `a` with `amount` (0..=1) of `b` mixed in.
pub(crate) fn mix(a: Color, b: Color, amount: f32) -> Color {
    let channel = |shift: u32| {
        let from = ((a.0 >> shift) & 0xff) as f32;
        let to = ((b.0 >> shift) & 0xff) as f32;
        (from + (to - from) * amount).round() as u32
    };
    Color((channel(16) << 16) | (channel(8) << 8) | channel(0))
}

/// A color for a category, the same every time.
fn category_color(category: &str) -> Color {
    let palette = theme::c();
    let choices = [
        palette.accent,
        Color(palette.ansi[4]),
        Color(palette.ansi[5]),
        Color(palette.ansi[3]),
        Color(palette.ansi[2]),
        Color(palette.ansi[6]),
    ];
    let sum: usize = category.bytes().map(usize::from).sum();
    choices[sum % choices.len()]
}

/// Width of `prefix` in the interface font. Measured against a trailing
/// letter, because shaping drops trailing spaces and measures "" unreliably.
fn advance(prefix: &str) -> f32 {
    if prefix.is_empty() {
        return 0.0;
    }
    measure(&format!("{prefix}x"), theme::UI_SIZE, 400) - measure("x", theme::UI_SIZE, 400)
}

fn row_height(row: &Row) -> f32 {
    match row {
        Row::Header(_) => HEADER_H,
        Row::Item(_) => ROW_H,
    }
}

fn centered(color: Color, size: f32, weight: i32) -> lgui::prelude::TextStyle {
    let mut style = theme::mono(color, size);
    style.weight = weight;
    style.align = TextAlign::Center;
    style
}

/// A key as a small bordered cap, ending at `right`. Returns its left edge.
fn key_cap(card: Element, label: &str, right: f32, middle: f32) -> (Element, f32) {
    let width = (measure(label, theme::SMALL, 400) + 10.0).max(CHIP_H);
    let rect = UiRect::new(
        right - width,
        middle - CHIP_H / 2.0,
        right,
        middle + CHIP_H / 2.0,
    );
    let cap = theme::bordered(rect, theme::c().surface, theme::c().border, 4.0, 1.0).child(text(
        rect,
        label.to_owned(),
        centered(theme::c().text_muted, theme::SMALL, 400),
    ));
    (card.child(cap), rect.left)
}

fn item_row(rect: UiRect, item: &Item, state: &Binding) -> Element {
    let palette = theme::c();
    let hover = state.clone();
    let run = state.clone();
    let index = item.index;
    let mut row = panel(
        rect,
        if item.selected {
            VisualStyle::filled(palette.selection)
        } else {
            VisualStyle::default()
        },
    )
    .event_policy(EventPolicy::INTERACTIVE)
    .cursor(CursorIcon::Pointer)
    .semantics(Semantics::new(SemanticRole::MenuItem).name(item.title.clone()))
    .on_event(UiEventKind::PointerMove, move |cx, _payload| {
        hover.run(Command::Hover(index));
        // The backdrop clears the hover when the pointer is over no row.
        cx.stop_propagation();
    })
    .on_click(move || run.run(Command::Run(index)));
    if item.selected {
        row = row.child(panel(
            UiRect::new(
                rect.left,
                rect.top + 3.0,
                rect.left + 2.0,
                rect.bottom - 3.0,
            ),
            VisualStyle::filled(palette.accent).radius(1.0),
        ));
    }

    let tree_row = item.icon.is_some();
    let (row, glyph) = row_glyph(row, rect, item);

    // The mark that opens the row, only under the pointer; it takes the row's end.
    let middle = (rect.top + rect.bottom) / 2.0;
    let (mut row, mut right) = row_action(row, rect, item, state);

    // Keys, or the category when the command has none.
    if item.keys.is_empty() && !(tree_row && item.trailing.is_none()) {
        let label = match &item.trailing {
            Some(word) => word.as_str(),
            None if item.extension => tr("Extension"),
            None => item.category.as_str(),
        };
        let width = measure(label, theme::SMALL, 400) + 4.0;
        let color = if item.extension {
            palette.accent
        } else {
            palette.text_faint
        };
        row = row.child(text(
            UiRect::new(right - width, rect.top, right, rect.bottom),
            label.to_owned(),
            theme::mono_right(color, theme::SMALL),
        ));
        right -= width + 10.0;
    } else if !item.keys.is_empty() {
        for key in item.keys.iter().rev() {
            let (next, left) = key_cap(row, key, right, middle);
            row = next;
            right = left - 3.0;
        }
        right -= 7.0;
    }

    // The title, with the characters the query matched drawn apart.
    let left = glyph.right + 10.0;
    row = title_runs(row, rect, item, left, right);

    // What it does, in what room is left.
    let note_left = left + measure(&item.title, theme::UI_SIZE, 400) + 12.0;
    if note_left + 24.0 < right {
        row = row.child(text(
            UiRect::new(note_left, rect.top, right, rect.bottom),
            item.description.clone(),
            theme::mono(palette.text_faint, theme::SMALL + 1.0),
        ));
    }
    row
}

/// A tree row is indented, has an arrow when it can open, and wears the mark of a folder or a file; every other row wears its category mark.
fn row_glyph(mut row: Element, rect: UiRect, item: &Item) -> (Element, UiRect) {
    let palette = theme::c();
    let index = item.index;
    // A tree row is indented, has an arrow when it can open, and wears the mark of a
    // folder or a file; every other row wears its category mark.
    let tree_row = item.icon.is_some();
    let indent = f32::from(item.depth) * INDENT;
    let mut glyph_left = rect.left + PAD_X + indent;
    if tree_row {
        if let Some(open) = item.expanded {
            let arrow = UiRect::new(
                glyph_left,
                rect.top + (ROW_H - ARROW) / 2.0,
                glyph_left + ARROW,
                rect.top + (ROW_H + ARROW) / 2.0,
            );
            row = row.child(crate::ui::tabs::icon(
                UiId::owned(format!("palette.arrow.{index}")),
                if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                arrow,
                palette.text_dim,
            ));
        }
        glyph_left += ARROW + 6.0;
    }
    let glyph = UiRect::new(
        glyph_left,
        rect.top + (ROW_H - GLYPH) / 2.0,
        glyph_left + GLYPH,
        rect.top + (ROW_H + GLYPH) / 2.0,
    );
    if let Some(kind) = item.icon {
        use crate::features::palette::RowIcon;
        let key = match kind {
            RowIcon::Folder if item.expanded == Some(true) => {
                crate::ui::file_icons::FOLDER_OPEN_ICON
            }
            RowIcon::Folder => crate::ui::file_icons::FOLDER_ICON,
            RowIcon::File => crate::ui::file_icons::icon_for_file(&item.title),
        };
        let color = if item.dim {
            palette.text_faint
        } else {
            palette.text_muted
        };
        row = row.child(crate::ui::tabs::icon(
            UiId::owned(format!("palette.icon.{index}")),
            key,
            glyph,
            color,
        ));
    } else {
        // Everything an extension supplies wears the extension mark, whatever group it is in.
        let mark = if item.extension {
            tr("Extension")
        } else {
            item.category.as_str()
        };
        let tint = category_color(mark);
        let initial = mark
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_default();
        row = row.child(
            panel(
                glyph,
                VisualStyle::filled(mix(palette.surface, tint, 0.16)).radius(4.0),
            )
            .child(text(glyph, initial, centered(tint, theme::SMALL, 700))),
        );
    }
    (row, glyph)
}

/// The mark that opens the row, only under the pointer; it takes the row's end.
fn row_action(mut row: Element, rect: UiRect, item: &Item, state: &Binding) -> (Element, f32) {
    let palette = theme::c();
    let index = item.index;
    let middle = (rect.top + rect.bottom) / 2.0;
    let mut right = rect.right - PAD_X;
    if item.hovered && item.action.is_some() {
        let mark = UiRect::new(
            right - ACTION,
            middle - ACTION / 2.0,
            right,
            middle + ACTION / 2.0,
        );
        let act = state.clone();
        row = row.child(
            panel(mark, VisualStyle::default())
                .event_policy(EventPolicy::INTERACTIVE)
                .cursor(CursorIcon::Pointer)
                .semantics(
                    Semantics::new(SemanticRole::Button)
                        .name(item.action.clone().unwrap_or_default()),
                )
                .on_event(UiEventKind::Click, move |cx, _payload| {
                    act.run(Command::Action(index));
                    cx.stop_propagation();
                })
                .child(crate::ui::tabs::icon(
                    UiId::owned(format!("palette.action.{index}")),
                    ACTION_ICON,
                    mark,
                    palette.accent,
                )),
        );
        right -= ACTION + 8.0;
    }
    (row, right)
}

/// The title, with the characters the query matched drawn apart.
fn title_runs(mut row: Element, rect: UiRect, item: &Item, left: f32, right: f32) -> Element {
    let palette = theme::c();
    let base = if item.dim {
        palette.text_faint
    } else if item.selected {
        palette.text_bright
    } else {
        palette.text_soft
    };
    let chars: Vec<char> = item.title.chars().collect();
    let mut start = 0;
    while start < chars.len() {
        let matched = item.positions.contains(&start);
        let mut end = start;
        while end < chars.len() && item.positions.contains(&end) == matched {
            end += 1;
        }
        let before: String = chars[..start].iter().collect();
        let run: String = chars[start..end].iter().collect();
        let x = left + advance(&before);
        let style = if matched {
            theme::mono_bold(palette.accent, theme::UI_SIZE)
        } else {
            theme::mono(base, theme::UI_SIZE)
        };
        // Each run is left-aligned from `x`; the box runs on to the keys so
        // that a width estimate slightly short of the real glyphs never hides it.
        row = row.child(text(
            UiRect::new(x, rect.top, right.max(x + 1.0), rect.bottom),
            run,
            style,
        ));
        start = end;
    }
    row
}

pub fn render(
    viewport: UiRect,
    state: Binding,
    input_focus: UiFocusHandle,
    input_id: UiId,
) -> Element {
    let palette = theme::c();
    let frame = state.frame();
    let list_h = if frame.rows.is_empty() {
        EMPTY_H
    } else {
        LIST_PAD * 2.0 + frame.rows.iter().map(row_height).sum::<f32>()
    };
    let card_h = QUERY_H + 1.0 + list_h + FOOT_H;
    let card_w = CARD_W.min((viewport.width() - SIDE_MARGIN * 2.0).max(0.0));
    let left = viewport.left + (viewport.width() - card_w) / 2.0;
    let top = (viewport.top + viewport.height() * 0.13).max(viewport.top + 36.0);
    let top = top.min((viewport.bottom - card_h - SIDE_MARGIN).max(viewport.top));
    let card = UiRect::new(left, top, left + card_w, top + card_h);

    // Invisible backdrop: a press outside the card closes the palette.
    let overlay = backdrop(viewport, card, &state);

    let mut surface = card_surface(card, &state);

    // Search field: a prompt, the text, and where the selection stands.
    let query = UiRect::new(
        card.left + 1.0,
        card.top + 1.0,
        card.right - 1.0,
        card.top + QUERY_H,
    );
    let (next, count_w) = query_prompt(surface, query, &frame);
    surface = next;
    let (next, field_left) = query_tags(surface, query, &frame);
    surface = next;
    let (next, field_right) = query_activity(surface, query, &frame, count_w);
    surface = next;
    let field = UiRect::new(
        field_left,
        query.top + 2.0,
        field_right.max(field_left),
        query.bottom - 2.0,
    );
    if frame.input_empty {
        surface = surface.child(text(
            UiRect::new(field.left + 4.0, field.top, field.right, field.bottom),
            frame.placeholder.clone(),
            theme::mono(palette.text_faint, theme::UI_SIZE + 1.0),
        ));
    }
    surface = surface.child(input::render_access(
        field,
        input_id,
        input_focus,
        InputBinding::new_access(state.input.clone(), |input| input, |input| input),
        AccessInputOptions {
            label: tr("Command"),
            placeholder: "",
            style: InputStyle {
                text: theme::mono(palette.text_bright, theme::UI_SIZE + 1.0),
                placeholder: theme::mono(palette.text_faint, theme::UI_SIZE + 1.0),
                caret: palette.accent,
                // The row highlight is too close to the card's own color to read as a selection.
                selection: mix(palette.surface, palette.accent, 0.45),
            },
            on_submit: None,
            on_cancel: None,
            on_blur: None,
        },
    ));
    surface = surface.child(panel(
        UiRect::new(
            card.left + 1.0,
            query.bottom,
            card.right - 1.0,
            query.bottom + 1.0,
        ),
        VisualStyle::filled(palette.border),
    ));

    surface = list_section(surface, card, query, list_h, &frame, &state);

    surface = footer(card, surface);
    overlay.child(surface)
}

/// Invisible backdrop: a press outside the card closes the palette.
fn backdrop(viewport: UiRect, card: UiRect, state: &Binding) -> Element {
    let close = state.clone();
    let leave = state.clone();

    panel(viewport, VisualStyle::default())
        .event_policy(EventPolicy::INTERACTIVE)
        .on_pointer_down_with_button(move |_cx, pointer, _button| {
            if !card.contains(pointer.point) {
                close.run(Command::Close);
            }
        })
        // A row stops its own pointer moves; any that reach here are over no row.
        .on_event(UiEventKind::PointerMove, move |_cx, _payload| {
            leave.run(Command::Unhover);
        })
}

/// The card itself; the wheel scrolls the list.
fn card_surface(card: UiRect, state: &Binding) -> Element {
    let palette = theme::c();
    let wheel = state.clone();

    theme::bordered(card, palette.surface, palette.border, 8.0, 1.0)
        .shadow(
            ShadowStyle::new(Color::BLACK)
                .alpha(palette.shadow_alpha)
                .offset(0.0, 2.0)
                .blur(3.0),
        )
        .event_policy(EventPolicy::INTERACTIVE)
        .on_event(UiEventKind::Wheel, move |cx, payload| {
            if let UiEventPayload::Wheel { delta } = payload {
                wheel.run(Command::Scroll(delta.y < 0.0));
                cx.stop_propagation();
            }
        })
}

/// The prompt mark and the position count at the ends of the field.
fn query_prompt(mut surface: Element, query: UiRect, frame: &Frame) -> (Element, f32) {
    let palette = theme::c();
    surface = surface.child(crate::ui::tabs::icon(
        UiId::new("palette.prompt"),
        "command",
        theme::icon_rect(UiRect::new(
            query.left + PAD_X,
            query.top,
            query.left + PAD_X + theme::ICON_SIZE,
            query.bottom,
        )),
        palette.accent,
    ));
    // An empty text measures unreliably, so a session without a count draws none. The mark of
    // work in progress or of a failure takes the count's place at the end of the field.
    let show_count = !frame.position.is_empty() && frame.activity == Activity::Idle;
    let count_w = if show_count {
        measure(&frame.position, theme::SMALL, 400) + 4.0
    } else {
        0.0
    };
    if show_count {
        surface = surface.child(text(
            UiRect::new(
                query.right - PAD_X - count_w,
                query.top,
                query.right - PAD_X,
                query.bottom,
            ),
            frame.position.clone(),
            theme::mono_right(palette.text_dim, theme::SMALL),
        ));
    }
    (surface, count_w)
}

/// Steps already taken, drawn as small tags before the text.
fn query_tags(mut surface: Element, query: UiRect, frame: &Frame) -> (Element, f32) {
    let palette = theme::c();
    // Steps already taken, drawn as small tags before the text.
    let mut field_left = query.left + PAD_X + theme::ICON_SIZE + 8.0;
    for tag in &frame.tags {
        let width = measure(tag, theme::SMALL, 400) + 14.0;
        let rect = UiRect::new(
            field_left,
            query.top + (QUERY_H - CHIP_H) / 2.0,
            field_left + width,
            query.top + (QUERY_H + CHIP_H) / 2.0,
        );
        surface = surface.child(
            panel(
                rect,
                VisualStyle::filled(mix(palette.surface, palette.accent, 0.18)).radius(4.0),
            )
            .child(text(
                rect,
                tag.clone(),
                centered(
                    mix(palette.text_bright, palette.accent, 0.4),
                    theme::SMALL,
                    400,
                ),
            )),
        );
        field_left = rect.right + 6.0;
    }
    (surface, field_left)
}

/// The work behind the list: a turning mark while it runs, a cross when it failed.
fn query_activity(
    mut surface: Element,
    query: UiRect,
    frame: &Frame,
    count_w: f32,
) -> (Element, f32) {
    let palette = theme::c();
    // The work behind the list: a turning mark while it runs, a cross when it failed.
    let mut field_right = query.right - PAD_X - count_w - 8.0;
    if frame.activity != Activity::Idle {
        let mark = UiRect::new(
            query.right - PAD_X - GLYPH,
            query.top + (QUERY_H - GLYPH) / 2.0,
            query.right - PAD_X,
            query.top + (QUERY_H + GLYPH) / 2.0,
        );
        surface = surface.child(if frame.activity == Activity::Busy {
            crate::ui::components::loading_indicator::render(
                mark,
                palette.accent,
                "palette-busy".into(),
            )
        } else {
            // The same mark the status bar uses for a service that failed.
            crate::ui::tabs::icon(
                UiId::new("palette.failed"),
                crate::ui::statusbar::ERROR_ICON,
                mark,
                palette.error,
            )
        });
        field_right = mark.left - 8.0;
    }
    (surface, field_right)
}

/// The result list, or the message for no results.
fn list_section(
    mut surface: Element,
    card: UiRect,
    query: UiRect,
    list_h: f32,
    frame: &Frame,
    state: &Binding,
) -> Element {
    let palette = theme::c();
    // The list.
    let list = UiRect::new(
        card.left + 1.0,
        query.bottom + 1.0,
        card.right - 1.0,
        query.bottom + 1.0 + list_h,
    );
    if let Some(query) = &frame.empty {
        let message = if query.is_empty() {
            tr("No commands").to_owned()
        } else {
            tr_with("No commands match \"{query}\"", &[("query", query)])
        };
        surface = surface.child(text(
            UiRect::new(list.left + PAD_X, list.top, list.right - PAD_X, list.bottom),
            message,
            theme::mono(palette.text_dim, theme::UI_SIZE),
        ));
    } else {
        let mut rows = clip(list, 0.0, 0.0);
        let mut y = list.top + LIST_PAD;
        for row in &frame.rows {
            let height = row_height(row);
            let rect = UiRect::new(list.left, y, list.right, y + height);
            match row {
                Row::Header(label) => {
                    rows = rows.child(text(
                        UiRect::new(
                            rect.left + PAD_X,
                            rect.top + 4.0,
                            rect.right - PAD_X,
                            rect.bottom,
                        ),
                        label.to_uppercase(),
                        theme::mono_bold(palette.text_faint, theme::SMALL).tracking(0.8),
                    ));
                }
                Row::Item(item) => rows = rows.child(item_row(rect, item, state)),
            }
            y += height;
        }
        surface = surface.child(rows);
    }
    surface
}

/// Footer hints.
fn footer(card: UiRect, mut surface: Element) -> Element {
    let palette = theme::c();
    // Footer hints.
    let foot = UiRect::new(
        card.left + 1.0,
        card.bottom - FOOT_H,
        card.right - 1.0,
        card.bottom - 1.0,
    );
    surface = surface.child(panel(
        UiRect::new(foot.left, foot.top, foot.right, foot.top + 1.0),
        VisualStyle::filled(palette.border),
    ));
    surface = surface.child(text(
        UiRect::new(foot.left + PAD_X, foot.top, foot.right - PAD_X, foot.bottom),
        "↑ ↓ Select    Tab Complete    Enter Run    Esc Close",
        theme::mono(palette.text_dim, theme::SMALL),
    ));
    surface
}
