//! The central code viewport: gutter, syntax-highlighted source, cursor and
//! editor-specific overlay scrollbars.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use lgui::core::{
    CursorIcon, EventPolicy, KeyState, PointerButton, SemanticRole, Semantics, UiElement,
    UiEventKind, UiEventPayload, UiFocusHandle, UiId, WheelUnit, clip,
};
use lgui::core::{PathStyle, Point, Stroke, UiPath, UiPathCommand, path};
use lgui::prelude::{Color, Element, UiRect, VisualStyle, group, panel, selection_region, text};
use lgui::text::{self, TextLayout, TextLayoutRequest};

use super::gutter;
use super::indent;
use super::projection;
use super::sticky;
use super::syntax;
use crate::domain::identity::PaneId;
use crate::domain::line_change::LineChange;
use crate::features::git::conflict::{ConflictPart, ConflictRegion, Resolution};
use crate::features::language_service::diagnostics::{Diagnostic, Severity};
use crate::ui::editor_binding::{
    Binding, Event, HoverAction, PeekPlacement, ViewDocument, ViewState,
};
use crate::ui::fonts;
use crate::ui::git::action_button;
use crate::ui::theme;
use lgui::ServicesContextExt as _;
use loog_editor_core::text::{DisplayMap, Editor, TextBuffer};
use loog_editor_core::vim::CursorShape;

pub(crate) use crate::ui::components::scrollbar::SIZE as SCROLLBAR_SIZE;
use crate::ui::components::scrollbar::{
    MIN_THUMB_LENGTH, square_thumb as scrollbar_thumb, track as scrollbar_track,
};
pub(super) const TRAILING_CODE_SPACE: f32 = 32.0;
/// The shortest change mark on the scrollbar, so one line stays visible.
const MIN_MARK_LENGTH: f32 = 3.0;

pub(crate) use crate::ui::editor_binding::Metrics as ScrollMetrics;

pub(crate) use crate::ui::editor_binding::OverviewMark;

/// The overview ruler marks of a file's Git `changes`, keyed by 1-based
/// line; adjacent lines with the same change form one mark.
pub(crate) fn change_marks(
    changes: &BTreeMap<usize, LineChange>,
    line_count: usize,
) -> Vec<OverviewMark> {
    let mut marks: Vec<(usize, usize, LineChange)> = Vec::new();
    for (&line, &change) in changes {
        let line = line.clamp(1, line_count.max(1));
        match marks.last_mut() {
            Some((_, end, last)) if *last == change && *end + 1 >= line => *end = line,
            _ => marks.push((line, line, change)),
        }
    }
    marks
        .into_iter()
        .map(|(first, last, change)| OverviewMark {
            first: first - 1,
            lines: last + 1 - first,
            change,
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ThumbGeometry {
    pub(crate) start: f32,
    pub(crate) length: f32,
}

mod card;
mod code;
mod frame;
mod geometry;
mod hit;
mod hover;
mod marks;
mod pinned;
mod rulers;
mod scrollbar;
mod text_layout;
pub(crate) use self::{
    card::*, geometry::*, hit::*, marks::*, rulers::*, scrollbar::*, text_layout::*,
};
use self::{code::*, frame::*, hover::*, pinned::*};
/// Render the editor of `pane`'s active file into `rect`.
pub(crate) fn render(
    pane: PaneId,
    rect: UiRect,
    state: Binding,
    editor_id: UiId,
    editor_focus: UiFocusHandle,
) -> Element {
    LINE_LAYOUTS.with(|cache| cache.borrow_mut().advance());
    let s = state.get();

    let ime_rect = ime_cursor_rect(&s, rect);
    // Vim's Normal and Visual modes take keys as commands, so the input
    // method stays off until a mode accepts text.
    let role = if !s.accepts_text {
        SemanticRole::Group
    } else {
        SemanticRole::TextInput
    };
    let mut root = Element::new(move |cx| {
        // Keyboard input invalidates the focus target. Keep its opaque fill on a
        // passive child so typing and caret moves damage only the changed drawing.
        UiElement::group(editor_id, rect)
            .paint_bounds(UiRect::default())
            .ime_cursor_rect(ime_rect)
            .semantics(Semantics::new(role).name("Code editor"))
            .children(cx.children)
    })
    .event_policy(EventPolicy::INTERACTIVE)
    .child(panel(rect, VisualStyle::filled(theme::c().bg)).event_policy(EventPolicy::NONE));

    if let Some(document) = &s.document {
        let frame = {
            #[cfg(feature = "editor-bench")]
            let _benchmark = crate::app::editor_bench::timing::scope("view.geometry");
            Frame::new(&s, document, pane, rect, &state, &editor_focus)
        };
        root = document_layers(root, &frame);
    }
    root = input_handlers(root, &state);
    root.on_focus({
        let state = state.clone();
        move |_| state.send(Event::Focus)
    })
    .on_blur(move |_| state.send(Event::Blur))
}

/// The input method and key handlers every editor has, with or without a
/// document.
fn input_handlers(mut root: Element, state: &Binding) -> Element {
    let st_input = state.clone();
    root = root.on_input(move |ctx, input| {
        let input = input.to_string();
        st_input.send(Event::Text(input));
        ctx.stop_propagation();
    });

    let st_ime = state.clone();
    root = root.on_composition_update(move |_, value, cursor| {
        st_ime.send(Event::Composition {
            text: value.to_owned(),
            cursor,
        })
    });
    let st_ime_end = state.clone();
    root = root.on_composition_end(move |_| st_ime_end.send(Event::CompositionEnd));

    // Bound keys are dispatched from the keymap (`key_actions`) before they
    // reach the editor. Unbound shortcut chords must still not type text.
    root = root.on_key_down(move |ctx, event| {
        if event.state == KeyState::Down
            && (event.modifiers.ctrl() || event.modifiers.meta())
            && !event.modifiers.alt()
        {
            ctx.prevent_default();
        }
    });
    root
}

#[cfg(test)]
mod card_placement_tests {
    use super::*;

    const AREA: UiRect = UiRect {
        left: 0.0,
        top: 0.0,
        right: 800.0,
        bottom: 600.0,
    };

    #[test]
    fn a_link_tints_only_its_own_bytes_across_span_boundaries() {
        let (a, b) = (Color(0x010203), Color(0x040506));
        let tint = Color(0x090909);
        let spans = vec![("let ".to_owned(), a), ("héllo_world".to_owned(), b)];
        // "héllo" is bytes 4..10 of the line, which starts at byte 100.
        let out = tint_range(spans, 100, &(104..110), tint);
        assert_eq!(
            out,
            vec![
                ("let ".to_owned(), a),
                ("héllo".to_owned(), tint),
                ("_world".to_owned(), b)
            ]
        );
        let untouched = tint_range(vec![("abc".to_owned(), a)], 0, &(5..8), tint);
        assert_eq!(untouched, vec![("abc".to_owned(), a)]);
    }

    #[test]
    fn a_card_opens_below_and_to_the_right_of_its_underline() {
        let anchor = UiRect::new(100.0, 200.0, 140.0, 220.0);
        assert_eq!(card_origin(anchor, AREA, 300.0, 80.0), (100.0, 224.0));
    }

    #[test]
    fn a_card_opens_above_when_the_space_below_is_too_short() {
        let anchor = UiRect::new(100.0, 540.0, 140.0, 560.0);
        assert_eq!(card_origin(anchor, AREA, 300.0, 80.0), (100.0, 456.0));
    }

    #[test]
    fn a_card_ends_at_the_underline_when_the_space_to_the_right_is_too_narrow() {
        let anchor = UiRect::new(600.0, 200.0, 700.0, 220.0);
        assert_eq!(card_origin(anchor, AREA, 300.0, 80.0), (400.0, 224.0));
    }

    #[test]
    fn a_card_that_fits_neither_way_stays_inside_the_editor() {
        let anchor = UiRect::new(10.0, 290.0, 30.0, 310.0);
        let (left, top) = card_origin(anchor, AREA, 900.0, 700.0);
        assert_eq!(left, CARD_GAP.max(AREA.right - 900.0 - CARD_GAP));
        assert_eq!(top, AREA.top);
    }
}
