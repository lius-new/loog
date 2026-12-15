//! The headers pinned over the top of the code, with their line numbers in the gutter.

use super::*;
use crate::ui::components::divider;

/// The pinned headers of `f`'s document, if any. A header is a row of the code drawn at
/// the top instead of where it scrolled out, so it keeps its colours and its
/// horizontal scroll; the rows under it are covered, not moved.
pub(super) fn pinned_headers(
    f: &Frame,
    ready: &[crate::features::syntax::WindowTokens],
) -> Option<Element> {
    let slots = &f.document.sticky;
    if slots.is_empty() || f.sticky_cover <= 0.0 {
        return None;
    }
    let line_h = fonts::editor().line_h;
    let region = UiRect::new(
        f.rect.left,
        f.code_top,
        f.rect.right,
        f.code_top + f.sticky_cover,
    );
    let gutter = f.gutter_viewport();
    let number_right =
        gutter.right - theme::GUTTER_FOLD_W - theme::GUTTER_FOLD_PAD - theme::GUTTER_NUMBER_PAD;
    let mut layer = clip(region, 0.0, 0.0).key(format!("editor-pinned-{}", f.pane.get()));
    // The deepest header is drawn first so that one being pushed out slides beneath
    // the header around it.
    for (depth, slot) in slots.iter().enumerate().rev() {
        let top = f.code_top + slot.top;
        let row = UiRect::new(f.rect.left, top, f.rect.right, top + line_h);
        let code = Row::at(f, slot.row, top);
        let text = code.text(
            group(UiRect::new(f.code_left, top, f.layout_right, top + line_h)),
            ready,
        );
        let (state, focus) = (f.state.clone(), f.editor_focus.clone());
        let (view, stamp, line) = (f.document.id, f.document.stamp, slot.line);
        let header = Element::new(move |cx| {
            UiElement::panel(cx.id, row, VisualStyle::filled(theme::c().bg)).children(cx.children)
        })
        .key(format!("editor-pinned-{}-{depth}", f.pane.get()))
        .event_policy(EventPolicy {
            focus: false,
            ..EventPolicy::INTERACTIVE
        })
        .cursor(CursorIcon::Pointer)
        .semantics(Semantics::new(SemanticRole::Button).name(format!("Go to line {}", line + 1)))
        .on_pointer_down(|cx, _| cx.stop_propagation())
        .on_click(move || {
            focus.focus();
            state.send(Event::StickyJump { view, stamp, line });
        })
        .child(text_of(
            UiRect::new(
                gutter.left + theme::GUTTER_ACTION_W,
                top,
                number_right,
                top + line_h,
            ),
            (slot.line + 1).to_string(),
        ))
        .child(
            clip(
                UiRect::new(f.code_left, top, f.rect.right, top + line_h),
                -f.scroll_x,
                0.0,
            )
            .child(text),
        );
        layer = layer.child(header);
    }
    Some(layer.child(divider::bottom_pixel(region, theme::c().border)))
}

/// A line number, in the gutter's colour and alignment.
fn text_of(rect: UiRect, number: String) -> Element {
    text(rect, number, fonts::editor().right(theme::c().text_faint)).into()
}
