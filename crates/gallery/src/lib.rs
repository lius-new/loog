//! The component workbench: a list of all components beside the page of the
//! chosen one. Nothing here is platform specific.

pub mod pages;
#[cfg(test)]
mod tests;
#[cfg(all(test, windows))]
mod tests_desktop;

use loog_render::desktop::File;
use loog_render::{AccessNode, Action, App, Canvas, Color, Event, FrameInfo, Rect, Role};
use loog_ui::effects::ScrollFade;
use loog_ui::kit::{self, TEXT};
use loog_ui::layout::{flex, Axis, Size};
use loog_ui::theme::Theme;
use loog_ui::{id, part, Behaviour, Id, Node, Ui};

pub const SIDEBAR: f32 = 210.0;
const ROW: f32 = 28.0;

pub fn nav() -> Id {
    id("nav")
}

#[derive(Default)]
pub struct Workbench {
    /// What the system last said about being dark.
    system_dark: bool,
    pub ui: Ui,
}

/// Rows of the sidebar before page `i`: the pages and the headings among them.
fn rows_above(i: usize) -> usize {
    i + pages::ALL.iter().take(i).filter(|p| !p.heading.is_empty()).count()
}

impl Workbench {
    /// Shows the page of component `number`, counting from 1.
    pub fn open(number: usize) -> Workbench {
        let mut w = Workbench::default();
        w.ui.set_number(nav(), number.saturating_sub(1) as f32);
        w
    }

    pub fn page(&self) -> usize {
        (self.ui.number(nav()) as usize).min(pages::ALL.len() - 1)
    }

    fn sidebar(&mut self, c: &mut Canvas<'_>, height: f32) {
        let ui = &mut self.ui;
        let t = ui.theme;
        let area = kit::flip(ui, Rect::new(0.0, 0.0, SIDEBAR, height), ui.screen);
        c.fill(area, t.card);
        c.fill(kit::flip(ui, Rect::new(SIDEBAR - 1.0, 0.0, 1.0, height), ui.screen), t.border);
        let list = Rect::new(area.x + 8.0, 48.0, area.w - 16.0, height - 56.0);
        kit::label(c, ui, Rect::new(area.x + 16.0, 12.0, area.w - 32.0, 24.0), 16.0, t.foreground, "Loog 组件");
        let chosen = ui.number(nav()) as usize;
        // Keep the chosen one in sight when it changes.
        if ui.number(part(nav(), 1)) as usize != chosen + 1 {
            ui.set_number(part(nav(), 1), (chosen + 1) as f32);
            let top = rows_above(chosen) as f32 * ROW;
            // Its heading comes with it, and both stay clear of the faded strips.
            let tall = if pages::ALL.get(chosen).is_some_and(|p| !p.heading.is_empty()) { 2.0 * ROW } else { ROW };
            let room = 40.0;
            ui.scroll(nav()).reveal(top - room, top + tall + room, rows_above(pages::ALL.len()) as f32 * ROW, list.h);
        }
        let all = rows_above(pages::ALL.len()) as f32 * ROW;
        let offset = ui.region(nav(), list, all);
        // As shadcn's sidebar: fades where there are more pages.
        ui.faded(c, list, false, ScrollFade::BOTH.edges(offset, all, list.h), |ui, c| {
            for (i, page) in pages::ALL.iter().enumerate() {
                // Its heading, if it has one, is the row before it.
                let r = Rect::new(list.x, list.y + rows_above(i) as f32 * ROW - offset, list.w, ROW);
                let r = if page.heading.is_empty() { r } else { Rect::new(r.x, r.y + ROW, r.w, r.h) };
                if !page.heading.is_empty() {
                    let above = Rect::new(r.x + 6.0, r.y - ROW + 4.0, r.w - 12.0, ROW - 4.0);
                    kit::label(c, ui, above, kit::SMALL, t.muted_foreground, page.heading);
                    ui.add(Node::new(part(nav(), 500 + i), Role::Text, page.heading, above, Behaviour::Still));
                }
                let mut node = Node::new(part(nav(), 100 + i), Role::Tab, page.name, r, Behaviour::Pick(nav(), i));
                node.selected = i == chosen;
                // Rows out of sight are still listed, but take no drawing.
                let look = ui.add(node);
                if r.y + r.h < list.y || r.y > list.y + list.h {
                    continue;
                }
                let lit = ui.ease(part(nav(), 100 + i), loog_ui::motion::channel::VALUE, f32::from(u8::from(i == chosen)), loog_ui::motion::MOVE);
                let strength = lit.max(look.glow);
                if strength > 0.0 {
                    c.round(r.inset(1.0), 6.0, t.muted.fade(strength));
                }
                kit::label(c, ui, r.inset(6.0), TEXT, t.foreground, page.name);
                if look.ring {
                    c.outline(r.inset(1.0), 6.0, 2.0, Color::TRANSPARENT, t.ring);
                }
            }
        });
    }

    fn header(&mut self, c: &mut Canvas<'_>, area: Rect) {
        let ui = &mut self.ui;
        let t = ui.theme;
        let page = &pages::ALL[(ui.number(nav()) as usize).min(pages::ALL.len() - 1)];
        let title = Rect::new(area.x, area.y, area.w, 30.0);
        kit::label(c, ui, title, 20.0, t.foreground, page.name);
        let dark = id("dark");
        let rtl = id("rtl");
        for (i, (button, name)) in [(dark, "深色"), (rtl, "从右到左")].into_iter().enumerate() {
            let at = Rect::new(area.x + area.w - 100.0 * (i + 1) as f32, area.y, 92.0, 30.0);
            let style = loog_ui::forms::ToggleStyle { outline: true, ..Default::default() };
            loog_ui::forms::toggle(c, ui, button, kit::flip(ui, at, area), name, name, style);
        }
        c.fill(Rect::new(area.x, area.y + 40.0, area.w, 1.0), t.border);
    }
}

impl App for Workbench {
    fn event(&mut self, event: Event) -> bool {
        let changed = self.ui.event(event);
        self.ui.rtl = self.ui.flag(id("rtl"));
        changed
    }

    fn draw(&mut self, c: &mut Canvas<'_>, info: &FrameInfo<'_>) {
        self.ui.begin(info);
        // Follow the system's light or dark until the button says otherwise.
        if info.preferences.dark != self.system_dark {
            self.system_dark = info.preferences.dark;
            self.ui.set_flag(id("dark"), self.system_dark);
        }
        self.ui.theme = match info.preferences.contrast {
            Some(colors) => Theme::contrast(colors),
            None if self.ui.flag(id("dark")) => Theme::dark(),
            None => Theme::light(),
        };
        let t = self.ui.theme;
        c.fill(Rect::new(0.0, 0.0, info.width, info.height), t.background);
        self.sidebar(c, info.height);
        // The sidebar keeps its width and the rest goes to the page, whose header
        // keeps its height.
        let window = Rect::new(0.0, 0.0, info.width, info.height);
        let across = flex(window, Axis::Row, 0.0, &[Size::Fixed(SIDEBAR), Size::Flex(1.0)]);
        let page = across[1];
        let inner = Rect::new(page.x + 24.0, page.y + 16.0, page.w - 48.0, page.h - 32.0);
        let content = kit::flip(&self.ui, inner, self.ui.screen);
        let down = flex(content, Axis::Column, 8.0, &[Size::Fixed(48.0), Size::Flex(1.0)]);
        self.header(c, down[0]);
        let body = down[1];
        let page = self.page();
        // Another page rises into place.
        let (p, _) = self.ui.changed(id("page.shown"), page as f32, loog_ui::motion::MOVE);
        self.ui.arriving(c, p, 0.0, 10.0, |ui, c| (pages::ALL[page].draw)(c, ui, body));
        self.ui.end(c);
    }

    fn background(&self) -> Color {
        self.ui.theme.background
    }

    fn compose(&mut self, text: &str, caret: usize) -> bool {
        let bytes = text.char_indices().nth(caret).map_or(text.len(), |(at, _)| at);
        self.ui.set_compose(text, bytes)
    }

    fn copy(&mut self, cut: bool) -> Option<String> {
        self.ui.copy(cut)
    }

    fn paste(&mut self, text: &str) -> bool {
        self.ui.paste(text)
    }

    fn files(&mut self, tag: u32, files: Vec<File>) -> bool {
        if tag == pages::ATTACH {
            pages::attach_heard(&mut self.ui, &files);
            return true;
        }
        pages::desktop_heard(&mut self.ui, "打开了", &files)
    }

    fn dropped(&mut self, _x: f32, _y: f32, files: Vec<File>) -> bool {
        pages::desktop_heard(&mut self.ui, "拖进来了", &files)
    }

    fn saved(&mut self, _tag: u32, name: Option<String>) -> bool {
        let said = name.map_or("没有保存".to_string(), |n| format!("保存为 {n}"));
        pages::desktop_say(&mut self.ui, &said)
    }

    fn menu(&mut self, id: u32) -> bool {
        pages::desktop_say(&mut self.ui, &format!("托盘菜单选了第 {id} 项"))
    }

    fn access(&self, out: &mut Vec<AccessNode>) {
        self.ui.access(out);
    }

    fn act(&mut self, id: u64, action: Action) -> bool {
        let done = self.ui.act(id, action);
        self.event(Event::Woken) || done
    }
}

#[cfg(target_arch = "wasm32")]
loog_render::export_web_app!(Workbench::default());
