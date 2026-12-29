use loog_render::{Canvas, Image, Rect};
use loog_ui::display::{self as d, Avatar, Badge, Block, Carousel, Media, Row, Surface};
use loog_ui::forms::{self, ButtonStyle, Range, Size, Tick, Variant};
use loog_ui::icons::Icon;
use loog_ui::kit::{self, SMALL, TEXT};
use loog_ui::surfaces::{self as s, Menu};
use loog_ui::{id, part, Ui};

fn at(ui: &Ui, area: Rect, x: f32, y: f32, w: f32, h: f32) -> Rect {
    kit::flip(ui, Rect::new(area.x + x, area.y + y, w, h), area)
}

fn note(c: &mut Canvas<'_>, ui: &Ui, area: Rect, y: f32, text: &str) {
    let r = Rect::new(area.x, area.y + y, area.w, 18.0);
    kit::label(c, ui, r, SMALL, ui.theme.muted_foreground, text);
}

/// A gradient standing in for a photograph. One handle each: a new handle
/// would be a new texture.
pub fn picture(which: usize) -> Image {
    fn make(tint: [u8; 3]) -> Image {
        Image::rgba(64, 64, move || {
            (0..64 * 64)
                .flat_map(|i| {
                    let (x, y) = ((i % 64) as u8, (i / 64) as u8);
                    [tint[0].saturating_add(x * 2), tint[1].saturating_add(y * 2), tint[2], 255]
                })
                .collect()
        })
    }
    thread_local! {
        static ALL: [Image; 3] = [make([30, 60, 180]), make([150, 40, 60]), make([20, 120, 80])];
    }
    ALL.with(|all| all[which % 3].clone())
}

pub fn accordion(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    const ITEMS: &[d::Fold] = &[
        ("它无障碍吗？", "是的，遵循 WAI-ARIA 的做法。", false),
        ("它有样式吗？", "有默认样式，可按主题变量调整。", false),
        ("它有动画吗？", "展开与收起不占用空闲时的帧。", false),
    ];
    const BOXED: &[d::Fold] = &[
        ("订阅与计费", "按月计费，随时取消。", false),
        ("企业功能（停用）", "暂未开放。", true),
        ("数据安全", "数据只保存在本机。", false),
    ];
    note(c, ui, area, 0.0, "单开");
    d::accordion(c, ui, id("acc.single"), at(ui, area, 0.0, 22.0, 360.0, 0.0), ITEMS, false, false);
    note(c, ui, area, 260.0, "多开");
    d::accordion(c, ui, id("acc.multi"), at(ui, area, 0.0, 282.0, 360.0, 0.0), &ITEMS[..2], true, false);
    let r = at(ui, area, 390.0, 22.0, 380.0, 0.0);
    d::accordion(c, ui, id("acc.boxed"), r, BOXED, false, true);
}

pub fn alert(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let count = id("alert.count");
    d::alert(c, ui, id("alert.plain"), at(ui, area, 0.0, 0.0, 520.0, 64.0), "付款成功", "收据已发送到你的邮箱。", false, "");
    d::alert(c, ui, id("alert.bad"), at(ui, area, 0.0, 80.0, 520.0, 64.0), "付款失败", "请检查卡片信息后重试。", true, "");
    if d::alert(c, ui, id("alert.act"), at(ui, area, 0.0, 160.0, 520.0, 64.0), "深色模式可用", "在设置里开启。", false, "开启") {
        ui.set_number(count, ui.number(count) + 1.0);
        c.animate();
    }
    let text = format!("已开启 {} 次", ui.number(count));
    note(c, ui, area, 240.0, &text);
}

pub fn aspect_ratio(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let kinds = [("16:9 图片", 16.0 / 9.0, 320.0), ("1:1 图片", 1.0, 180.0), ("9:16 图片", 9.0 / 16.0, 150.0)];
    let mut x = 0.0;
    for (i, (name, ratio, width)) in kinds.into_iter().enumerate() {
        let r = at(ui, area, x, 0.0, width, width / ratio);
        d::aspect_ratio(c, ui, id(name), r.x, r.y, width, ratio, &picture(i), name);
        x += width + 24.0;
    }
}

/// The leading edge of a slot, for what takes only that.
fn start(ui: &Ui, r: Rect) -> f32 {
    if ui.rtl { r.x + r.w } else { r.x }
}

pub fn avatar(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let photo = picture(0);
    let kinds = [("Ada Lovelace", Some(&photo), 32.0, false), ("Grace Hopper", None, 40.0, true), ("林 小明", None, 52.0, false)];
    for (i, (name, image, size, badge)) in kinds.into_iter().enumerate() {
        let r = at(ui, area, i as f32 * 70.0, 0.0, size, size);
        d::avatar(c, ui, part(id("avatar"), i), r.x, r.y, Avatar { name, image, size, badge });
    }
    note(c, ui, area, 70.0, "重叠组");
    let r = at(ui, area, 0.0, 94.0, 200.0, 36.0);
    d::avatar_group(c, ui, id("avatar.group"), start(ui, r), r.y, &["Ann Bee", "Carl Dee", "Eve Fox", "Gus Hu", "Ida Jo", "Kim Lee"], 3);
}

pub fn badge(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let variants = [
        ("默认", Variant::Default),
        ("次要", Variant::Secondary),
        ("危险", Variant::Destructive),
        ("描边", Variant::Outline),
        ("幽灵", Variant::Ghost),
        ("链接徽标", Variant::Link),
    ];
    let mut x = 0.0;
    for (i, (name, variant)) in variants.into_iter().enumerate() {
        let r = at(ui, area, x, 0.0, 80.0, 22.0);
        x += d::badge(c, ui, part(id("badge"), i), start(ui, r), r.y, name, Badge { variant, ..Default::default() }) + 10.0;
    }
    if ui.fired(part(id("badge"), 5)) {
        ui.set_number(id("badge.count"), ui.number(id("badge.count")) + 1.0);
    }
    let r = at(ui, area, 0.0, 40.0, 100.0, 22.0);
    d::badge(c, ui, id("badge.icon"), start(ui, r), r.y, "已验证", Badge { icon: Some(Icon::Check), ..Default::default() });
    let r = at(ui, area, 120.0, 40.0, 100.0, 22.0);
    let o = Badge { variant: Variant::Secondary, spinner: true, ..Default::default() };
    d::badge(c, ui, id("badge.busy"), start(ui, r), r.y, "生成中", o);
    let text = format!("链接点了 {} 次", ui.number(id("badge.count")));
    note(c, ui, area, 80.0, &text);
}

pub fn card(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let login = id("card.login");
    let r = at(ui, area, 0.0, 0.0, 340.0, 230.0);
    let body = d::card(c, ui, login, r, "登录账户", "输入邮箱继续", "注册", &["登录", "用其他方式"], false);
    let field = forms::Entry { name: "邮箱", placeholder: "name@example.com", ..Default::default() };
    forms::input(c, ui, id("card.mail"), Rect::new(body.x, body.y + 6.0, body.w, 34.0), field);
    let r = at(ui, area, 370.0, 0.0, 280.0, 120.0);
    let body = d::card(c, ui, id("card.small"), r, "小号卡片", "更紧的内边距", "", &[], true);
    kit::label(c, ui, Rect::new(body.x, body.y, body.w, 20.0), TEXT, ui.theme.foreground, "内容区域");
    for (part_id, name) in [(part(login, 1), "注册"), (part(login, 10), "登录"), (part(login, 11), "用其他方式")] {
        if ui.fired(part_id) {
            ui.set_text(id("card.last"), name);
        }
    }
    let text = format!("按了：{}", ui.text(id("card.last")));
    note(c, ui, area, 250.0, &text);
}

pub fn carousel(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let r = at(ui, area, 50.0, 0.0, 300.0, 180.0);
    let shown = d::carousel(c, ui, id("car.row"), r, 5, Carousel::default());
    note(c, ui, area, 196.0, &format!("横向：第 {} 页", shown + 1));
    let r = at(ui, area, 450.0, 44.0, 240.0, 160.0);
    let shown = d::carousel(c, ui, id("car.column"), r, 3, Carousel { vertical: true, wraps: true });
    note(c, ui, area, 260.0, &format!("纵向循环：第 {} 页", shown + 1));
}

pub fn chart(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let months = ["一月", "二月", "三月", "四月", "五月", "六月"];
    let series: &[(&str, &[f32])] =
        &[("桌面", &[186.0, 305.0, 237.0, 73.0, 209.0, 214.0]), ("移动", &[80.0, 200.0, 120.0, 190.0, 130.0, 140.0])];
    let r = at(ui, area, 0.0, 0.0, 620.0, 320.0);
    d::chart(c, ui, id("chart"), r, &months, series);
}

pub fn collapsible(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let r = at(ui, area, 0.0, 0.0, 320.0, 36.0);
    let open = d::collapsible(c, ui, id("fold"), r, "收藏了 3 个仓库");
    let inside = at(ui, area, 0.0, 44.0, 320.0, 3.0 * 38.0 + 80.0);
    d::folding(c, ui, id("fold"), open, inside, |c, ui| {
        let mut y = 44.0;
        for name in ["loog/render", "loog/ui", "loog/gallery"] {
            d::item(c, ui, id(name), at(ui, area, 0.0, y, 320.0, 32.0), Media::Icon(Icon::Folder), name, "", Surface::Outline, "", false);
            y += 38.0;
        }
        let r = at(ui, area, 20.0, y, 300.0, 36.0);
        let open = d::collapsible(c, ui, id("fold.inner"), r, "嵌套：更多");
        let r = at(ui, area, 20.0, y + 44.0, 300.0, 32.0);
        d::folding(c, ui, id("fold.inner"), open, r, |c, ui| {
            d::item(c, ui, id("fold.leaf"), r, Media::Icon(Icon::File), "里层条目", "", Surface::Muted, "", false);
        });
    });
}

const ROW_MENU: &[Menu] = &[Menu::Item("复制编号", ""), Menu::Item("查看详情", ""), Menu::Separator, Menu::Danger("删除")];

const PAYMENTS: [(&str, &str, &str, f32); 24] = [
    ("ken99@example.com", "成功", "¥316.00", 316.0),
    ("abe45@example.com", "成功", "¥242.00", 242.0),
    ("monserrat44@example.com", "处理中", "¥837.00", 837.0),
    ("silas22@example.com", "成功", "¥874.00", 874.0),
    ("carmella@example.com", "失败", "¥721.00", 721.0),
    ("lee12@example.com", "待付款", "¥100.00", 100.0),
    ("mia07@example.com", "成功", "¥55.00", 55.0),
    ("noah81@example.com", "处理中", "¥410.00", 410.0),
    ("zoe33@example.com", "成功", "¥99.00", 99.0),
    ("ivan56@example.com", "失败", "¥640.00", 640.0),
    ("olga18@example.com", "成功", "¥205.00", 205.0),
    ("pete64@example.com", "待付款", "¥18.00", 18.0),
    ("quin29@example.com", "成功", "¥730.00", 730.0),
    ("rita90@example.com", "成功", "¥61.00", 61.0),
    ("sam11@example.com", "处理中", "¥480.00", 480.0),
    ("tina73@example.com", "成功", "¥350.00", 350.0),
    ("uma02@example.com", "失败", "¥275.00", 275.0),
    ("vic48@example.com", "成功", "¥920.00", 920.0),
    ("wen36@example.com", "待付款", "¥130.00", 130.0),
    ("xia25@example.com", "成功", "¥560.00", 560.0),
    ("yan59@example.com", "成功", "¥47.00", 47.0),
    ("zed14@example.com", "处理中", "¥815.00", 815.0),
    ("amy70@example.com", "成功", "¥390.00", 390.0),
    ("bob83@example.com", "失败", "¥265.00", 265.0),
];

pub fn data_table(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    thread_local! {
        static ROWS: Vec<Row<'static>> =
            PAYMENTS.iter().map(|&(mail, state, money, amount)| Row { cells: [mail, state, money], amount }).collect();
    }
    let table = id("payments");
    let r = at(ui, area, 0.0, 0.0, area.w.min(700.0), area.h - 30.0);
    ROWS.with(|rows| d::data_table(c, ui, table, r, ["邮箱", "状态", "金额"], rows, ROW_MENU));
    for row in 0..PAYMENTS.len() {
        let popup = part(part(table, 3000 + row), 100);
        let choice = s::last_choice(ui, popup).to_string();
        if !choice.is_empty() {
            ui.set_text(id("payments.done"), &format!("{}：{choice}", PAYMENTS[row].0));
            ui.set_text(part(popup, 2), "");
            c.animate();
        }
    }
    let text = format!("行操作：{}", ui.text(id("payments.done")));
    note(c, ui, area, area.h - 20.0, &text);
}

pub fn direction(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let which = id("direction");
    let picked = (0..2).find(|&i| ui.fired(part(which, i)));
    match picked {
        Some(i) => {
            ui.set_flag(id("rtl"), i == 1);
            ui.rtl = i == 1;
            c.animate();
        }
        None => ui.set_number(which, f32::from(u8::from(ui.flag(id("rtl"))))),
    }
    let r = at(ui, area, 0.0, 0.0, 240.0, 70.0);
    forms::radio_group(c, ui, which, r, &[("从左到右排版", ""), ("从右到左排版", "")], Tick::default());
    let r = at(ui, area, 0.0, 90.0, 360.0, 64.0);
    d::item(c, ui, id("dir.item"), r, Media::Avatar("Dir Sample"), "方向示例", "图标、文字与按钮一起镜像", Surface::Outline, "操作", false);
    let r = at(ui, area, 0.0, 170.0, 360.0, 36.0);
    d::progress(c, ui, id("dir.progress"), r, "进度随方向填充", 30.0);
}

pub fn empty(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let kinds = [
        ("empty.outline", Icon::Folder, "还没有项目", "创建第一个项目开始使用。", &["创建项目", "导入项目"][..], false),
        ("empty.muted", Icon::Info, "没有通知", "有新消息时会出现在这里。", &["刷新"][..], true),
        ("empty.avatar", Icon::User, "成员不在线", "可以先给对方留言。", &["留言"][..], false),
    ];
    for (i, (name, mark, title, text, actions, filled)) in kinds.into_iter().enumerate() {
        let r = at(ui, area, (i % 2) as f32 * 340.0, (i / 2) as f32 * 180.0, 320.0, 164.0);
        if let Some(n) = d::empty(c, ui, id(name), r, mark, title, text, actions, filled) {
            ui.set_text(id("empty.last"), actions[n]);
            c.animate();
        }
    }
    let text = format!("按了：{}", ui.text(id("empty.last")));
    note(c, ui, area, 370.0, &text);
}

pub fn item(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let pressed = |c: &mut Canvas<'_>, ui: &mut Ui, hit: bool, name: &str| {
        if hit {
            ui.set_text(id("item.last"), name);
            c.animate();
        }
    };
    let r = at(ui, area, 0.0, 0.0, 380.0, 64.0);
    let hit = d::item(c, ui, id("item.default"), r, Media::Icon(Icon::Info), "默认条目", "标题、说明与操作", Surface::Plain, "查看", false);
    pressed(c, ui, hit, "查看");
    let r = at(ui, area, 0.0, 74.0, 380.0, 52.0);
    let hit = d::item(c, ui, id("item.outline"), r, Media::Avatar("Er Ko"), "描边条目", "带头像", Surface::Outline, "添加", false);
    pressed(c, ui, hit, "添加");
    let r = at(ui, area, 0.0, 136.0, 380.0, 36.0);
    d::item(c, ui, id("item.muted"), r, Media::Icon(Icon::Check), "紧凑条目", "", Surface::Muted, "", false);
    let r = at(ui, area, 0.0, 182.0, 380.0, 64.0);
    let hit = d::item(c, ui, id("item.link"), r, Media::Image(&picture(1)), "链接条目", "整行可以按", Surface::Outline, "", true);
    pressed(c, ui, hit, "链接条目");
    note(c, ui, area, 260.0, "分组");
    c.outline(at(ui, area, 0.0, 282.0, 380.0, 104.0), 8.0, 1.0, loog_render::Color::TRANSPARENT, ui.theme.border);
    for (i, name) in ["甲成员", "乙成员"].into_iter().enumerate() {
        let r = at(ui, area, 0.0, 282.0 + i as f32 * 52.0, 380.0, 52.0);
        d::item(c, ui, id(name), r, Media::Avatar(name), name, "组内条目", Surface::Plain, "", false);
    }
    d::separator(c, ui, id("item.rule"), at(ui, area, 8.0, 334.0, 364.0, 1.0));
    let text = format!("按了：{}", ui.text(id("item.last")));
    note(c, ui, area, 396.0, &text);
}

pub fn kbd(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let mut x = 0.0;
    for (i, key) in ["⌘", "⇧", "⌥", "⌃", "Esc", "Enter"].into_iter().enumerate() {
        let r = at(ui, area, x, 0.0, 22.0, 22.0);
        x += d::kbd_group(c, ui, part(id("kbd"), i), start(ui, r), r.y, &[key]) + 8.0;
    }
    for (i, chord) in [&["Ctrl", "B"][..], &["Ctrl", "Shift", "P"][..]].into_iter().enumerate() {
        let r = at(ui, area, 0.0, 40.0 + i as f32 * 32.0, 200.0, 22.0);
        d::kbd_group(c, ui, part(id("kbd.chord"), i), start(ui, r), r.y, chord);
    }
}

pub fn progress(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let amount = id("progress.amount");
    let value = ui.number_or(amount, 33.0);
    let r = at(ui, area, 0.0, 0.0, 360.0, 36.0);
    d::progress(c, ui, id("progress.labelled"), r, "上传进度", value);
    let r = at(ui, area, 0.0, 52.0, 360.0, 8.0);
    d::progress(c, ui, id("progress.plain"), r, "纯进度条", value);
    let r = at(ui, area, 0.0, 80.0, 360.0, 24.0);
    forms::slider(c, ui, &[amount], "调节进度", r, Range::default());
}

pub fn resizable(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let r = at(ui, area, 0.0, 0.0, 420.0, 180.0);
    let (a, b) = d::resizable(c, ui, id("split.row"), r, "左右分栏", false);
    kit::centered(c, a, TEXT, ui.theme.foreground, "左栏");
    kit::centered(c, b, TEXT, ui.theme.foreground, "右栏");
    let r = at(ui, area, 0.0, 200.0, 420.0, 220.0);
    let (a, b) = d::resizable(c, ui, id("split.column"), r, "上下分栏", true);
    kit::centered(c, a, TEXT, ui.theme.foreground, "上栏");
    kit::centered(c, b, TEXT, ui.theme.foreground, "下栏");
}

pub fn scroll_area(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let r = at(ui, area, 0.0, 0.0, 220.0, 280.0);
    d::scroll_area(c, ui, id("versions"), r, "版本列表", 40.0 * 30.0 + 12.0, false, |c, ui, x, y| {
        for i in 0..40 {
            let row = Rect::new(x + 12.0, y + 6.0 + i as f32 * 30.0, 196.0, 30.0);
            let text = format!("v1.2.0-beta.{}", 40 - i);
            kit::label(c, ui, row, TEXT, ui.theme.foreground, &text);
            let rule = kit::flip(ui, Rect::new(row.x, row.y + 29.0, row.w - 8.0, 1.0), row);
            d::separator(c, ui, part(id("versions.rule"), i), rule);
        }
    });
    let r = at(ui, area, 260.0, 0.0, 380.0, 160.0);
    d::scroll_area(c, ui, id("shots"), r, "图片行", 8.0 * 132.0 + 12.0, true, |c, ui, x, y| {
        for i in 0..8 {
            // From the leading edge, scrolling included.
            let at = kit::flip(ui, Rect::new(x + 12.0 + i as f32 * 132.0, y + 14.0, 120.0, 120.0), r);
            c.image(at, &picture(i), loog_render::ImageStyle { radius: 8.0, ..Default::default() });
            kit::centered(c, at, TEXT, loog_render::Color::WHITE, &format!("作品 {}", i + 1));
        }
    });
}

pub fn separator(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    kit::label(c, ui, at(ui, area, 0.0, 0.0, 300.0, 22.0), TEXT, ui.theme.foreground, "Loog 组件库");
    note(c, ui, area, 24.0, "一套自绘组件");
    d::separator(c, ui, id("rule.across"), at(ui, area, 0.0, 52.0, 320.0, 1.0));
    for (i, name) in ["博客", "文档", "源码"].into_iter().enumerate() {
        let x = i as f32 * 80.0;
        kit::label(c, ui, at(ui, area, x, 62.0, 60.0, 22.0), TEXT, ui.theme.foreground, name);
        if i < 2 {
            d::separator(c, ui, part(id("rule.down"), i), at(ui, area, x + 66.0, 62.0, 1.0, 22.0));
        }
    }
}

pub fn skeleton(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let key = id("skeleton");
    d::skeleton(c, ui, part(key, 0), at(ui, area, 0.0, 0.0, 48.0, 48.0), 24.0);
    d::skeleton(c, ui, part(key, 1), at(ui, area, 60.0, 6.0, 220.0, 14.0), 6.0);
    d::skeleton(c, ui, part(key, 2), at(ui, area, 60.0, 28.0, 170.0, 14.0), 6.0);
    d::skeleton(c, ui, part(key, 3), at(ui, area, 0.0, 70.0, 280.0, 130.0), 10.0);
    for i in 0..3 {
        let y = 214.0 + i as f32 * 22.0;
        d::skeleton(c, ui, part(key, 4 + i), at(ui, area, 0.0, y, 280.0 - i as f32 * 40.0, 14.0), 6.0);
    }
    for row in 0..4 {
        for col in 0..3 {
            let r = at(ui, area, 320.0 + col as f32 * 110.0, row as f32 * 28.0, 100.0, 18.0);
            d::skeleton(c, ui, part(key, 10 + row * 3 + col), r, 4.0);
        }
    }
}

pub fn spinner(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let mut x = 0.0;
    for (i, size) in [14.0, 20.0, 28.0, 40.0].into_iter().enumerate() {
        let r = at(ui, area, x, 0.0, size, size);
        d::spinner(c, ui, part(id("spin"), i), r.x, r.y, size);
        x += size + 20.0;
    }
    let style = ButtonStyle { loading: true, variant: Variant::Outline, size: Size::Sm, ..Default::default() };
    forms::button(c, ui, id("spin.button"), at(ui, area, 0.0, 60.0, 110.0, 32.0), "处理中", style);
    let r = at(ui, area, 130.0, 65.0, 100.0, 22.0);
    d::badge(c, ui, id("spin.badge"), start(ui, r), r.y, "同步中", Badge { spinner: true, ..Default::default() });
}

pub fn table(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let rows: &[&[&str]] = &[
        &["INV001", "已支付", "银行卡", "¥250.00"],
        &["INV002", "待处理", "PayPal", "¥150.00"],
        &["INV003", "未支付", "转账", "¥350.00"],
        &["INV004", "已支付", "银行卡", "¥450.00"],
    ];
    let invoices = id("invoices");
    let r = at(ui, area, 0.0, 0.0, 640.0, 0.0);
    d::table(c, ui, invoices, r, "最近的账单", &["账单", "状态", "方式", "金额"], rows, ("合计", "¥1200.00"), ROW_MENU);
    for row in 0..rows.len() {
        let popup = part(part(invoices, 500 + row), 100);
        let choice = s::last_choice(ui, popup).to_string();
        if !choice.is_empty() {
            ui.set_text(id("invoices.done"), &format!("{}：{choice}", rows[row][0]));
            ui.set_text(part(popup, 2), "");
            c.animate();
        }
    }
    let text = format!("行操作：{}", ui.text(id("invoices.done")));
    note(c, ui, area, 230.0, &text);
}

pub fn typography(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let blocks = [
        Block::Heading(1, "笑税的故事"),
        Block::Lead("一个关于国王和玩笑的小故事。"),
        Block::Heading(2, "国王的计划"),
        Block::Paragraph("从前在一个遥远的地方，有一位很懒的国王，整天躺在宝座上。有一天大臣们带来一个难题：国库快要空了。他想了很久，决定向人们的玩笑征税。"),
        Block::Quote("他说：人们每讲一个笑话，就应当缴税。"),
        Block::Heading(3, "税率"),
        Block::Bullet("一级双关：五个铜板"),
        Block::Bullet("二级俏皮话：十个铜板"),
        Block::Code("cargo run --release"),
    ];
    let r = at(ui, area, 0.0, 0.0, 460.0, area.h);
    let used = d::typography(c, ui, id("prose"), r, &blocks);
    let rows: &[&[&str]] = &[&["空国库", "心情差"], &["半满", "一般"], &["满", "很高兴"]];
    let r = at(ui, area, 0.0, used + 8.0, 360.0, 0.0);
    d::table(c, ui, id("prose.table"), r, "国库与心情", &["国库", "心情"], rows, ("合计", "三档"), &[]);
}
