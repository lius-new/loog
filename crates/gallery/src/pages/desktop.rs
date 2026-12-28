//! What a desktop application gets from the system around its window.

use loog_render::desktop::{File, Filter, MenuItem, NewWindow, Request, Tray};
use loog_render::{Canvas, Rect};
use loog_ui::forms::{self, ButtonStyle, Variant};
use loog_ui::kit::{self, TEXT};
use loog_ui::layout::Flow;
use loog_ui::{id, Ui};

pub const NAME: &str = "桌面功能";

/// Shows what came of the last request. Always a change to draw.
pub fn say(ui: &mut Ui, text: &str) -> bool {
    ui.set_text(id("desktop.said"), text);
    true
}

/// Says which files arrived, and how large.
pub fn heard(ui: &mut Ui, how: &str, files: &[File]) -> bool {
    let list: Vec<String> = files.iter().map(|f| format!("{}（{} 字节）", f.name, f.bytes.len())).collect();
    let said = if list.is_empty() { "没有选文件".to_string() } else { format!("{how} {}", list.join("、")) };
    say(ui, &said)
}

fn text_files() -> Vec<Filter> {
    vec![Filter { name: "文本".into(), extensions: vec!["txt".into(), "md".into()] }]
}

pub fn page(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let mut flow = Flow::new(area, 12.0);
    // A browser has no tray, and a page is one window.
    let windowed = cfg!(windows);
    let tray = id("desktop.tray");
    let names = ["打开文件…", "保存文件…", "发送通知", "打开链接", "新窗口", "托盘图标"];
    for (i, name) in names.into_iter().enumerate() {
        let style = ButtonStyle { variant: Variant::Outline, disabled: i >= 4 && !windowed, ..Default::default() };
        let at = flow.take(forms::button_width(c, name, style), 36.0);
        if !forms::button(c, ui, id(name), kit::flip(ui, at, area), name, style) {
            continue;
        }
        match i {
            0 => c.request(Request::OpenFile { tag: 1, multiple: true, filters: text_files() }),
            1 => c.request(Request::SaveFile {
                tag: 2,
                suggested: "loog.txt".into(),
                filters: text_files(),
                bytes: "由 Loog 组件工作台保存。\n".into(),
            }),
            2 => c.request(Request::Notify { title: "Loog".into(), body: "这是一条系统通知".into() }),
            3 => c.request(Request::OpenLink("https://ui.shadcn.com/docs/components".into())),
            4 => c.request(Request::OpenWindow(NewWindow {
                title: "Loog 组件工作台".into(),
                width: 900,
                height: 640,
                app: Box::new(|| Box::new(crate::Workbench::default())),
            })),
            _ => {
                let on = !ui.flag(tray);
                ui.set_flag(tray, on);
                let items = ["问好", "报时"].iter().enumerate();
                let items = items.map(|(n, label)| MenuItem { id: n as u32 + 1, label: (*label).into(), checked: false });
                let icon = on.then(|| Tray { tooltip: "Loog 组件工作台".into(), items: items.collect() });
                c.request(Request::Tray(icon));
            }
        }
    }
    flow.next_line(16.0);
    let line = flow.take(area.w, 22.0);
    let note = if windowed { "也可以把文件拖进窗口。" } else { "也可以把文件拖进页面。托盘图标和多窗口只在 Windows 版里有。" };
    kit::label(c, ui, kit::flip(ui, line, area), TEXT, ui.theme.muted_foreground, note);
    flow.next_line(8.0);
    let line = flow.take(area.w, 22.0);
    let said = ui.text(id("desktop.said")).to_string();
    kit::label(c, ui, kit::flip(ui, line, area), TEXT, ui.theme.foreground, &said);
}
