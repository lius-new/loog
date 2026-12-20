//! Extensions page shown in its own editor tab: the list of extensions on the
//! left, and the selected extension, what it is and what it adds, on the right.
//!
//! The page only presents. Every button sends a semantic command and leaves
//! the decision to the app layer.

mod content;
mod detail;
mod list;
mod scroll;
mod widgets;

use crate::features::localization::tr;
use lgui::core::{UiFocusHandle, UiId, clip};
use lgui::prelude::{Element, TextAlign, UiRect, VisualStyle, panel};

use self::list::SearchBox;
use self::widgets::{Ids, Kind, line};
use crate::ui::extensions_binding::{Binding, Command, Entry, ExtensionsUiState};
use crate::ui::theme;

const LIST_MIN_W: f32 = 240.0;
const LIST_MAX_W: f32 = 340.0;

/// The entry the detail shows: the selected one when the list still has it,
/// otherwise the first.
fn current<'a>(visible: &[&'a Entry], selected: Option<&str>) -> Option<&'a Entry> {
    selected
        .and_then(|id| visible.iter().copied().find(|entry| entry.id == id))
        .or_else(|| visible.first().copied())
}

/// The id of the extension the page shows for this frame and state: the selected one
/// when the list still has it, otherwise the first. The app layer uses it to fetch the
/// details of a registry extension that was shown without being clicked.
pub fn shown(
    frame: &crate::ui::extensions_binding::Frame,
    ui: &ExtensionsUiState,
) -> Option<String> {
    let query = ui.search.text().trim().to_owned();
    let items = list::listing(frame, &query);
    let entries = list::entries(&items);
    current(&entries, ui.selected.as_deref()).map(|entry| entry.id.clone())
}

pub fn render(
    rect: UiRect,
    state: Binding,
    search_id: UiId,
    search_focus: UiFocusHandle,
) -> Element {
    let frame = state.frame();
    let ui = state.ui.get();
    let query = ui.search.text().trim().to_owned();
    let c = theme::c();
    let page = panel(rect, VisualStyle::filled(c.bg));

    let list_w = (rect.width() * 0.32)
        .clamp(LIST_MIN_W, LIST_MAX_W)
        .min(rect.width());
    let default_ratio = list_w / (rect.width() - 4.0).max(1.0);
    let reader = state.ui.clone();
    let writer = state.ui.clone();
    let ratio = lgui::WidgetValue::new(
        move || reader.get().split_ratio.unwrap_or(default_ratio),
        move |ratio| writer.update(|ui| ui.split_ratio = Some(ratio)),
    );
    let items = list::listing(&frame, &query);
    let entries = list::entries(&items);
    let selected = current(&entries, ui.selected.as_deref());

    let hover = widgets::Hover::read(&state);
    let detail_at = std::cell::Cell::new(None);
    let page = page.child(lgui::split(
        rect,
        lgui::core::Axis::Horizontal,
        ratio,
        (LIST_MIN_W, 300.0),
        |list_area| {
            list::column(
                list_area,
                &query,
                &items,
                selected.map(|entry| entry.id.as_str()),
                &frame.registry,
                &state,
                SearchBox {
                    id: search_id,
                    focus: search_focus,
                },
            )
        },
        |detail_area| match selected {
            Some(entry) => {
                detail_at.set(Some(detail_area));
                detail::render(
                    detail_area,
                    entry,
                    ui.tab,
                    detail::Context {
                        registry: &frame.registry,
                        asks: frame.asks.get(&entry.id).map(Vec::as_slice).unwrap_or(&[]),
                        confirming: ui.confirming.as_deref() == Some(entry.id.as_str()),
                    },
                    &state,
                )
            }
            // Nothing installed and nothing searched for: the page invites finding something.
            None if frame.installed.is_empty() && query.is_empty() => empty(detail_area, &state),
            None => nothing_selected(detail_area),
        },
    ));
    let page = match (selected, detail_at.get()) {
        (Some(entry), Some(area)) => page.child(detail::footer_gutter(area, entry)),
        _ => page,
    };
    clip(rect, 0.0, 0.0).child(hover.clear_on_move(page))
}

/// No extension is installed: the whole page invites finding one.
fn empty(rect: UiRect, state: &Binding) -> Element {
    let c = theme::c();
    let mut ids = Ids::new("ext.empty", state);
    let middle = (rect.left + rect.right) / 2.0;
    let top = rect.top + (rect.height() * 0.28).max(40.0);
    let mut root = panel(rect, VisualStyle::default());
    root = root
        .child(widgets::tile(
            &mut ids,
            UiRect::new(middle - 36.0, top, middle + 36.0, top + 72.0),
            "extensions",
            c.accent.0,
            false,
        ))
        .child(line(
            UiRect::new(middle - 240.0, top + 92.0, middle + 240.0, top + 120.0),
            tr("No extensions installed"),
            widgets::aligned(theme::sans_semibold(c.text_bright, 20.0), TextAlign::Center),
        ));
    let (text, height) = widgets::paragraph(
        middle - 215.0,
        top + 130.0,
        430.0,
        tr("Search for extensions in the box on the left, or import a .loogext package."),
        widgets::aligned(theme::sans(c.text_muted, theme::UI_SIZE), TextAlign::Center),
        19.0,
    );
    for element in text {
        root = root.child(element);
    }
    let y = top + 130.0 + height + 16.0;
    let import = tr("Import Extension");
    let import_w = widgets::button_width(import, false, theme::UI_SIZE);
    let open = state.clone();
    root = root.child(widgets::button(
        &mut ids,
        "ext.empty.import".to_owned(),
        UiRect::new(
            middle - import_w / 2.0,
            y,
            middle + import_w / 2.0,
            y + 28.0,
        ),
        import,
        None,
        Kind::Primary,
        move || open.run(Command::Import),
    ));
    root
}

fn nothing_selected(area: UiRect) -> Element {
    let c = theme::c();
    panel(area, VisualStyle::filled(c.bg)).child(line(
        UiRect::new(area.left, area.top, area.right, area.bottom),
        tr("Select an extension to see its details."),
        widgets::aligned(theme::sans(c.text_dim, theme::UI_SIZE), TextAlign::Center),
    ))
}

#[cfg(test)]
mod tests;
