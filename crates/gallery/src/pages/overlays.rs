use loog_render::{Canvas, Rect};
use loog_ui::forms::{self, ButtonStyle, Entry, Variant};
use loog_ui::icons::Icon;
use loog_ui::kit::{self, SMALL, TEXT};
use loog_ui::overlay::Side;
use loog_ui::surfaces::{self as s, Collapse, Kind, Menu, Section, TabStyle};
use loog_ui::{id, part, Ui};

fn at(ui: &Ui, area: Rect, x: f32, y: f32, w: f32, h: f32) -> Rect {
    kit::flip(ui, Rect::new(area.x + x, area.y + y, w, h), area)
}

fn note(c: &mut Canvas<'_>, ui: &Ui, area: Rect, y: f32, text: &str) {
    let r = Rect::new(area.x, area.y + y, area.w, 18.0);
    kit::label(c, ui, r, SMALL, ui.theme.muted_foreground, text);
}

pub fn alert_dialog(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let base = s::Alert {
        title: "确定要删除账户吗？",
        description: "此操作无法撤销。",
        action: "继续",
        small: false,
        icon: false,
        destructive: false,
    };
    let kinds = [
        ("默认对话框", base),
        ("小尺寸", s::Alert { small: true, title: "允许接入？", ..base }),
        ("带图标的危险操作", s::Alert { icon: true, destructive: true, action: "删除", ..base }),
    ];
    for (i, (name, alert)) in kinds.into_iter().enumerate() {
        let popup = part(id("alert"), i);
        let r = at(ui, area, i as f32 * 170.0, 0.0, 156.0, 36.0);
        s::opener(c, ui, id(name), r, name, popup);
        note(c, ui, area, 50.0 + i as f32 * 20.0, &format!("{name}：{}", ui.text(popup)));
        s::alert_dialog(ui, popup, alert);
    }
}

const HIDDEN: &[Menu] = &[Menu::Item("文档", ""), Menu::Item("主题", "")];

pub fn breadcrumb(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let last = id("crumb.last");
    let steps = ["首页", "…", "组件", "面包屑"];
    let r = at(ui, area, 0.0, 0.0, 480.0, 28.0);
    if let Some(i) = s::breadcrumb(c, ui, id("crumb"), r, &steps, false, HIDDEN) {
        ui.set_text(last, steps[i]);
    }
    let steps = ["工作区", "项目", "设置"];
    let r = at(ui, area, 0.0, 44.0, 480.0, 28.0);
    if let Some(i) = s::breadcrumb(c, ui, id("crumb.slash"), r, &steps, true, HIDDEN) {
        ui.set_text(last, steps[i]);
    }
    let text = format!("前往：{}{}", ui.text(last), s::last_choice(ui, part(id("crumb"), 100)));
    note(c, ui, area, 88.0, &text);
}

const COMMANDS: s::Commands = &[
    ("建议", &[("日历", ""), ("搜索表情", ""), ("计算器", "")]),
    ("设置", &[("个人资料", "Ctrl P"), ("账单", "Ctrl B"), ("偏好设置", "Ctrl S")]),
];

pub fn command(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let inline = id("cmd.inline");
    let r = at(ui, area, 0.0, 0.0, 360.0, 300.0);
    s::command(c, ui, inline, r, COMMANDS, None);
    let popup = id("cmd.palette");
    let open = id("cmd.open");
    let r = at(ui, area, 390.0, 0.0, 180.0, 36.0);
    s::opener(c, ui, open, r, "命令面板 Ctrl K", popup);
    ui.shortcut(loog_render::Key::Char('K'), true, open);
    note(c, ui, area, 312.0, &format!("执行了：{}", ui.text(inline)));
    let text = format!("面板里选了：{}", ui.text(id("cmd.dialog")));
    note(c, ui, area, 334.0, &text);
    let d = s::Dialog { title: "命令面板", description: "", size: (420.0, 400.0), close: false };
    s::dialog(ui, popup, d, Box::new(move |ui, c, body| {
        let r = Rect::new(body.x, body.y - 36.0, body.w, body.h + 36.0);
        s::command(c, ui, id("cmd.dialog"), r, COMMANDS, Some(popup));
    }));
}

const MORE: &[Menu] = &[Menu::Item("保存页面", ""), Menu::Item("开发者工具", "F12")];
const CONTEXT: &[Menu] = &[
    Menu::Item("返回", "Alt ←"),
    Menu::Disabled("前进"),
    Menu::Item("重新加载", "Ctrl R"),
    Menu::Sub("更多工具", MORE),
    Menu::Separator,
    Menu::Check("显示书签栏", "ctx.bookmarks"),
    Menu::Separator,
    Menu::Label("成员"),
    Menu::Radio("小张", "ctx.person", 0),
    Menu::Radio("小李", "ctx.person", 1),
    Menu::Danger("删除"),
];

pub fn context_menu(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let target = id("ctx");
    let r = at(ui, area, 0.0, 0.0, 320.0, 140.0);
    s::context_menu(c, ui, target, r, "在此处右键（或聚焦后按 Shift+F10）", CONTEXT);
    let text = format!("选择了：{}", s::last_choice(ui, part(target, 100)));
    note(c, ui, area, 152.0, &text);
}

pub fn dialog(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let kinds = [("编辑资料", true), ("无关闭按钮", false), ("长内容", true)];
    for (i, (name, close)) in kinds.into_iter().enumerate() {
        let popup = part(id("dialog"), i);
        let r = at(ui, area, i as f32 * 150.0, 0.0, 136.0, 36.0);
        s::opener(c, ui, id(name), r, name, popup);
        let height = if i == 2 { 420.0 } else { 280.0 };
        let d = s::Dialog { title: name, description: "改完后点保存。", size: (420.0, height), close };
        s::dialog(ui, popup, d, Box::new(move |ui, c, body| {
            if i == 2 {
                // The body scrolls; the footer stays put.
                let view = Rect::new(body.x, body.y, body.w, body.h - 48.0);
                let offset = ui.region(part(popup, 50), view, 30.0 * 24.0);
                ui.clipped(c, view, |ui, c| {
                    for line in 0..30 {
                        let r = Rect::new(view.x, view.y + line as f32 * 24.0 - offset, view.w, 22.0);
                        kit::label(c, ui, r, TEXT, ui.theme.foreground, &format!("第 {} 行正文", line + 1));
                    }
                });
            } else {
                let name_field = part(popup, 51);
                let r = Rect::new(body.x, body.y, body.w, 34.0);
                forms::input(c, ui, name_field, r, Entry { name: "名字", placeholder: "名字", ..Default::default() });
            }
            let save = part(popup, 52);
            let r = Rect::new(body.x + body.w - 90.0, body.y + body.h - 36.0, 90.0, 36.0);
            if forms::button(c, ui, save, r, "保存", ButtonStyle::default()) {
                ui.set_flag(id("dialog.saved"), true);
                ui.close(popup);
                c.animate();
            }
        }));
    }
    let text = if ui.flag(id("dialog.saved")) { "已保存" } else { "" };
    note(c, ui, area, 50.0, text);
}

pub fn drawer(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let sides = [("从下方", Side::Bottom), ("从上方", Side::Top), ("从左侧", Side::Left), ("从右侧", Side::Right)];
    for (i, (name, side)) in sides.into_iter().enumerate() {
        let popup = part(id("drawer"), i);
        let r = at(ui, area, i as f32 * 110.0, 0.0, 100.0, 36.0);
        s::opener(c, ui, id(name), r, name, popup);
        s::drawer(ui, popup, side, "抽屉");
    }
}

const ACCOUNT: &[Menu] = &[
    Menu::Label("我的账户"),
    Menu::Item("个人资料", "Ctrl P"),
    Menu::Item("账单", ""),
    Menu::Separator,
    Menu::Sub("邀请成员", INVITE),
    Menu::Check("状态栏", "dd.status"),
    Menu::Radio("靠上", "dd.position", 0),
    Menu::Radio("靠下", "dd.position", 1),
    Menu::Separator,
    Menu::Disabled("API"),
    Menu::Danger("退出登录"),
];
const INVITE: &[Menu] = &[Menu::Item("邮件邀请", ""), Menu::Item("链接邀请", "")];

pub fn dropdown_menu(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let menu = id("dd");
    let r = at(ui, area, 0.0, 0.0, 130.0, 36.0);
    s::dropdown(c, ui, menu, r, "打开菜单", ACCOUNT);
    let text = format!("选择了：{}", s::last_choice(ui, part(menu, 100)));
    note(c, ui, area, 48.0, &text);
}

pub fn hover_card(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let sides = [("上方卡片", Side::Top), ("下方卡片", Side::Bottom), ("左侧卡片", Side::Left), ("右侧卡片", Side::Right)];
    for (i, (name, side)) in sides.into_iter().enumerate() {
        let target = id(name);
        let r = at(ui, area, 30.0 + i as f32 * 150.0, 160.0, 100.0, 36.0);
        let style = ButtonStyle { variant: Variant::Link, ..Default::default() };
        forms::button(c, ui, target, r, name, style);
        s::hover_card(c, ui, target, r, side, "Loog", "零依赖的 GPU 渲染引擎，停下不动就不出帧。");
    }
}

const FILE: &[Menu] = &[Menu::Item("新建标签页", "Ctrl T"), Menu::Item("新建窗口", "Ctrl N"), Menu::Sub("分享", SHARE), Menu::Separator, Menu::Item("打印", "Ctrl P")];
const SHARE: &[Menu] = &[Menu::Item("邮件", ""), Menu::Item("信息", "")];
const EDIT: &[Menu] = &[Menu::Item("撤销", "Ctrl Z"), Menu::Item("重做", "Ctrl Y")];
const VIEW: &[Menu] = &[Menu::Check("书签栏", "mb.bookmarks"), Menu::Radio("浅色", "mb.theme", 0), Menu::Radio("深色调", "mb.theme", 1)];

pub fn menubar(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let bar = id("mb");
    let r = at(ui, area, 0.0, 0.0, 360.0, 36.0);
    s::menubar(c, ui, bar, r, &[("文件", FILE), ("编辑", EDIT), ("视图", VIEW)]);
    let chosen: String = (0..3).map(|i| s::last_choice(ui, part(part(bar, i), 100)).to_string()).collect();
    note(c, ui, area, 48.0, &format!("选择了：{chosen}"));
}

const PRODUCTS: s::Links = &[("渲染引擎", "实例化绘制与局部重绘"), ("组件库", "六十六个组件"), ("工作台", "全部组件一处查看")];
const GUIDES: s::Links = &[("快速上手", "五分钟跑起来"), ("主题", "浅色与深色")];

pub fn navigation_menu(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let nav = id("navmenu");
    let r = at(ui, area, 0.0, 0.0, 500.0, 36.0);
    s::navigation_menu(c, ui, nav, r, &[("产品", PRODUCTS), ("指南", GUIDES), ("文档", &[])]);
    let text = format!("打开了：{}", ui.text(nav));
    note(c, ui, area, 240.0, &text);
}

pub fn pagination(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let r = at(ui, area, 0.0, 0.0, 500.0, 36.0);
    let page = s::pagination(c, ui, id("pages"), r, 12, s::Pages::Numbers);
    note(c, ui, area, 44.0, &format!("当前第 {page} 页"));
    let r = at(ui, area, 0.0, 80.0, 200.0, 36.0);
    let page = s::pagination(c, ui, id("pages.arrows"), r, 3, s::Pages::Arrows);
    note(c, ui, area, 124.0, &format!("只有前后按钮：第 {page} 页"));
}

pub fn popover(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    for (i, (name, align)) in [("左对齐弹出", 0.0), ("居中弹出", 0.5), ("右对齐弹出", 1.0)].into_iter().enumerate() {
        let trigger = id(name);
        let r = at(ui, area, 80.0 + i as f32 * 180.0, 0.0, 120.0, 36.0);
        s::popover(c, ui, trigger, r, name, align, (240.0, 130.0), Box::new(move |ui, c, inner| {
            kit::label(c, ui, Rect::new(inner.x, inner.y, inner.w, 20.0), TEXT, ui.theme.foreground, "尺寸设置");
            kit::label(c, ui, Rect::new(inner.x, inner.y + 24.0, inner.w, 18.0), SMALL, ui.theme.muted_foreground, "调整浮层里的宽度");
            let r = Rect::new(inner.x, inner.y + 52.0, inner.w, 34.0);
            let width = part(trigger, 5);
            forms::input(c, ui, width, r, Entry { name: "宽度", placeholder: "宽度", ..Default::default() });
        }));
    }
}

pub fn sheet(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let sides = [("右侧面板", Side::Right, true), ("左侧面板", Side::Left, true), ("顶部面板", Side::Top, true), ("底部无按钮", Side::Bottom, false)];
    for (i, (name, side, close)) in sides.into_iter().enumerate() {
        let popup = part(id("sheet"), i);
        let r = at(ui, area, i as f32 * 130.0, 0.0, 120.0, 36.0);
        s::opener(c, ui, id(name), r, name, popup);
        s::sheet(ui, popup, side, close, "编辑资料", Box::new(move |ui, c, body| {
            let r = Rect::new(body.x, body.y, body.w.min(280.0), 34.0);
            forms::input(c, ui, part(popup, 60), r, Entry { name: "姓名", placeholder: "姓名", ..Default::default() });
        }));
    }
}

const SECTIONS: &[Section] = &[
    Section {
        title: "平台",
        items: &[("游乐场", Icon::Send, "", &["历史", "收藏"]), ("模型", Icon::Image, "3", &[])],
    },
    Section { title: "项目", items: &[("设计工程", Icon::Folder, "", &[]), ("市场", Icon::User, "", &[])] },
];

pub fn sidebar(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let demos = [("sb.icons", "图标收起（Ctrl+B）", Collapse::Icons, false), ("sb.away", "右侧整个移出", Collapse::Away, true)];
    for (i, (name, title, collapse, right)) in demos.into_iter().enumerate() {
        let y = i as f32 * 300.0;
        note(c, ui, area, y, title);
        let frame = kit::flip(ui, Rect::new(area.x, area.y + y + 22.0, 520.0, 266.0), area);
        let rest = s::sidebar(c, ui, id(name), frame, SECTIONS, collapse, right);
        let chosen = ui.text(id(name)).to_string();
        kit::centered(c, rest, TEXT, ui.theme.muted_foreground, &chosen);
    }
}

pub fn tabs(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let items = [("账户", Some(Icon::User)), ("密码", None), ("!停用页", None)];
    let r = at(ui, area, 0.0, 0.0, 300.0, 36.0);
    let chosen = s::tabs(c, ui, id("tabs.boxed"), r, &items, TabStyle::default());
    note(c, ui, area, 44.0, ["账户设置的内容", "密码设置的内容", ""][chosen.min(2)]);
    let r = at(ui, area, 0.0, 80.0, 300.0, 36.0);
    let items = [("概览", None), ("分析", None), ("报表", None)];
    s::tabs(c, ui, id("tabs.line"), r, &items, TabStyle { line: true, ..Default::default() });
    let r = at(ui, area, 0.0, 150.0, 100.0, 110.0);
    let items = [("常规", None), ("外观", None), ("快捷键", None)];
    s::tabs(c, ui, id("tabs.side"), r, &items, TabStyle { vertical: true, ..Default::default() });
}

pub fn toast(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let kinds = [
        ("默认通知", Kind::Plain, "事件已创建", "撤销"),
        ("成功通知", Kind::Success, "保存成功", ""),
        ("信息通知", Kind::Info, "新版本可用", ""),
        ("警告通知", Kind::Warning, "磁盘空间不足", ""),
        ("错误通知", Kind::Error, "上传失败", ""),
        ("异步任务", Kind::Loading, "正在上传…", ""),
    ];
    let job = id("toast.job");
    for (i, (name, kind, text, action)) in kinds.into_iter().enumerate() {
        let r = at(ui, area, (i % 3) as f32 * 130.0, (i / 3) as f32 * 46.0, 120.0, 36.0);
        let style = ButtonStyle { variant: Variant::Outline, ..Default::default() };
        if forms::button(c, ui, id(name), r, name, style) {
            let serial = ui.toast(kind, text, action);
            if kind == Kind::Loading {
                ui.set_number(job, serial as f32);
                c.animate();
            }
        }
    }
    let serial = ui.number(job) as u32;
    if serial > 0 {
        let r = at(ui, area, 0.0, 96.0, 160.0, 36.0);
        if forms::button(c, ui, id("完成任务"), r, "完成任务", ButtonStyle::default()) {
            ui.resolve_toast(serial, Kind::Success, "上传完成");
            ui.set_number(job, 0.0);
            c.animate();
        }
    }
    note(c, ui, area, 140.0, &format!("操作：{}", ui.text(id("toast.action"))));
    s::toaster(c, ui);
}

pub fn tooltip(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let sides = [("提示在上", Side::Top), ("提示在下", Side::Bottom), ("提示在左", Side::Left), ("提示在右", Side::Right)];
    for (i, (name, side)) in sides.into_iter().enumerate() {
        let target = id(name);
        let r = at(ui, area, 60.0 + i as f32 * 180.0, 60.0, 100.0, 36.0);
        let style = ButtonStyle { variant: Variant::Outline, ..Default::default() };
        forms::button(c, ui, target, r, name, style);
        s::tooltip(c, ui, target, r, side, "加入书库", "");
    }
    let save = id("带快捷键");
    let r = at(ui, area, 60.0, 130.0, 100.0, 36.0);
    forms::button(c, ui, save, r, "带快捷键", ButtonStyle::default());
    s::tooltip(c, ui, save, r, Side::Bottom, "保存", "Ctrl S");
    // A disabled button cannot be hovered, so its frame carries the tooltip.
    let off = id("off.frame");
    let r = at(ui, area, 240.0, 130.0, 100.0, 36.0);
    let look = ui.add(loog_ui::Node::new(off, loog_render::Role::Group, "停用按钮说明", r, loog_ui::Behaviour::Press));
    forms::button(c, ui, id("暂不可用"), r, "暂不可用", ButtonStyle { disabled: true, ..Default::default() });
    loog_ui::kit::ring(c, ui, r, ui.theme.radius, look.ring);
    s::tooltip(c, ui, off, r, Side::Bottom, "即将开放", "");
}
