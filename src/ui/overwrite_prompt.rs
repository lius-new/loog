//! Modal question shown when saving would replace changes made to the file on disk.

use std::sync::Arc;

use lgui::core::{UiFocusHandle, UiId};
use lgui::prelude::{Element, TextAlign, UiRect, text};

use crate::ui::components::button::{self, Kind};
use crate::ui::components::dialog;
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
    let card = dialog::card_rect(viewport, CARD_W, CARD_H);

    // The overlay owns keyboard focus while it is open, so Enter and Esc arrive as
    // `dialog::` actions (see `app::overwrite_prompt::perform`) and every other key stops here.
    let root = dialog::frame(viewport, dialog_id, TITLE, card);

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
        button::text(cancel_rect, "Cancel", Kind::Secondary).on_click(move |_| {
            cancel(false);
            cancel_focus.focus();
        }),
    );

    let overwrite = answer.clone();
    let overwrite_focus = editor_focus.clone();
    root.child(
        button::text(overwrite_rect, "Overwrite", Kind::Destructive).on_click(move |_| {
            overwrite(true);
            overwrite_focus.focus();
        }),
    )
}

fn centered(mut style: lgui::prelude::TextStyle) -> lgui::prelude::TextStyle {
    style.align = TextAlign::Center;
    style
}
