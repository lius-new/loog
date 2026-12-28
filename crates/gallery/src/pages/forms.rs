use loog_ui::layout::Flow;
use loog_render::{Canvas, Rect};
use loog_ui::forms::{self, *};
use loog_ui::icons::Icon;
use loog_ui::kit::{self, SMALL, TEXT};
use loog_ui::{id, part, Filter, Ui};

fn caption(c: &mut Canvas<'_>, ui: &Ui, x: f32, y: f32, w: f32, text: &str) {
    kit::label(c, ui, Rect::new(x, y, w, 18.0), SMALL, ui.theme.muted_foreground, text);
}

/// Places things in a row from the leading side, wrapping.
/// The next place in a flow of controls, mirrored when laying out from the right.
fn take(flow: &mut Flow, ui: &Ui, area: Rect, w: f32, h: f32) -> Rect {
    kit::flip(ui, flow.take(w, h), area)
}

pub fn button(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let clicks = id("button.count");
    let mut flow = Flow::new(area, 12.0);
    let variants = [
        ("Default", Variant::Default),
        ("Outline", Variant::Outline),
        ("Secondary", Variant::Secondary),
        ("Ghost", Variant::Ghost),
        ("Destructive", Variant::Destructive),
        ("Link", Variant::Link),
    ];
    let mut pressed = 0;
    for (name, variant) in variants {
        let style = ButtonStyle { variant, ..Default::default() };
        let w = button_width(c, name, style);
        let r = take(&mut flow, ui, area, w, 36.0);
        pressed += u32::from(forms::button(c, ui, id(name), r, name, style));
    }
    flow.next_line(16.0);
    for (name, size) in [("超小", Size::Xs), ("小号", Size::Sm), ("默认", Size::Md), ("大号", Size::Lg)] {
        let style = ButtonStyle { size, variant: Variant::Outline, ..Default::default() };
        let w = button_width(c, name, style);
        let r = take(&mut flow, ui, area, w, size.height());
        pressed += u32::from(forms::button(c, ui, id(name), r, name, style));
    }
    let icon_only = ButtonStyle { icon: Some(Icon::Plus), variant: Variant::Outline, ..Default::default() };
    let r = take(&mut flow, ui, area, 36.0, 36.0);
    pressed += u32::from(forms::button(c, ui, id("icon"), r, "", icon_only));
    flow.next_line(12.0);
    let with_icon = ButtonStyle { icon: Some(Icon::Send), ..Default::default() };
    for (name, style) in [
        ("发送", with_icon),
        ("已禁用", ButtonStyle { disabled: true, ..Default::default() }),
        ("请稍候", ButtonStyle { loading: true, variant: Variant::Secondary, ..Default::default() }),
    ] {
        let w = button_width(c, name, style);
        let r = take(&mut flow, ui, area, w, 36.0);
        pressed += u32::from(forms::button(c, ui, id(name), r, name, style));
    }
    if pressed > 0 {
        ui.set_number(clicks, ui.number(clicks) + pressed as f32);
    }
    let text = format!("按下次数：{}", ui.number(clicks));
    caption(c, ui, area.x, area.y + flow.height() + 16.0, area.w, &text);
}

pub fn button_group(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let last = id("group.last");
    let r = kit::flip(ui, Rect::new(area.x, area.y, 300.0, 36.0), area);
    if let Some(i) = loog_ui::forms::button_group(c, ui, id("group.row"), r, &["归档", "举报", "稍后"], false) {
        ui.set_number(last, i as f32 + 1.0);
    }
    let r = kit::flip(ui, Rect::new(area.x, area.y + 52.0, 120.0, 108.0), area);
    if let Some(i) = loog_ui::forms::button_group(c, ui, id("group.column"), r, &["上移", "下移", "删除"], true) {
        ui.set_number(last, i as f32 + 4.0);
    }
    // A split button: an action beside a menu of others.
    let r = kit::flip(ui, Rect::new(area.x, area.y + 180.0, 200.0, 36.0), area);
    if let Some(i) = loog_ui::forms::button_group(c, ui, id("group.split"), r, &["合并", "▾"], false) {
        ui.set_number(last, i as f32 + 7.0);
    }
    let text = format!("最后按下：第 {} 个", ui.number(last));
    caption(c, ui, area.x, area.y + 232.0, area.w, &text);
}

pub fn calendar(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let booked = [days(2026, 12, 28), days(2026, 12, 29)];
    let disabled = [days(2026, 12, 1)];
    let one = id("calendar.one");
    let at = |ui: &Ui, x: f32| kit::flip(ui, Rect::new(area.x + x, area.y + 20.0, CALENDAR.0, CALENDAR.1), area);
    caption(c, ui, area.x, area.y, 260.0, "单选（含禁用与已预订）");
    let r = at(ui, 0.0);
    let style = CalendarStyle { booked: &booked, disabled: &disabled, ..Default::default() };
    loog_ui::forms::calendar(c, ui, one, r, style);
    let r = at(ui, 290.0);
    loog_ui::forms::calendar(c, ui, id("calendar.range"), r, CalendarStyle { range: true, ..Default::default() });
    let r = at(ui, 580.0);
    loog_ui::forms::calendar(c, ui, id("calendar.drop"), r, CalendarStyle { dropdowns: true, ..Default::default() });
    let text = chosen(ui, one).0.map_or("未选择".into(), |d| format!("已选 {}", format_date(d)));
    caption(c, ui, area.x, area.y + 320.0, area.w, &text);
}

pub fn checkbox(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let mut y = area.y;
    let rows: [(&str, Tick<'_>); 5] = [
        ("接受条款", Tick::default()),
        ("开启通知", Tick { description: "有新消息时提醒你", ..Default::default() }),
        ("卡片式", Tick { card: true, description: "整张卡片都可点击", ..Default::default() }),
        ("必须勾选", Tick { invalid: true, ..Default::default() }),
        ("不可用", Tick { disabled: true, ..Default::default() }),
    ];
    for (name, o) in rows {
        let r = kit::flip(ui, Rect::new(area.x, y, 320.0, tick_height(o)), area);
        loog_ui::forms::checkbox(c, ui, id(name), r, name, o);
        y += r.h + 10.0;
    }
}

const FRUITS: [Item<'static>; 9] = [
    Item::Heading("水果"),
    Item::Option("苹果"),
    Item::Option("香蕉"),
    Item::Option("蓝莓"),
    Item::Separator,
    Item::Heading("蔬菜"),
    Item::Option("胡萝卜"),
    Item::Option("黄瓜"),
    Item::Disabled("茄子（缺货）"),
];

pub fn combobox(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let at = |ui: &Ui, x: f32| kit::flip(ui, Rect::new(area.x + x, area.y + 22.0, 220.0, 36.0), area);
    caption(c, ui, area.x, area.y, 220.0, "单选");
    let r = at(ui, 0.0);
    loog_ui::forms::combobox(c, ui, id("combo.one"), r, "食材", "选择食材…", &FRUITS, false, Entry::default());
    let r = at(ui, 240.0);
    loog_ui::forms::combobox(c, ui, id("combo.many"), r, "多种食材", "可多选…", &FRUITS, true, Entry::default());
    let r = at(ui, 480.0);
    let off = Entry { disabled: true, ..Default::default() };
    loog_ui::forms::combobox(c, ui, id("combo.off"), r, "停用", "不可用", &FRUITS, false, off);
}

pub fn date_picker(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let pickers = [
        ("出发日期", CalendarStyle::default()),
        ("行程区间", CalendarStyle { range: true, ..Default::default() }),
        ("出生日期", CalendarStyle { dropdowns: true, start: (1995, 6), ..Default::default() }),
    ];
    for (i, (name, style)) in pickers.into_iter().enumerate() {
        let x = area.x + i as f32 * 240.0;
        caption(c, ui, x, area.y, 220.0, name);
        let r = kit::flip(ui, Rect::new(x, area.y + 22.0, 220.0, 36.0), area);
        loog_ui::forms::date_picker(c, ui, id(name), r, name, style);
    }
}

pub fn field(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let outer = kit::flip(ui, Rect::new(area.x, area.y, 420.0, 330.0), area);
    let inner = fieldset(c, ui, id("field.set"), outer, "账户资料");
    let (name, mail) = (id("field.name"), id("field.mail"));
    let at = Rect::new(inner.x, inner.y, inner.w, 80.0);
    let used = loog_ui::forms::field(c, ui, at, name, "姓名", "会显示在你的主页上", "", false, |c, ui, r| {
        input(c, ui, name, r, "姓名");
    });
    let bad = !ui.text(mail).is_empty() && !ui.text(mail).contains('@');
    let error = if bad { "邮箱里应当有 @" } else { "" };
    let at = Rect::new(inner.x, inner.y + used + 10.0, inner.w, 80.0);
    let used2 = loog_ui::forms::field(c, ui, at, mail, "邮箱", "", error, false, |c, ui, r| {
        let o = Entry { name: "邮箱", placeholder: "you@example.com", invalid: bad, ..Default::default() };
        loog_ui::forms::input(c, ui, mail, r, o);
    });
    let at = Rect::new(inner.x, inner.y + used + used2 + 24.0, inner.w, 36.0);
    let news = id("field.news");
    loog_ui::forms::field(c, ui, at, news, "订阅", "", "", true, |c, ui, r| {
        loog_ui::forms::switch(c, ui, news, Rect::new(r.x, r.y + 6.0, r.w, 24.0), "接收周报", Tick::default());
    });

    fn input(c: &mut Canvas<'_>, ui: &mut Ui, id: loog_ui::Id, r: Rect, name: &str) {
        loog_ui::forms::input(c, ui, id, r, Entry { name, placeholder: name, ..Default::default() });
    }
}

pub fn input(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let rows: [(&str, Entry<'_>); 5] = [
        ("用户名", Entry { placeholder: "请输入用户名", ..Default::default() }),
        ("密码", Entry { placeholder: "请输入密码", secret: true, ..Default::default() }),
        ("必填项 *", Entry { placeholder: "不能为空", ..Default::default() }),
        ("无效输入", Entry { placeholder: "格式不对", invalid: true, ..Default::default() }),
        ("停用", Entry { placeholder: "不可编辑", disabled: true, ..Default::default() }),
    ];
    for (i, (name, o)) in rows.into_iter().enumerate() {
        let y = area.y + i as f32 * 62.0;
        let target = id(name);
        let r = kit::flip(ui, Rect::new(area.x, y, 320.0, 18.0), area);
        field_label(c, ui, r, name, target);
        let o = Entry { invalid: o.invalid || (i == 2 && ui.text(target).is_empty()), name, ..o };
        let r = kit::flip(ui, Rect::new(area.x, y + 20.0, 320.0, 34.0), area);
        loog_ui::forms::input(c, ui, target, r, o);
    }
    let search = id("input.search");
    let y = area.y + 5.0 * 62.0;
    let r = kit::flip(ui, Rect::new(area.x, y, 250.0, 36.0), area);
    loog_ui::forms::input(c, ui, search, r, Entry { name: "搜索词", placeholder: "搜索…", ..Default::default() });
    let r = kit::flip(ui, Rect::new(area.x + 258.0, y, 62.0, 36.0), area);
    if loog_ui::forms::button(c, ui, id("input.go"), r, "搜索", ButtonStyle::default()) {
        let found = ui.text(search).to_string();
        ui.set_text(id("input.result"), &found);
    }
    let text = format!("搜索了：{}", ui.text(id("input.result")));
    caption(c, ui, area.x, y + 44.0, area.w, &text);
}

pub fn input_group(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let at = |ui: &Ui, y: f32, h: f32| kit::flip(ui, Rect::new(area.x, area.y + y, 380.0, h), area);
    let entry = |name, placeholder| Entry { name, placeholder, ..Default::default() };
    let r = at(ui, 0.0, 38.0);
    let o = entry("站内搜索", "搜索…");
    loog_ui::forms::input_group(c, ui, id("ig.search"), r, o, &[Addon::Icon(Icon::Search)], &[Addon::Keys("Ctrl K")], ("", ""));
    let r = at(ui, 50.0, 38.0);
    let o = entry("网址", "example.com");
    loog_ui::forms::input_group(c, ui, id("ig.url"), r, o, &[Addon::Text("https://")], &[Addon::Spinner], ("", ""));
    let r = at(ui, 100.0, 38.0);
    let send = id("ig.send");
    let o = entry("邀请邮箱", "邮箱地址");
    loog_ui::forms::input_group(c, ui, id("ig.invite"), r, o, &[], &[Addon::Button(send, "邀请")], ("", ""));
    if ui.fired(send) {
        ui.set_flag(id("ig.sent"), true);
    }
    let r = at(ui, 150.0, 140.0);
    let o = Entry { multiline: true, ..entry("留言", "写点什么…") };
    loog_ui::forms::input_group(c, ui, id("ig.note"), r, o, &[], &[], ("上方附加区", "下方附加区：最多 4000 字"));
    let text = if ui.flag(id("ig.sent")) { "邀请已发送" } else { "" };
    caption(c, ui, area.x, area.y + 300.0, area.w, text);
}

pub fn input_otp(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let rows: [(&str, usize, usize, Entry<'_>); 4] = [
        ("六位验证码", 6, 3, Entry { filter: Filter::Digits, ..Default::default() }),
        ("四位 PIN", 4, 4, Entry { filter: Filter::Digits, ..Default::default() }),
        ("邀请码（字母数字）", 6, 2, Entry { filter: Filter::Alphanumeric, ..Default::default() }),
        ("停用", 4, 4, Entry { disabled: true, ..Default::default() }),
    ];
    for (i, (name, length, group, o)) in rows.into_iter().enumerate() {
        let y = area.y + i as f32 * 76.0;
        caption(c, ui, area.x, y, 320.0, name);
        let r = kit::flip(ui, Rect::new(area.x, y + 22.0, 320.0, 40.0), area);
        let full = loog_ui::forms::input_otp(c, ui, id(name), r, length, group, Entry { name, ..o });
        if full {
            caption(c, ui, area.x + 340.0, y + 33.0, 120.0, "已填满");
        }
    }
}

pub fn label(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let (agree, name) = (id("label.agree"), id("label.name"));
    let r = kit::flip(ui, Rect::new(area.x, area.y, 24.0, 24.0), area);
    loog_ui::forms::checkbox(c, ui, agree, r, "", Tick::default());
    let r = kit::flip(ui, Rect::new(area.x + 30.0, area.y, 200.0, 24.0), area);
    field_label(c, ui, r, "点这行字也能勾选", agree);
    let r = kit::flip(ui, Rect::new(area.x, area.y + 40.0, 200.0, 20.0), area);
    field_label(c, ui, r, "昵称（点我聚焦）", name);
    let r = kit::flip(ui, Rect::new(area.x, area.y + 64.0, 260.0, 34.0), area);
    loog_ui::forms::input(c, ui, name, r, Entry { name: "昵称", ..Default::default() });
}

pub fn native_select(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let rows = [("食材", Entry::default()), ("出错的", Entry { invalid: true, ..Default::default() }), ("停用的", Entry { disabled: true, ..Default::default() })];
    for (i, (name, o)) in rows.into_iter().enumerate() {
        let x = area.x + i as f32 * 240.0;
        caption(c, ui, x, area.y, 220.0, name);
        let r = kit::flip(ui, Rect::new(x, area.y + 22.0, 220.0, 36.0), area);
        loog_ui::forms::native_select(c, ui, id(name), r, name, &FRUITS, o);
    }
}

pub fn radio_group(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let at = |ui: &Ui, x: f32, y: f32| kit::flip(ui, Rect::new(area.x + x, area.y + y, 300.0, 200.0), area);
    let r = at(ui, 0.0, 0.0);
    let items = [("默认", ""), ("舒适", "间距更大"), ("紧凑", "一屏放得更多")];
    loog_ui::forms::radio_group(c, ui, id("radio.density"), r, &items, Tick::default());
    let r = at(ui, 340.0, 0.0);
    let items = [("免费版", "个人使用"), ("专业版", "团队协作")];
    loog_ui::forms::radio_group(c, ui, id("radio.plan"), r, &items, Tick { card: true, ..Default::default() });
    let r = at(ui, 0.0, 180.0);
    let items = [("停用甲", ""), ("停用乙", "")];
    loog_ui::forms::radio_group(c, ui, id("radio.off"), r, &items, Tick { disabled: true, ..Default::default() });
    let r = at(ui, 340.0, 180.0);
    let items = [("请选一项", "")];
    loog_ui::forms::radio_group(c, ui, id("radio.bad"), r, &items, Tick { invalid: true, ..Default::default() });
}

pub fn select(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let zones: Vec<String> = (-12..=12).map(|z| format!("UTC{z:+}:00")).collect();
    let zones: Vec<Item<'_>> = zones.iter().map(|s| Item::Option(s)).collect();
    let rows: [(&str, &[Item<'_>], Entry<'_>); 4] = [
        ("水果蔬菜", &FRUITS, Entry::default()),
        ("时区", &zones, Entry::default()),
        ("无效选择", &FRUITS, Entry { invalid: true, ..Default::default() }),
        ("停用选择", &FRUITS, Entry { disabled: true, ..Default::default() }),
    ];
    for (i, (name, items, o)) in rows.into_iter().enumerate() {
        let x = area.x + i as f32 * 200.0;
        caption(c, ui, x, area.y, 180.0, name);
        let r = kit::flip(ui, Rect::new(x, area.y + 22.0, 184.0, 36.0), area);
        loog_ui::forms::select(c, ui, id(name), r, name, "请选择…", items, o);
    }
}

pub fn slider(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let t = ui.theme;
    let at = |ui: &Ui, x: f32, y: f32, w: f32, h: f32| kit::flip(ui, Rect::new(area.x + x, area.y + y, w, h), area);
    let volume = id("slider.volume");
    ui.number_or(volume, 40.0);
    let text = format!("音量 {}", ui.number(volume));
    kit::label(c, ui, at(ui, 0.0, 0.0, 300.0, 20.0), TEXT, t.foreground, &text);
    let r = at(ui, 0.0, 26.0, 300.0, 20.0);
    loog_ui::forms::slider(c, ui, &[volume], "音量", r, Range::default());
    let (low, high) = (id("slider.low"), id("slider.high"));
    ui.number_or(low, 200.0);
    ui.number_or(high, 800.0);
    let text = format!("价格 {} – {}", ui.number(low), ui.number(high));
    kit::label(c, ui, at(ui, 0.0, 66.0, 300.0, 20.0), TEXT, t.foreground, &text);
    let r = at(ui, 0.0, 92.0, 300.0, 20.0);
    let o = Range { max: 1000.0, step: 50.0, ..Default::default() };
    loog_ui::forms::slider(c, ui, &[low, high], "价格", r, o);
    let r = at(ui, 340.0, 0.0, 24.0, 160.0);
    loog_ui::forms::slider(c, ui, &[id("slider.vertical")], "纵向", r, Range { vertical: true, ..Default::default() });
    ui.number_or(id("slider.off"), 30.0);
    let r = at(ui, 0.0, 140.0, 300.0, 20.0);
    loog_ui::forms::slider(c, ui, &[id("slider.off")], "停用", r, Range { disabled: true, ..Default::default() });
}

pub fn switch(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let rows: [(&str, Tick<'_>); 6] = [
        ("飞行模式", Tick::default()),
        ("小号开关", Tick { small: true, ..Default::default() }),
        ("自动更新", Tick { description: "在空闲时安装", ..Default::default() }),
        ("分享数据", Tick { card: true, description: "帮助改进产品", ..Default::default() }),
        ("需要确认", Tick { invalid: true, ..Default::default() }),
        ("锁定项", Tick { disabled: true, ..Default::default() }),
    ];
    let mut y = area.y;
    for (name, o) in rows {
        let r = kit::flip(ui, Rect::new(area.x, y, 320.0, tick_height(o)), area);
        loog_ui::forms::switch(c, ui, id(name), r, name, o);
        y += r.h + 10.0;
    }
}

pub fn textarea(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let at = |ui: &Ui, y: f32, w: f32, h: f32| kit::flip(ui, Rect::new(area.x, area.y + y, w, h), area);
    let bio = id("area.bio");
    let r = at(ui, 0.0, 360.0, 18.0);
    field_label(c, ui, r, "自我介绍", bio);
    let r = at(ui, 22.0, 360.0, 108.0);
    loog_ui::forms::textarea(c, ui, bio, r, Entry { name: "自我介绍", placeholder: "说说你自己…", ..Default::default() });
    caption(c, ui, area.x, area.y + 134.0, 360.0, "回车换行，超出高度可滚动");
    let message = id("area.message");
    let r = at(ui, 160.0, 360.0, 64.0);
    loog_ui::forms::textarea(c, ui, message, r, Entry { name: "消息", placeholder: "输入消息…", ..Default::default() });
    let r = at(ui, 232.0, 90.0, 36.0);
    if loog_ui::forms::button(c, ui, id("area.send"), r, "发送", ButtonStyle::default()) {
        let sent = ui.text(message).to_string();
        ui.set_text(id("area.sent"), &sent);
        ui.set_text(message, "");
    }
    let text = format!("已发送：{}", ui.text(id("area.sent")).replace('\n', " ⏎ "));
    caption(c, ui, area.x, area.y + 276.0, area.w, &text);
    let r = at(ui, 300.0, 360.0, 48.0);
    loog_ui::forms::textarea(c, ui, id("area.off"), r, Entry { name: "停用", placeholder: "不可编辑", disabled: true, ..Default::default() });
    let r = at(ui, 356.0, 360.0, 48.0);
    loog_ui::forms::textarea(c, ui, id("area.bad"), r, Entry { name: "无效", placeholder: "内容有误", invalid: true, ..Default::default() });
}

pub fn toggle(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let mut flow = Flow::new(area, 12.0);
    let items: [(&str, &str, ToggleStyle); 6] = [
        ("加粗", "", ToggleStyle { icon: Some(Icon::Bold), ..Default::default() }),
        ("斜体", "斜体", ToggleStyle { icon: Some(Icon::Italic), outline: true, ..Default::default() }),
        ("小", "小", ToggleStyle { size: Size::Sm, outline: true, ..Default::default() }),
        ("中", "中", ToggleStyle { outline: true, ..Default::default() }),
        ("大", "大", ToggleStyle { size: Size::Lg, outline: true, ..Default::default() }),
        ("停用开关", "停用", ToggleStyle { disabled: true, ..Default::default() }),
    ];
    for (name, text, o) in items {
        let w = if text.is_empty() { 36.0 } else { c.text_width(TEXT, text) + if o.icon.is_some() { 48.0 } else { 26.0 } };
        let r = take(&mut flow, ui, area, w, o.size.height());
        loog_ui::forms::toggle(c, ui, id(name), r, name, text, o);
    }
}

pub fn toggle_group(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let at = |ui: &Ui, y: f32, w: f32, h: f32| kit::flip(ui, Rect::new(area.x, area.y + y, w, h), area);
    let marks = [("粗", Some(Icon::Bold)), ("斜", Some(Icon::Italic)), ("下划线", Some(Icon::Underline))];
    let format = id("tg.format");
    let r = at(ui, 0.0, 200.0, 36.0);
    loog_ui::forms::toggle_group(c, ui, format, r, &marks, Group { multiple: true, outline: true, joined: true, ..Default::default() });
    let align = [("左对齐", None), ("居中", None), ("右对齐", None)];
    let r = at(ui, 52.0, 300.0, 36.0);
    loog_ui::forms::toggle_group(c, ui, id("tg.align"), r, &align, Group { outline: true, ..Default::default() });
    let side = [("上", None), ("中部", None), ("下", None)];
    let r = at(ui, 104.0, 90.0, 120.0);
    loog_ui::forms::toggle_group(c, ui, id("tg.side"), r, &side, Group { vertical: true, ..Default::default() });
    let off = [("停用一", None), ("停用二", None)];
    let r = at(ui, 240.0, 200.0, 36.0);
    loog_ui::forms::toggle_group(c, ui, part(format, 9), r, &off, Group { disabled: true, ..Default::default() });
}
