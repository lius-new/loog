//! Modal question shown when saving would replace changes made to the file on disk.

use std::sync::Arc;

use lgui::core::{
    CursorIcon, EventPolicy, SemanticRole, Semantics, UiElement, UiEventContext, UiFocusHandle,
    UiId,
};
use lgui::prelude::{Element, TextAlign, UiRect, VisualStyle, panel, text};

use crate::ui::theme;

const CARD_W: f32 = 540.0;
const CARD_H: f32 = 176.0;
const TITLE: &str = "Overwrite the changes made on disk?";

/// Called with `true` to save over the file and `false` to leave it alone.
pub type Answer = Arc<dyn Fn(bool) + Send + Sync>;

pub fn render(
    viewport: UiRect,
    name: String,
    answer: Answer,
    dialog_id: UiId,
    editor_focus: UiFocusHandle,
) -> Element {
    let center_x = viewport.left + viewport.width() / 2.0;
    let top = viewport.top + (viewport.height() - CARD_H) * 0.36;
    let card = UiRect::new(
        center_x - CARD_W / 2.0,
        top,
        center_x + CARD_W / 2.0,
        top + CARD_H,
    );

    // The overlay owns keyboard focus while it is open, so Enter and Esc arrive as
    // `dialog::` actions (see `app::overwrite_prompt::perform`) and every other key stops here.
    let overlay_style = VisualStyle::filled(theme::c().bg).alpha(214);
    let root = Element::new(move |cx| {
        UiElement::panel(dialog_id.clone(), viewport, overlay_style).children(cx.children)
    })
    .event_policy(EventPolicy::INTERACTIVE)
    .semantics(Semantics::new(SemanticRole::Dialog).name(TITLE))
    .on_key_down(move |cx, _event| {
        cx.prevent_default();
        cx.stop_propagation();
    })
    .child(theme::bordered(
        card,
        theme::c().sidebar,
        theme::c().border,
        8.0,
        1.0,
    ));

    choice_buttons(card_text(root, card, name), card, &answer, &editor_focus)
}

/// The question, the file and what saving does.
fn card_text(mut root: Element, card: UiRect, name: String) -> Element {
    let line = |top: f32, bottom: f32| {
        UiRect::new(
            card.left + 22.0,
            card.top + top,
            card.right - 22.0,
            card.top + bottom,
        )
    };
    root = root.child(text(
        line(20.0, 42.0),
        TITLE,
        theme::sans_semibold(theme::c().text_bright, 15.0),
    ));
    root = root.child(text(
        line(52.0, 75.0),
        name,
        theme::sans(theme::c().text_muted, theme::UI_SIZE),
    ));
    root = root.child(text(
        line(80.0, 98.0),
        "The file was changed outside Loog after you started editing it.",
        theme::sans(theme::c().text_dim, theme::SMALL),
    ));
    root = root.child(text(
        line(98.0, 116.0),
        "Saving replaces those changes with the text in this editor.",
        theme::sans(theme::c().text_dim, theme::SMALL),
    ));
    root
}

/// Cancel and Overwrite along the card's bottom.
fn choice_buttons(
    mut root: Element,
    card: UiRect,
    answer: &Answer,
    editor_focus: &UiFocusHandle,
) -> Element {
    let button_top = card.bottom - 46.0;
    let cancel_rect = UiRect::new(
        card.right - 226.0,
        button_top,
        card.right - 112.0,
        button_top + 30.0,
    );
    let overwrite_rect = UiRect::new(
        card.right - 104.0,
        button_top,
        card.right - 22.0,
        button_top + 30.0,
    );

    let cancel = answer.clone();
    let cancel_focus = editor_focus.clone();
    root = root.child(
        theme::bordered(cancel_rect, theme::c().sidebar, theme::c().border, 4.0, 1.0)
            .event_policy(EventPolicy::INTERACTIVE)
            .cursor(CursorIcon::Pointer)
            .on_click(move |_cx: &mut UiEventContext| {
                cancel(false);
                cancel_focus.focus();
            })
            .child(text(
                cancel_rect,
                "Cancel",
                centered(theme::sans(theme::c().text_soft, theme::UI_SIZE)),
            )),
    );

    let overwrite = answer.clone();
    let overwrite_focus = editor_focus.clone();
    root.child(
        panel(
            overwrite_rect,
            VisualStyle::filled(theme::c().error).radius(4.0),
        )
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .on_click(move |_cx: &mut UiEventContext| {
            overwrite(true);
            overwrite_focus.focus();
        })
        .child(text(
            overwrite_rect,
            "Overwrite",
            centered(theme::sans_semibold(theme::c().on_accent, theme::UI_SIZE)),
        )),
    )
}

fn centered(mut style: lgui::prelude::TextStyle) -> lgui::prelude::TextStyle {
    style.align = TextAlign::Center;
    style
}
