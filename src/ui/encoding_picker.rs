//! The encoding menu above the status bar's encoding item: the shared list menu with one level,
//! a check on the encoding in use, and the suggested one first with its tag.
use std::sync::{Arc, atomic::Ordering};

use crate::domain::encoding::{Charset, TextFormat};
use crate::ui::action_menu::{CascadeEvent, Item, Level, render_cascade, visible_rows};
use crate::ui::chrome::encoding_binding::{Binding, Command};
use lgui::prelude::{Element, UiRect, VisualStyle, panel};

/// The menu is the shared list menu, and its overlay takes the focus.
pub(crate) const FOCUS_ID: &str = crate::ui::action_menu::FOCUS_ID;

pub(crate) fn encoding_label(format: TextFormat) -> String {
    let name = match format.charset {
        Charset::Utf16Le => "UTF-16 LE",
        Charset::Utf16Be => "UTF-16 BE",
        Charset::Gb18030 => "GB18030",
        Charset::Windows1252 => "Windows-1252",
        _ => format.charset.name(),
    };
    format!("{name}{}", if format.bom { " BOM" } else { "" })
}

pub fn render(viewport: UiRect, anchor: Option<UiRect>, state: Binding) -> Element {
    let (Some(frame), Some(anchor)) = (state.frame(), anchor) else {
        return panel(viewport, VisualStyle::default());
    };
    let count = frame.formats.len();
    let rows = visible_rows(viewport, count);
    // The keys scroll by what is on the screen, which only this view knows.
    frame.rows.store(rows, Ordering::Relaxed);
    let pinned = frame.suggested.is_some() && frame.formats.first().copied() == frame.suggested;
    let items: Vec<Item> = frame
        .formats
        .iter()
        .enumerate()
        .map(|(index, format)| {
            let mut item = Item::new(encoding_label(*format));
            item.checked = Some(frame.current == Some(*format));
            if pinned && index == 0 {
                item.hint = Some("Suggested".to_owned());
            }
            // The suggestion stands apart from the list that follows.
            item.rule_before = pinned && index == 1;
            item
        })
        .collect();
    let level = Level {
        items: Arc::new(items),
        selected: Some(frame.selected),
        open: None,
        scroll: frame.scroll.min(count.saturating_sub(rows)),
    };
    let formats = frame.formats;
    render_cascade(
        viewport,
        anchor,
        vec![level],
        Arc::new(move |event| match event {
            CascadeEvent::Close => state.run(Command::Close),
            CascadeEvent::Hover { index, .. } => state.run(Command::Hover(index)),
            CascadeEvent::Select { index, .. } => {
                if let Some(format) = formats.get(index) {
                    state.run(Command::Select(*format));
                }
            }
            CascadeEvent::Scroll { rows, .. } => state.run(Command::Scroll(rows)),
            CascadeEvent::Up => state.run(Command::Move(false)),
            CascadeEvent::Down => state.run(Command::Move(true)),
            CascadeEvent::Accept => state.run(Command::Accept),
            CascadeEvent::Left | CascadeEvent::Right => {}
        }),
    )
}
