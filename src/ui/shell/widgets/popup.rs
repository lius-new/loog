//! Components that open over the window. Each is drawn as what opens it.

use super::components::Done;
use loog_extension_host::components::{Component, Edge, Entry, ToastKind};
use loog_render::{Canvas, Rect, Role};
use loog_ui::core::{part, Behaviour, Id, Node, Ui};
use loog_ui::display;
use loog_ui::forms::{self, ButtonStyle, Size, Variant};
use loog_ui::overlay::Side;
use loog_ui::surfaces::{self, Menu};

/// The height of one line of text in a panel.
const LINE: f32 = 22.0;

/// Calls `with` the library's menu for `items`.
pub(super) fn with_menu<R>(items: &[Entry], with: impl FnOnce(&[Menu<'_>]) -> R) -> R {
    // A submenu borrows its rows, so each level is built before the one that
    // holds it; a menu nests at most twice.
    let third: Vec<Vec<Vec<Menu<'_>>>> = items.iter().map(|e| children(e).iter().map(|e| flat(children(e))).collect()).collect();
    let second: Vec<Vec<Menu<'_>>> =
        items.iter().zip(&third).map(|(e, third)| rows(children(e), third)).collect();
    with(&rows(items, &second))
}

fn children(entry: &Entry) -> &[Entry] {
    match entry {
        Entry::Sub { items, .. } => items,
        _ => &[],
    }
}

fn flat(items: &[Entry]) -> Vec<Menu<'_>> {
    items.iter().map(|e| row(e, &[])).collect()
}

fn rows<'a>(items: &'a [Entry], below: &'a [Vec<Menu<'a>>]) -> Vec<Menu<'a>> {
    items.iter().zip(below).map(|(e, below)| row(e, below)).collect()
}

fn row<'a>(entry: &'a Entry, below: &'a [Menu<'a>]) -> Menu<'a> {
    match entry {
        Entry::Item { text, keys, .. } => Menu::Item(text, keys),
        Entry::Danger { text } => Menu::Danger(text),
        Entry::Disabled { text } => Menu::Disabled(text),
        Entry::Label { text } => Menu::Label(text),
        Entry::Separator => Menu::Separator,
        Entry::Sub { text, .. } => Menu::Sub(text, below),
    }
}

/// What was just chosen in the menu `popup`, taken so that it is told once.
pub(super) fn chosen(ui: &mut Ui, popup: Id) -> Option<String> {
    let text = surfaces::last_choice(ui, popup).to_owned();
    if text.is_empty() {
        return None;
    }
    ui.set_text(part(popup, 2), "");
    Some(text)
}

/// For a component with popups, what opens each: the popup is `part(opener, 100)`.
pub(super) fn opens(component: &Component) -> Option<Box<dyn Fn(Id) -> Vec<Id> + '_>> {
    use Component as C;
    Some(match component {
        C::Dropdown { .. }
        | C::ContextMenu { .. }
        | C::Dialog { .. }
        | C::AlertDialog { .. }
        | C::Sheet { .. }
        | C::Drawer { .. }
        | C::Popover { .. } => Box::new(|id| vec![id]),
        C::Menubar { menus } => Box::new(move |id| (0..menus.len()).map(|at| part(id, at)).collect()),
        C::Table { rows, actions, .. } if !actions.is_empty() => {
            Box::new(move |id| (0..rows.len()).map(|row| part(id, 500 + row)).collect())
        }
        // The menus of the rows, of the columns and of the page size.
        C::DataTable { rows, .. } => Box::new(move |id| {
            (0..rows.len()).map(|row| part(id, 3000 + row)).chain([part(id, 2), part(id, 4)]).collect()
        }),
        _ => return None,
    })
}

fn trigger_text(component: &Component) -> &str {
    use Component as C;
    match component {
        C::Dropdown { text, .. }
        | C::Dialog { text, .. }
        | C::AlertDialog { text, .. }
        | C::Sheet { text, .. }
        | C::Drawer { text, .. }
        | C::Popover { text, .. }
        | C::HoverCard { text, .. }
        | C::Tooltip { text, .. }
        | C::Toast { text, .. } => text,
        _ => "",
    }
}

fn outline() -> ButtonStyle {
    ButtonStyle { variant: Variant::Outline, ..Default::default() }
}

pub(super) fn size(canvas: &mut Canvas<'_>, component: &Component) -> (f32, f32) {
    use Component as C;
    match component {
        C::ContextMenu { .. } => (280.0, 72.0),
        C::Menubar { menus } => {
            (menus.iter().map(|m| canvas.text_width(13.0, &m.text) + 24.0).sum::<f32>() + 8.0, 36.0)
        }
        C::DataTable { rows, .. } => (420.0, 116.0 + 28.0 * rows.len().clamp(2, 10) as f32),
        C::Dropdown { text, quiet: true, .. } => {
            // The words are all of it, so the width follows them closely.
            ((canvas.text_width(10.0, text) + 16.0).ceil(), 20.0)
        }
        _ => (forms::button_width(canvas, trigger_text(component), outline()), 32.0),
    }
}

/// What a panel holds under its heading: lines, then the actions at the end.
/// Pressing an action closes the panel.
fn body(popup: Id, lines: &[String], actions: &[String]) -> surfaces::Body {
    let (lines, actions) = (lines.to_vec(), actions.to_vec());
    Box::new(move |ui, c, area| {
        for (at, line) in lines.iter().enumerate() {
            let row = Rect::new(area.x, area.y + at as f32 * LINE, area.w, LINE);
            if row.y + LINE <= area.y + area.h {
                let ink = ui.theme.foreground;
                display::fade_text(c, ui, part(popup, 300 + at), row, 13.0, ink, line);
            }
        }
        let mut right = area.x + area.w;
        for (at, text) in actions.iter().enumerate().rev() {
            let style = if at == 0 { ButtonStyle::default() } else { outline() };
            let w = forms::button_width(c, text, style);
            right -= w;
            let r = Rect::new(right, area.y + area.h - 32.0, w, 32.0);
            right -= 8.0;
            let node = Node::new(part(popup, 200 + at), Role::Button, text, r, Behaviour::Close(popup));
            let look = ui.add(node);
            forms::face(c, ui, r, text, style, look);
        }
    })
}

/// The height of what [`body`] draws.
fn body_height(lines: &[String], actions: &[String]) -> f32 {
    lines.len() as f32 * LINE + if actions.is_empty() { 0.0 } else { 48.0 }
}

fn side(edge: Edge) -> Side {
    match edge {
        Edge::Top => Side::Top,
        Edge::Bottom => Side::Bottom,
        Edge::Left => Side::Left,
        Edge::Right => Side::Right,
    }
}

/// What opens a dropdown: outlined, or for a bar in the small quiet words of one.
fn dropdown_style(ui: &Ui, quiet: bool) -> ButtonStyle {
    if !quiet {
        return outline();
    }
    ButtonStyle {
        variant: Variant::Ghost,
        size: Size::Xs,
        text: Some(10.0),
        ink: Some(ui.theme.muted_foreground),
        ..Default::default()
    }
}

/// Draws `component` in `r`. Returns what was pressed or chosen.
pub(super) fn draw(canvas: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, component: &Component) -> Option<Done> {
    use Component as C;
    let popup = part(id, 100);
    let text = trigger_text(component);
    // What opens it keeps its own width, wherever the node is wider.
    let button = Rect::new(r.x, r.y, forms::button_width(canvas, text, outline()).min(r.w), r.h.min(32.0));
    let press = |value: String| Some(("press", value));
    let word = |ui: &mut Ui, popup: Id| chosen(ui, popup).map(|label| serde_json::json!(label).to_string());
    // Which of a panel's actions was pressed.
    let action = |ui: &Ui, count: usize| (0..count).find(|at| ui.fired(part(popup, 200 + at)));
    match component {
        C::Dropdown { text, items, quiet } => {
            let style = dropdown_style(ui, *quiet);
            if *quiet {
                let width = (canvas.text_width(10.0, text) + 16.0).ceil().min(r.w);
                let button = Rect::new(r.x, r.y, width, button.h);
                let look = ui.add(Node::new(id, Role::Button, text, button, Behaviour::Press));
                forms::face(canvas, ui, button, text, style, look);
                // The window opens its own menu at what was pressed.
                return ui.fired(id).then(|| ("menu", "null".to_owned()));
            }
            with_menu(items, |menu| surfaces::dropdown(canvas, ui, id, button, text, style, menu));
            return word(ui, popup).and_then(press);
        }
        C::ContextMenu { text, items } => {
            with_menu(items, |menu| surfaces::context_menu(canvas, ui, id, r, text, menu));
            return word(ui, popup).and_then(press);
        }
        C::Menubar { menus } => {
            // Each menu in turn, so that their rows can be borrowed together.
            fn each(
                left: &[loog_extension_host::components::Menu],
                built: &mut Vec<(&str, &[Menu<'_>])>,
                done: &mut dyn FnMut(&[(&str, &[Menu<'_>])]),
            ) {
                match left.split_first() {
                    None => done(built),
                    Some((first, rest)) => with_menu(&first.items, |items| {
                        let mut built: Vec<(&str, &[Menu<'_>])> = built.clone();
                        built.push((&first.text, items));
                        each(rest, &mut built, done);
                    }),
                }
            }
            each(menus, &mut Vec::new(), &mut |menus| surfaces::menubar(canvas, ui, id, r, menus));
            return (0..menus.len()).find_map(|at| {
                let label = chosen(ui, part(part(id, at), 100))?;
                press(serde_json::json!([at, label]).to_string())
            });
        }
        C::DataTable { head, rows, actions } => {
            let head = [head[0].as_str(), head[1].as_str(), head[2].as_str()];
            let shown: Vec<display::Row<'_>> = rows
                .iter()
                .map(|row| display::Row {
                    cells: [row.cells[0].as_str(), row.cells[1].as_str(), row.cells[2].as_str()],
                    amount: row.amount,
                })
                .collect();
            with_menu(actions, |menu| display::data_table(canvas, ui, id, r, head, &shown, menu));
            return (0..rows.len()).find_map(|at| {
                let label = chosen(ui, part(part(id, 3000 + at), 100))?;
                press(serde_json::json!([at, label]).to_string())
            });
        }
        C::Dialog { text, title, description, lines, actions } => {
            surfaces::opener(canvas, ui, id, button, text, popup);
            let height = 116.0 + body_height(lines, actions);
            let shown = surfaces::Dialog { title, description, size: (420.0, height), close: true };
            surfaces::dialog(ui, popup, shown, body(popup, lines, actions));
            return action(ui, actions.len()).and_then(|at| press(at.to_string()));
        }
        C::AlertDialog { text, title, description, action: confirm, destructive } => {
            surfaces::opener(canvas, ui, id, button, text, popup);
            let alert = surfaces::Alert {
                title,
                description,
                action: confirm,
                small: false,
                icon: *destructive,
                destructive: *destructive,
            };
            surfaces::alert_dialog(ui, popup, alert);
            // 0 is to cancel, 1 to go ahead.
            return [1, 2].into_iter().find(|at| ui.fired(part(popup, *at))).and_then(|at| press((at - 1).to_string()));
        }
        C::Sheet { text, title, side: edge, lines, actions } => {
            surfaces::opener(canvas, ui, id, button, text, popup);
            surfaces::sheet(ui, popup, side(*edge), true, title, body(popup, lines, actions));
            return action(ui, actions.len()).and_then(|at| press(at.to_string()));
        }
        C::Drawer { text, title, side: edge } => {
            surfaces::opener(canvas, ui, id, button, text, popup);
            surfaces::drawer(ui, popup, side(*edge), title);
        }
        C::Popover { text, lines, actions } => {
            let height = 28.0 + body_height(lines, actions);
            surfaces::popover(canvas, ui, id, button, text, 0.0, (280.0, height), body(popup, lines, actions));
            return action(ui, actions.len()).and_then(|at| press(at.to_string()));
        }
        C::HoverCard { text, title, body } => {
            let style = ButtonStyle { variant: Variant::Link, ..Default::default() };
            forms::button(canvas, ui, id, button, text, style);
            surfaces::hover_card(canvas, ui, id, button, Side::Bottom, title, body);
        }
        C::Tooltip { text, tip, keys } => {
            forms::button(canvas, ui, id, button, text, outline());
            surfaces::tooltip(canvas, ui, id, button, Side::Bottom, tip, keys);
        }
        C::Toast { text, message, kind, action } => {
            // The notice this one raised last, to hear its button.
            let raised = part(id, 1);
            if forms::button(canvas, ui, id, button, text, outline()) {
                let kind = match kind {
                    ToastKind::Plain => surfaces::Kind::Plain,
                    ToastKind::Success => surfaces::Kind::Success,
                    ToastKind::Info => surfaces::Kind::Info,
                    ToastKind::Warning => surfaces::Kind::Warning,
                    ToastKind::Error => surfaces::Kind::Error,
                };
                let serial = ui.toast(kind, message, action);
                ui.set_number(raised, serial as f32);
                canvas.animate();
            }
            let serial = ui.number(raised) as u64;
            if serial != 0 && ui.fired(part(serial.into(), 2)) {
                return Some(("action", "null".to_owned()));
            }
        }
        _ => {}
    }
    None
}
