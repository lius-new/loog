//! Bottom terminal panel backed by a real platform PTY.

use super::keys;

use super::bindings as commands;
use super::bindings::{
    Binding, Command, FrameRequest, SessionFrame as TerminalTab, Sessions, View as TerminalTabs,
};
use super::find;
use super::header;
use super::layout_binding::{FloatingTab, MapBinding, MapCommand};
use super::menu;
use super::state::TerminalTabMenuKind;
use super::strip;

use lgui::core::{
    CursorIcon, EventPolicy, IconStyle, PhysicalRect, Point, PointerButton, SemanticRole,
    Semantics, Signal, UiElement, UiEventKind, UiEventPayload, UiFocusHandle, UiId, UiScale,
    WheelUnit, clip,
};
use lgui::prelude::{
    Color, Element, TextAlign, UiRect, VisualStyle, component, group, panel, text,
};
use lgui::services::ServicesContextExt;
use unicode_segmentation::UnicodeSegmentation;

use crate::features::terminal::{SessionId, TerminalSnapshot};
use crate::features::terminal::{TerminalRun, TerminalSize};
use crate::ui::components::{scrollbar, tab_motion, tab_tooltip};
use crate::ui::editor::view::{scroll_from_thumb, thumb_geometry};
use crate::ui::fonts;
use crate::ui::tabs::{GAP as TAB_CONTENT_GAP, PAD as TAB_PAD, TEXT_MARGIN, ellipsize, measure};
use crate::ui::terminal::layout_binding::StripDrag;
use crate::ui::terminal::state::SelectionDrag;
use crate::ui::theme;

mod geometry;
pub(crate) use self::geometry::*;
mod panel;
pub(crate) use self::panel::*;
mod screen;
pub(crate) use self::screen::*;
mod session;
pub(crate) use self::session::*;
mod shells;
pub(crate) use self::shells::*;
mod tabs;
pub(crate) use self::tabs::*;
mod thumb;
use self::thumb::*;
const HEADER_H: f32 = theme::TABS_H;
/// How much wider the search button's box is on its right than the other tools'.
const SEARCH_BOX_EXTRA: f32 = 2.0;
/// Narrowest header that still shows the maximize and collapse group.
const PANEL_TOOLS_MIN_W: f32 = 640.0;
/// Status glyph at the start of a session tab, and its gap to the name.
const GLYPH: f32 = 14.0;
const GLYPH_GAP: f32 = 6.0;
/// Room before the first session tab and between tabs. Each tab is a rounded
/// block, so neighbours need space between them; a split group's members are
/// joined by a line across that space.
pub(crate) const TAB_STRIP_PAD: f32 = 6.0;
pub(crate) const TAB_STRIP_GAP: f32 = 6.0;
/// A tab's rounded background is shorter than the strip, which stays the hit
/// area of the whole tab.
pub(crate) const TAB_BLOCK_H: f32 = 20.0;
pub(crate) const TAB_BLOCK_RADIUS: f32 = 5.0;
/// Opacity of an unselected, unhovered tab's block.
pub(crate) const TAB_BLOCK_REST_ALPHA: u8 = 110;
const BODY_PAD_X: f32 = 12.0;
/// The right edge is nearly flush: the overlay scrollbar draws over the text
/// instead of reserving columns, as in the editor.
const BODY_PAD_RIGHT: f32 = 0.0;
const BODY_PAD_Y: f32 = 6.0;
const RESIZE_HIT_H: f32 = 8.0;

/// Observe the whole window so leaving a session also hides its scrollbar.
pub(crate) fn track_hover(
    root: Element,
    state: Binding,
    sessions: Vec<(SessionId, UiRect)>,
) -> Element {
    root.on_event_capture(UiEventKind::PointerMove, move |_, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            let hovered = sessions
                .iter()
                .find(|(_, rect)| rect.contains(pointer.point))
                .map(|(id, _)| *id);
            state.ui.try_update(|ui| {
                let changed = ui.hovered_terminal != hovered;
                ui.hovered_terminal = hovered;
                changed
            });
        }
    })
}

pub(crate) fn terminal_cell_width() -> f32 {
    fonts::terminal().char_w
}

pub(crate) fn terminal_line_h() -> f32 {
    fonts::terminal().line_h
}

pub(crate) fn icon(id: &'static str, key: &'static str, rect: UiRect, color: Color) -> Element {
    Element::new(move |cx| UiElement::icon(cx.id, rect, key).icon_style(IconStyle::new(color)))
        .key(id)
}

pub(crate) fn pty_size(rect: UiRect) -> TerminalSize {
    pty_size_for_body(UiRect::new(
        rect.left,
        rect.top + HEADER_H,
        rect.right,
        rect.bottom,
    ))
}

pub(crate) fn terminal_cursor_rect(
    content: UiRect,
    cursor: (u16, u16),
    rows: u16,
    cols: u16,
) -> UiRect {
    let cell_width = terminal_cell_width();
    // vt100 keeps col == cols while a full line waits for the next character
    // to trigger wrapping. The visible cursor stays on the last cell meanwhile.
    let left = content.left + f32::from(cursor.1.min(cols.saturating_sub(1))) * cell_width;
    let top = content.top + f32::from(cursor.0.min(rows.saturating_sub(1))) * terminal_line_h();
    UiRect::new(
        left,
        top + 2.0,
        left + cell_width,
        top + terminal_line_h() - 2.0,
    )
}

pub(crate) fn resized_height(panel_bottom: f32, pointer_y: f32, max_height: f32) -> f32 {
    (panel_bottom - pointer_y).clamp(theme::TERMINAL_MIN_H, max_height)
}
/// The focusable surface that takes the terminal's text input.
fn terminal_surface(id: UiId, rect: UiRect, cursor_rect: UiRect) -> Element {
    Element::new(move |cx| {
        UiElement::panel(id, rect, VisualStyle::filled(theme::c().bg))
            .ime_cursor_rect(cursor_rect)
            .semantics(Semantics::new(SemanticRole::TextInput).name("Terminal"))
            .children(cx.children)
    })
    .event_policy(EventPolicy::INTERACTIVE)
}
