//! Context menu shares the same commands and clipboard path as keyboard editing.
use crate::ui::components::menu as list;
use lgui::core::EventPolicy;
use lgui::core::UiFocusHandle;
use lgui::prelude::{Element, UiRect, VisualStyle, panel};
use lgui::services::ServicesContextExt;
use loog_editor_core::commands::Command;
use std::sync::Arc;

/// What a row does: a command of the editor, or something only the application can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    Command(Command),
    FoldSelection,
    /// Ask the language server to format the file, or only the selection.
    Format {
        selection: bool,
    },
}
pub(crate) struct Item {
    pub label: &'static str,
    pub command: Choice,
    pub shortcut: String,
    pub enabled: bool,
}
pub(crate) enum Event {
    Close,
    Hover(usize),
    Execute(Choice, lgui::services::ClipboardHandle),
}
pub(crate) type Commands = Arc<dyn Fn(Event) + Send + Sync>;

pub fn render(
    viewport: UiRect,
    pos: (f32, f32),
    items: Vec<Item>,
    hovered: Option<usize>,
    commands: Commands,
    focus: UiFocusHandle,
) -> Element {
    let width = 230.0;
    let height = items.len() as f32 * 28.0 + 8.0;
    let x = pos
        .0
        .clamp(viewport.left, (viewport.right - width).max(viewport.left));
    let y = pos
        .1
        .clamp(viewport.top, (viewport.bottom - height).max(viewport.top));
    let card = UiRect::new(x, y, x + width, y + height);
    let close = commands.clone();
    let close_focus = focus.clone();
    // Menu surfaces do not take focus away from the editor, so Escape still works.
    let policy = EventPolicy {
        focus: false,
        ..EventPolicy::INTERACTIVE
    };
    let overlay = panel(viewport, VisualStyle::default())
        .event_policy(policy)
        .on_pointer_down_with_button(move |cx, p, _| {
            if !card.contains(p.point) {
                close(Event::Close);
                close_focus.focus();
            }
            cx.stop_propagation();
        });
    let mut menu = list::surface(card).event_policy(policy);
    menu = menu_rows(menu, card, items, hovered, &commands, &focus, policy);
    overlay.child(menu)
}

/// One row per command: its label, its shortcut, and a click that runs it.
fn menu_rows(
    mut menu: Element,
    card: UiRect,
    items: Vec<Item>,
    hovered: Option<usize>,
    commands: &Commands,
    focus: &UiFocusHandle,
    policy: EventPolicy,
) -> Element {
    let (x, y, width) = (card.left, card.top, card.width());
    for (
        i,
        Item {
            label,
            command,
            shortcut,
            enabled,
        },
    ) in items.into_iter().enumerate()
    {
        let r = UiRect::new(
            x,
            y + 4.0 + i as f32 * 28.0,
            x + width,
            y + 4.0 + (i + 1) as f32 * 28.0,
        );
        let st = commands.clone();
        let hover = commands.clone();
        let target = focus.clone();
        let row = list::row(r, label)
            .hint(shortcut)
            .enabled(enabled)
            .highlighted(hovered == Some(i))
            .build()
            .event_policy(policy)
            .on_pointer_move(move |_, _| {
                hover(Event::Hover(i));
            })
            .on_click(move |cx: &mut lgui::core::UiEventContext| {
                if enabled {
                    st(Event::Execute(command, cx.application().clipboard()));
                    target.focus();
                }
                cx.stop_propagation();
            });
        menu = menu.child(row);
    }
    menu
}
