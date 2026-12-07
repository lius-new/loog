//! The toolbar menus and their overlay.

use super::*;

pub(super) struct Item {
    pub(super) label: String,
    pub(super) checked: bool,
    /// A heading: drawn dim and not clickable.
    pub(super) heading: bool,
    pub(super) run: Option<Arc<dyn Fn() + Send + Sync>>,
}

pub(super) fn items(
    state: &AppContext,
    panel_state: &LogPanel,
    menu: Menu,
    narrow: bool,
) -> Vec<Item> {
    let mut out = Vec::new();
    match menu {
        Menu::Channels(_) => channel_items(state, panel_state, &mut out),
        Menu::Level(_) => level_items(state, panel_state, &mut out),
        Menu::More(_) => more_items(state, panel_state, narrow, &mut out),
        Menu::Problem(_) => problem_items(state, panel_state, &mut out),
    }
    out
}

pub(super) fn problem_items(state: &AppContext, panel_state: &LogPanel, out: &mut Vec<Item>) {
    let Some(text) = panel_state.problem_menu.clone() else {
        return;
    };
    for (label, value) in [
        ("Copy message", text.message),
        ("Copy with location", text.located),
    ] {
        let state = state.clone();
        out.push(Item {
            label: label.into(),
            checked: false,
            heading: false,
            run: Some(Arc::new(move || {
                match lgui::services::clipboard::write_text(&value) {
                    Ok(()) => {}
                    Err(error) => state.update(|app| app.show_error(format!("Clipboard: {error}"))),
                }
                set(&state, |p| p.menu = None);
            })),
        });
    }
}

pub(super) fn level_items(state: &AppContext, panel_state: &LogPanel, out: &mut Vec<Item>) {
    let channels = output::hub().channels();
    let current = panel_state.level(&channels, panel_state.shown(&channels).as_ref());
    for (label, level) in [
        ("Trace and above", Level::Trace),
        ("Debug and above", Level::Debug),
        ("Info and above", Level::Info),
        ("Warnings and above", Level::Warn),
        ("Errors only", Level::Error),
    ] {
        let state = state.clone();
        out.push(Item {
            label: label.into(),
            checked: current == level,
            heading: false,
            run: Some(Arc::new(move || {
                set(&state, move |p| {
                    p.min_level = Some(level);
                    p.menu = None;
                })
            })),
        });
    }
}

pub(super) fn channel_items(state: &AppContext, panel_state: &LogPanel, out: &mut Vec<Item>) {
    let channels = output::hub().channels();
    let shown = panel_state.shown(&channels);
    let mut group = None;
    for info in channels {
        if group != Some(info.group) {
            group = Some(info.group);
            out.push(Item {
                label: info.group.label().into(),
                checked: false,
                heading: true,
                run: None,
            });
        }
        let state = state.clone();
        let id = info.id.clone();
        out.push(Item {
            label: if info.unread_error {
                format!("{}  ●", info.title)
            } else {
                info.title.clone()
            },
            checked: shown.as_ref() == Some(&info.id),
            heading: false,
            run: Some(Arc::new(move || {
                let id = id.clone();
                set(&state, move |p| {
                    p.channel = Some(id);
                    p.scroll = 0.0;
                    p.follow = true;
                    p.menu = None;
                })
            })),
        });
    }
    if out.is_empty() {
        out.push(Item {
            label: "No channels yet".into(),
            checked: false,
            heading: true,
            run: None,
        });
    }
}

pub(super) fn more_items(
    state: &AppContext,
    panel_state: &LogPanel,
    narrow: bool,
    out: &mut Vec<Item>,
) {
    let toggle = state.clone();
    out.push(Item {
        label: "Show time".into(),
        checked: panel_state.show_time,
        heading: false,
        run: Some(Arc::new(move || {
            set(&toggle, |p| {
                p.show_time = !p.show_time;
                p.menu = None;
            })
        })),
    });
    if !narrow {
        return;
    }
    let channel = panel_state.shown(&output::hub().channels());
    out.push(Item {
        label: "Clear this channel".into(),
        checked: false,
        heading: false,
        run: Some(Arc::new({
            let state = state.clone();
            move || {
                if let Some(id) = &channel {
                    output::hub().clear(id);
                }
                set(&state, |p| {
                    p.scroll = 0.0;
                    p.menu = None;
                })
            }
        })),
    });
    out.push(Item {
        label: "Lowest level".into(),
        checked: false,
        heading: true,
        run: None,
    });
    level_items(state, panel_state, out);
}

/// The open dropdown, if any, over `viewport`. `narrow` folds the header tools
/// that did not fit into the More menu.
pub(crate) fn menu_overlay(viewport: UiRect, state: &AppContext, narrow: bool) -> Option<Element> {
    let panel_state = state.get().log_panel;
    let menu = panel_state.menu?;
    let (Menu::Channels(anchor) | Menu::Level(anchor) | Menu::More(anchor) | Menu::Problem(anchor)) =
        menu;
    let list = items(state, &panel_state, menu, narrow);
    let height = MENU_PAD * 2.0 + MENU_ITEM_H * list.len() as f32;
    let width = MENU_W.min(viewport.width().max(0.0));
    // Channels and a problem's menu hang from their anchor's left edge; the others from its right.
    let left = match menu {
        Menu::Channels(_) | Menu::Problem(_) => anchor.0,
        _ => anchor.0 - width,
    }
    .clamp(viewport.left, (viewport.right - width).max(viewport.left));
    let top = anchor
        .1
        .clamp(viewport.top, (viewport.bottom - height).max(viewport.top));
    let card = UiRect::new(left, top, left + width, top + height);
    let dismiss = state.clone();
    let escape = state.clone();
    let clear_state = state.clone();
    let overlay = Element::new(move |cx| {
        UiElement::panel(cx.id, viewport, VisualStyle::default())
            .auto_focus()
            .children(cx.children)
    })
    .key("log-menu")
    .event_policy(EventPolicy::INTERACTIVE)
    .focus_scope()
    .on_pointer_down_with_button(move |cx, pointer, _| {
        if !card.contains(pointer.point) {
            set(&dismiss, |p| p.menu = None);
        }
        cx.stop_propagation();
    })
    .on_input(|cx, _| cx.stop_propagation())
    .on_key_down(move |cx, event| {
        if event.key == LogicalKey::Named(NamedKey::Escape) {
            set(&escape, |p| p.menu = None);
        }
        cx.prevent_default();
        cx.stop_propagation();
    });
    let overlay = clear_row_hover_on_move(overlay, &clear_state);
    let hover = panel_state.row_hover.clone();
    let c = theme::c();
    let mut surface = theme::bordered(card, c.surface, c.border, 6.0, 1.0).shadow(
        ShadowStyle::new(Color::BLACK)
            .alpha(c.shadow_alpha)
            .offset(0.0, 2.0)
            .blur(3.0),
    );
    for (index, item) in list.into_iter().enumerate() {
        let row_top = card.top + MENU_PAD + MENU_ITEM_H * index as f32;
        let row = UiRect::new(
            card.left + 1.0,
            row_top,
            card.right - 1.0,
            row_top + MENU_ITEM_H,
        );
        let label = format!("{}{}", if item.checked { "✓ " } else { "  " }, item.label);
        if item.heading {
            surface = surface.child(text(
                UiRect::new(row.left + 10.0, row.top, row.right - 10.0, row.bottom),
                item.label,
                theme::sans_semibold(c.text_faint, theme::SMALL),
            ));
            continue;
        }
        let key = format!("log-menu-row-{index}");
        let node_id = UiId::owned(key.clone());
        let highlight = UiRect::new(row.left + 4.0, row.top, row.right - 4.0, row.bottom);
        let run = item.run;
        let hovered = hover.as_deref() == Some(key.as_str());
        let hover_key = key.clone();
        let mut button = Element::new(move |cx| {
            UiElement::panel(
                node_id.clone(),
                highlight,
                if hovered {
                    VisualStyle::filled(theme::c().selection).radius(4.0)
                } else {
                    VisualStyle::default()
                },
            )
            .hit_rect(row)
            .children(cx.children)
        })
        .key(key)
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .semantics(Semantics::new(SemanticRole::Button).name(item.label))
        .child(text(
            UiRect::new(row.left + 10.0, row.top, row.right - 10.0, row.bottom),
            label,
            theme::mono(c.text, theme::SMALL),
        ));
        if let Some(run) = run {
            button = button.on_click(move || run());
        }
        surface = surface.child(track_row(button, state, hover_key));
    }
    Some(overlay.child(surface))
}
