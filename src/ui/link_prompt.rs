//! The question whether to let a link act on an extension (`loog://ext/...`).
//!
//! The application draws every word of it. The extension supplies nothing but the name its
//! manifest gives it and the label its manifest gives the route, so the prompt cannot be made
//! to look like something else. Cancel has the first focus and Enter does not confirm: Enter
//! presses whichever button has the focus, and the focus starts on Cancel. For a short time
//! after it appears the prompt ignores every key and click, so a link that arrives while the
//! user is typing cannot be accepted by accident.

use std::sync::Arc;

use lgui::core::{
    CursorIcon, EventPolicy, LogicalKey, NamedKey, SemanticRole, Semantics, UiElement, UiId,
};
use lgui::prelude::{Element, TextAlign, TextStyle, UiRect, VisualStyle, panel, text};

use crate::features::localization::{tr, tr_with};
use crate::ui::theme;

const CARD_W: f32 = 560.0;
/// Parameters shown before and after "Show all".
const FEW: usize = 3;
const MANY: usize = 8;
/// Longest value shown before and after "Show all", in characters.
const SHORT_VALUE: usize = 60;
const LONG_VALUE: usize = 300;

/// What the prompt shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    /// The name people know the extension by.
    pub extension: String,
    /// What the route's declaration says it does.
    pub label: String,
    /// The raw parameters of the link, in order.
    pub params: Vec<(String, String)>,
    /// Further links waiting behind this one.
    pub waiting: usize,
    pub expanded: bool,
    /// Whether the input guard has passed.
    pub ready: bool,
    /// Whether the focus is on the button that lets the link through.
    pub allow_focused: bool,
}

/// What the user does; the application decides what each does.
#[derive(Clone)]
pub struct Handlers {
    pub allow: Arc<dyn Fn() + Send + Sync>,
    pub cancel: Arc<dyn Fn() + Send + Sync>,
    pub toggle_details: Arc<dyn Fn() + Send + Sync>,
    pub move_focus: Arc<dyn Fn() + Send + Sync>,
}

/// A value for display: one line, cut to `limit` characters.
pub fn shown(value: &str, limit: usize) -> String {
    let mut line: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(limit + 1)
        .collect();
    if line.chars().count() > limit {
        line = line.chars().take(limit).collect();
        line.push('…');
    }
    line
}

pub fn render(viewport: UiRect, view: &View, handlers: Handlers, dialog_id: UiId) -> Element {
    let rows = if view.expanded { MANY } else { FEW };
    let value_limit = if view.expanded {
        LONG_VALUE
    } else {
        SHORT_VALUE
    };
    let listed = view.params.len().min(rows);
    let hidden = view.params.len() - listed;
    let card_h = 196.0 + listed.max(1) as f32 * 20.0 + if hidden > 0 { 20.0 } else { 0.0 };
    let card_w = CARD_W.min((viewport.width() - 32.0).max(0.0));
    let center_x = viewport.left + viewport.width() / 2.0;
    let top = viewport.top + (viewport.height() - card_h).max(0.0) * 0.36;
    let card = UiRect::new(
        center_x - card_w / 2.0,
        top,
        center_x + card_w / 2.0,
        top + card_h,
    );

    let title = tr_with(
        "Let a link use {name}?",
        &[("name", &shown(&view.extension, 48))],
    );
    let ready = view.ready;
    let allow_focused = view.allow_focused;
    let (key_allow, key_cancel) = (handlers.allow.clone(), handlers.cancel.clone());
    let key_move = handlers.move_focus.clone();
    let overlay_style = VisualStyle::filled(theme::c().bg).alpha(214);
    let mut root = Element::new(move |cx| {
        UiElement::panel(dialog_id.clone(), viewport, overlay_style).children(cx.children)
    })
    .event_policy(EventPolicy::INTERACTIVE)
    .semantics(Semantics::new(SemanticRole::Dialog).name(title.clone()))
    .on_key_down(move |cx, event| {
        // Every key stops here, and none does anything until the guard has passed.
        if ready && let LogicalKey::Named(named) = event.key {
            match named {
                NamedKey::Escape => key_cancel(),
                NamedKey::Tab | NamedKey::ArrowLeft | NamedKey::ArrowRight => key_move(),
                NamedKey::Enter => {
                    if allow_focused {
                        key_allow()
                    } else {
                        key_cancel()
                    }
                }
                _ => {}
            }
        }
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

    root = card_text(root, card, view, listed, hidden, value_limit);

    let button_top = card.bottom - 46.0;
    root = details_row(root, card, view, &handlers, ready, button_top);

    action_buttons(root, card, button_top, &handlers, ready, allow_focused)
}

/// The question, the link's label and its parameters.
fn card_text(
    mut root: Element,
    card: UiRect,
    view: &View,
    listed: usize,
    hidden: usize,
    value_limit: usize,
) -> Element {
    let line = |top: f32, bottom: f32| {
        UiRect::new(
            card.left + 22.0,
            card.top + top,
            card.right - 22.0,
            card.top + bottom,
        )
    };
    root = root.child(text(
        line(18.0, 40.0),
        shown(
            &tr_with("Let a link use {name}?", &[("name", &view.extension)]),
            60,
        ),
        theme::sans_semibold(theme::c().text_bright, 15.0),
    ));
    root = root.child(text(
        line(48.0, 68.0),
        shown(&view.label, 64),
        theme::sans(theme::c().text, theme::UI_SIZE),
    ));
    root = root.child(text(
        line(70.0, 88.0),
        tr("A link from outside Loog asks for this. Nothing has been given to the extension."),
        theme::sans(theme::c().text_dim, theme::SMALL),
    ));

    let mut y = 100.0;
    if view.params.is_empty() {
        root = root.child(text(
            line(y, y + 18.0),
            tr("The link has no parameters."),
            theme::sans(theme::c().text_muted, theme::SMALL),
        ));
        y += 20.0;
    }
    for (key, value) in view.params.iter().take(listed) {
        let row = line(y, y + 18.0);
        let key_rect = UiRect::new(row.left, row.top, row.left + 130.0, row.bottom);
        let value_rect = UiRect::new(key_rect.right + 8.0, row.top, row.right, row.bottom);
        root = root
            .child(text(
                key_rect,
                shown(key, 20),
                theme::mono(theme::c().text_muted, theme::SMALL),
            ))
            .child(text(
                value_rect,
                shown(value, value_limit),
                theme::mono(theme::c().text, theme::SMALL),
            ));
        y += 20.0;
    }
    if hidden > 0 {
        root = root.child(text(
            line(y, y + 18.0),
            tr_with("and {count} more", &[("count", &hidden.to_string())]),
            theme::sans(theme::c().text_muted, theme::SMALL),
        ));
    }
    root
}

/// The toggle for the full parameters and the count of links waiting.
fn details_row(
    mut root: Element,
    card: UiRect,
    view: &View,
    handlers: &Handlers,
    ready: bool,
    button_top: f32,
) -> Element {
    if view.params.len() > FEW
        || view
            .params
            .iter()
            .any(|(_, v)| v.chars().count() > SHORT_VALUE)
    {
        let toggle = handlers.toggle_details.clone();
        let rect = UiRect::new(
            card.left + 22.0,
            button_top,
            card.left + 150.0,
            button_top + 30.0,
        );
        root = root.child(
            panel(rect, VisualStyle::default())
                .event_policy(EventPolicy::INTERACTIVE)
                .cursor(CursorIcon::Pointer)
                .semantics(Semantics::new(SemanticRole::Button).name(tr("Show all parameters")))
                .on_click(move || {
                    if ready {
                        toggle()
                    }
                })
                .child(text(
                    rect,
                    if view.expanded {
                        tr("Show less")
                    } else {
                        tr("Show all")
                    },
                    theme::sans(theme::c().accent, theme::UI_SIZE),
                )),
        );
    }
    if view.waiting > 0 {
        root = root.child(text(
            UiRect::new(
                card.left + 150.0,
                button_top,
                card.right - 250.0,
                button_top + 30.0,
            ),
            tr_with(
                "{count} more waiting",
                &[("count", &view.waiting.to_string())],
            ),
            theme::sans(theme::c().text_dim, theme::SMALL),
        ));
    }
    root
}

/// Cancel and Allow at the card's lower right.
fn action_buttons(
    mut root: Element,
    card: UiRect,
    button_top: f32,
    handlers: &Handlers,
    ready: bool,
    allow_focused: bool,
) -> Element {
    let allow_rect = UiRect::new(
        card.right - 104.0,
        button_top,
        card.right - 22.0,
        button_top + 30.0,
    );
    let cancel_rect = UiRect::new(
        allow_rect.left - 98.0,
        button_top,
        allow_rect.left - 8.0,
        button_top + 30.0,
    );
    let cancel = handlers.cancel.clone();
    let cancel_border = if allow_focused {
        theme::c().border
    } else {
        theme::c().accent
    };
    root = root.child(
        theme::bordered(cancel_rect, theme::c().sidebar, cancel_border, 4.0, 1.0)
            .event_policy(EventPolicy::INTERACTIVE)
            .semantics(Semantics::new(SemanticRole::Button).name(tr("Cancel")))
            .cursor(CursorIcon::Pointer)
            .on_click(move || {
                if ready {
                    cancel()
                }
            })
            .child(text(
                cancel_rect,
                tr("Cancel"),
                centered(theme::sans(theme::c().text_soft, theme::UI_SIZE)),
            )),
    );
    let allow = handlers.allow.clone();
    let (fill, label) = if ready {
        (theme::c().accent, theme::c().on_accent)
    } else {
        (theme::c().surface, theme::c().text_ghost)
    };
    let ring = if allow_focused {
        theme::c().text_bright
    } else {
        fill
    };
    root.child(
        theme::bordered(allow_rect, fill, ring, 4.0, 1.0)
            .event_policy(EventPolicy::INTERACTIVE)
            .semantics(Semantics::new(SemanticRole::Button).name(tr("Allow")))
            .cursor(if ready {
                CursorIcon::Pointer
            } else {
                CursorIcon::NotAllowed
            })
            .on_click(move || {
                if ready {
                    allow()
                }
            })
            .child(text(
                allow_rect,
                tr("Allow"),
                centered(theme::sans_semibold(label, theme::UI_SIZE)),
            )),
    )
}

fn centered(mut style: TextStyle) -> TextStyle {
    style.align = TextAlign::Center;
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_values_are_one_line_and_cut() {
        assert_eq!(shown("a\nb\tc", 10), "a b c");
        assert_eq!(shown("abcdef", 3), "abc…");
        assert_eq!(shown("abc", 3), "abc");
        assert_eq!(shown("日本語です", 3), "日本語…");
    }
}
