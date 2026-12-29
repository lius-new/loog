//! Components that lead somewhere or hold text: tabs, menus, folds, panes and
//! the sidebar.

use super::components::{icon, Done};
use loog_extension_host::components::{Collapse, Component};
use loog_render::{Canvas, Rect};
use loog_ui::core::{part, Id, Ui};
use loog_ui::display;
use loog_ui::kit::label;
use loog_ui::surfaces;

/// The height of one line of text in a box that holds several.
const LINE: f32 = 22.0;

/// The library stores a split as a slider's value, which counts upwards, so a
/// vertical one is the other way round. Its own reverse.
pub(super) fn stored(vertical: bool, split: f32) -> f32 {
    if vertical {
        100.0 - split
    } else {
        split
    }
}

pub(super) fn scrolls(component: &Component) -> bool {
    matches!(
        component,
        Component::ScrollArea { .. }
            | Component::Command { .. }
            | Component::MessageScroller { .. }
            | Component::Chat { .. }
            | Component::Suggestion { .. }
            | Component::ScrollFade { .. }
            | Component::FadeBox { .. }
    )
}

pub(super) fn size(component: &Component, drawn: Option<f32>) -> (f32, f32) {
    use Component as C;
    match component {
        C::Tabs { items, vertical: true, .. } => (160.0, items.len() as f32 * 32.0 + 8.0),
        C::Tabs { .. } => (360.0, 40.0),
        C::Pagination { .. } => (360.0, 36.0),
        C::Breadcrumb { .. } => (360.0, 28.0),
        C::NavigationMenu { .. } => (360.0, 36.0),
        C::Command { .. } => (360.0, 260.0),
        C::Accordion { items, .. } => (360.0, drawn.unwrap_or(40.0 * items.len() as f32)),
        C::Collapsible { .. } => (360.0, drawn.unwrap_or(36.0)),
        C::Carousel { .. } => (240.0, 140.0),
        C::Resizable { .. } => (360.0, 120.0),
        C::ScrollArea { .. } => (360.0, 120.0),
        C::Sidebar { .. } => (360.0, 240.0),
        _ => (360.0, 22.0),
    }
}

fn words(canvas: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, lines: &[String]) {
    let ink = ui.theme.foreground;
    for (at, line) in lines.iter().enumerate() {
        let row = Rect::new(r.x, r.y + at as f32 * LINE, r.w, LINE);
        display::fade_text(canvas, ui, part(id, at), row, 13.0, ink, line);
    }
}

/// Draws `component` in `r`. Returns what was pressed, and the height used
/// when that changes as parts fold.
pub(super) fn draw(
    canvas: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    component: &Component,
) -> (Option<Done>, Option<f32>) {
    use Component as C;
    let mut done = None;
    let mut used = None;
    match component {
        C::Tabs { items, line, vertical, .. } => {
            // The library takes a leading `!` to mean that a tab is disabled.
            let names: Vec<String> = items
                .iter()
                .map(|i| format!("{}{}", if i.disabled { "!" } else { "" }, i.text))
                .collect();
            let items: Vec<_> = names.iter().zip(items).map(|(name, i)| (name.as_str(), i.icon.map(icon))).collect();
            surfaces::tabs(canvas, ui, id, r, &items, surfaces::TabStyle { line: *line, vertical: *vertical });
        }
        C::Pagination { count, arrows, .. } => {
            let style = if *arrows { surfaces::Pages::Arrows } else { surfaces::Pages::Numbers };
            surfaces::pagination(canvas, ui, id, r, *count, style);
        }
        C::Breadcrumb { steps, slash } => {
            let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
            let pressed = surfaces::breadcrumb(canvas, ui, id, r, &steps, *slash, &[]);
            done = pressed.map(|at| ("press", at.to_string()));
        }
        C::NavigationMenu { entries } => {
            let links: Vec<Vec<(&str, &str)>> = entries
                .iter()
                .map(|e| e.links.iter().map(|l| (l.title.as_str(), l.about.as_str())).collect())
                .collect();
            let shown: Vec<_> = entries.iter().zip(&links).map(|(e, l)| (e.text.as_str(), l.as_slice())).collect();
            surfaces::navigation_menu(canvas, ui, id, r, &shown);
            // The entry pressed, and which of its links.
            done = entries.iter().enumerate().find_map(|(at, entry)| {
                let trigger = part(id, at);
                if entry.links.is_empty() {
                    return ui.fired(trigger).then(|| ("press", format!("[{at}]")));
                }
                let popup = part(trigger, 100);
                let link = (0..entry.links.len()).find(|link| ui.fired(part(popup, *link)))?;
                Some(("press", format!("[{at},{link}]")))
            });
        }
        C::Command { groups } => {
            let commands: Vec<Vec<(&str, &str)>> = groups
                .iter()
                .map(|g| g.commands.iter().map(|c| (c.name.as_str(), c.keys.as_str())).collect())
                .collect();
            let shown: Vec<_> = groups.iter().zip(&commands).map(|(g, c)| (g.title.as_str(), c.as_slice())).collect();
            surfaces::command(canvas, ui, id, r, &shown, None);
            // Commands are numbered through all the groups.
            let store = part(id, 2);
            let count: usize = commands.iter().map(Vec::len).sum();
            done = (0..count).find(|at| ui.fired(part(store, *at))).map(|at| ("press", at.to_string()));
        }
        C::Accordion { items, multiple, bordered, .. } => {
            let items: Vec<display::Fold<'_>> =
                items.iter().map(|i| (i.title.as_str(), i.body.as_str(), i.disabled)).collect();
            used = Some(display::accordion(canvas, ui, id, r, &items, *multiple, *bordered));
        }
        C::Collapsible { text, lines, .. } => {
            let head = Rect::new(r.x, r.y, r.w, 36.0);
            let open = display::collapsible(canvas, ui, id, head, text);
            let area = Rect::new(r.x + 8.0, r.y + 40.0, r.w - 16.0, lines.len() as f32 * LINE);
            let inside = part(id, 1);
            display::folding(canvas, ui, inside, open, area, |canvas, ui| {
                words(canvas, ui, part(id, 2), area, lines);
            });
            let p = display::opened(ui, inside, open);
            used = Some(36.0 + ((area.h + 4.0) * p).round());
        }
        C::Carousel { count, vertical, wraps, .. } => {
            // Its arrows stand outside the slide.
            let slide = if *vertical {
                Rect::new(r.x, r.y + 40.0, r.w, (r.h - 80.0).max(20.0))
            } else {
                Rect::new(r.x + 40.0, r.y, (r.w - 80.0).max(20.0), r.h)
            };
            let style = display::Carousel { vertical: *vertical, wraps: *wraps };
            display::carousel(canvas, ui, id, slide, *count, style);
        }
        C::Resizable { name, vertical, first, second, .. } => {
            let (a, b) = display::resizable(canvas, ui, id, r, name, *vertical);
            let ink = ui.theme.foreground;
            for (salt, pane, text) in [(1, a, first), (2, b, second)] {
                let row = Rect::new(pane.x + 10.0, pane.y + 8.0, (pane.w - 20.0).max(0.0), LINE);
                display::fade_text(canvas, ui, part(id, salt), row, 13.0, ink, text);
            }
        }
        C::ScrollArea { name, lines } => {
            let length = lines.len() as f32 * LINE + 12.0;
            display::scroll_area(canvas, ui, id, r, name, length, false, |canvas, ui, x, y| {
                for (at, line) in lines.iter().enumerate() {
                    let top = y + 6.0 + at as f32 * LINE;
                    // Rows out of sight need not be drawn.
                    if top + LINE >= r.y && top <= r.y + r.h {
                        let ink = ui.theme.foreground;
                        label(canvas, ui, Rect::new(x + 10.0, top, r.w - 24.0, LINE), 13.0, ink, line);
                    }
                }
            });
        }
        C::Sidebar { sections, collapse, .. } => {
            type Item<'a> = (&'a str, loog_ui::icons::Icon, &'a str, &'a [&'a str]);
            let children: Vec<Vec<Vec<&str>>> = sections
                .iter()
                .map(|s| s.items.iter().map(|i| i.children.iter().map(String::as_str).collect()).collect())
                .collect();
            let items: Vec<Vec<Item<'_>>> = sections
                .iter()
                .zip(&children)
                .map(|(section, children)| {
                    section
                        .items
                        .iter()
                        .zip(children)
                        .map(|(i, children)| (i.name.as_str(), icon(i.icon), i.badge.as_str(), children.as_slice()))
                        .collect()
                })
                .collect();
            let shown: Vec<_> = sections
                .iter()
                .zip(&items)
                .map(|(s, items)| surfaces::Section { title: &s.title, items })
                .collect();
            let collapse = match collapse {
                Collapse::Never => surfaces::Collapse::Never,
                Collapse::Icons => surfaces::Collapse::Icons,
                Collapse::Away => surfaces::Collapse::Away,
            };
            surfaces::sidebar(canvas, ui, id, r, &shown, collapse, false);
        }
        C::FadeText { text } => {
            let ink = ui.theme.foreground;
            display::fade_text(canvas, ui, id, r, 13.0, ink, text);
        }
        _ => {}
    }
    (done, used)
}
