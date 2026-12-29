//! Drives the pages of the workbench with the pointer and the keyboard.

use crate::{pages, Workbench, SIDEBAR};
use loog_render::engine::{Engine, Viewport};
use loog_render::{AccessNode, Action, App, Event, GlyphMetrics, Key, Modifiers, Rasterizer, Role};
use loog_ui::{id, part, Behaviour, Node};
use loog_render::Color;
use loog_ui::theme::Theme;

/// Every character is eight pixels wide.
struct Fixed;

impl Rasterizer for Fixed {
    fn rasterize(&mut self, _: char, _: u16, _: &mut Vec<u8>) -> GlyphMetrics {
        GlyphMetrics { advance: 8.0, ..Default::default() }
    }
}

/// As [`Fixed`], but with something to draw, for tests that look at colours.
struct Inked;

impl Rasterizer for Inked {
    fn rasterize(&mut self, _: char, _: u16, out: &mut Vec<u8>) -> GlyphMetrics {
        out.resize(6 * 8, 255);
        GlyphMetrics { advance: 8.0, width: 6, height: 8, top: 8, ..Default::default() }
    }
}

struct Bench {
    app: Workbench,
    engine: Engine,
    time: f64,
    copied: Option<String>,
    width: u32,
    /// What the pages asked of the desktop.
    asked: Vec<loog_render::desktop::Request>,
}

impl Bench {
    fn open(name: &str) -> Bench {
        let number = pages::ALL.iter().position(|p| p.name == name).expect("a page") + 1;
        let app = Workbench::open(number);
        let mut bench = Bench { app, engine: Engine::new(false), time: 1.0, copied: None, width: 1100, asked: Vec::new() };
        bench.settle();
        bench
    }

    fn frame(&mut self) {
        let view = Viewport { width: self.width, height: 720, scale: 1.0 };
        self.time += 0.05;
        self.engine.build(&mut self.app, &mut Fixed, &view, self.time, "test");
        self.asked.extend(self.engine.take_requests());
        if let Some(text) = self.engine.take_copy() {
            self.copied = Some(text);
        }
    }

    fn click_id(&mut self, id: u64) {
        let (x, y) = self.at(id).rect.center();
        self.click_at(x, y);
    }

    fn at(&self, id: u64) -> Node {
        self.app.ui.node(id).expect("a control").clone()
    }

    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.send(Event::PointerMove { x: from.0, y: from.1 });
        self.send(Event::press(from.0, from.1));
        self.send(Event::PointerMove { x: to.0, y: to.1 });
        self.send(Event::release(to.0, to.1));
    }

    fn still_for_good(&mut self) -> bool {
        self.settle();
        self.engine.redraw_after().is_none()
    }

    fn settle(&mut self) {
        (0..3).for_each(|_| self.frame());
    }

    fn send(&mut self, event: Event) {
        self.app.event(event);
        self.settle();
    }

    /// The control of that name on the page, the topmost if several.
    fn node(&self, name: &str) -> Node {
        let found = self.app.ui.nodes().iter().rev().find(|n| n.name == name && (n.rect.x >= SIDEBAR || n.scope != 0));
        found.unwrap_or_else(|| panic!("no control called {name:?}")).clone()
    }

    fn has(&self, name: &str) -> bool {
        self.app.ui.nodes().iter().any(|n| n.name == name && (n.rect.x >= SIDEBAR || n.scope != 0))
    }

    fn click_at(&mut self, x: f32, y: f32) {
        self.app.event(Event::PointerMove { x, y });
        self.app.event(Event::press(x, y));
        self.send(Event::release(x, y));
    }

    fn click(&mut self, name: &str) {
        let (x, y) = self.node(name).rect.center();
        self.click_at(x, y);
    }

    fn key(&mut self, key: Key) {
        self.send(Event::key(key));
    }

    fn chord(&mut self, key: Key, mods: Modifiers) {
        self.send(Event::Key { key, mods });
    }

    fn write(&mut self, text: &str) {
        text.chars().for_each(|c| {
            self.app.event(Event::Text(c));
        });
        self.settle();
    }

    fn focused(&self) -> String {
        let id = self.app.ui.focused();
        id.and_then(|id| self.app.ui.node(id)).map_or(String::new(), |n| n.name.clone())
    }

    /// Reaches a control with Tab alone.
    fn tab_to(&mut self, name: &str) {
        for _ in 0..300 {
            if self.focused() == name {
                return;
            }
            self.key(Key::Tab);
        }
        panic!("Tab never reaches {name:?}");
    }

    fn access(&self, name: &str) -> AccessNode {
        let mut all = Vec::new();
        self.app.access(&mut all);
        let found = all.into_iter().rev().find(|n| n.name == name && n.rect.x >= SIDEBAR);
        found.unwrap_or_else(|| panic!("{name:?} is not shown to assistive technology"))
    }

    fn number(&self, name: &str) -> f32 {
        self.app.ui.number(id(name))
    }

    fn flag(&self, name: &str) -> bool {
        self.app.ui.flag(id(name))
    }

    fn text(&self, name: &str) -> String {
        self.app.ui.text(id(name)).to_string()
    }
}

const SHIFT: Modifiers = Modifiers { shift: true, ctrl: false, alt: false, meta: false };

#[test]
fn goal_c01_button() {
    let mut b = Bench::open("Button");
    for name in ["Default", "Outline", "Secondary", "Ghost", "Destructive", "Link", "超小", "大号"] {
        b.click(name);
    }
    assert_eq!(b.number("button.count"), 8.0);
    assert_eq!(b.node("超小").rect.h, 24.0);
    assert_eq!(b.node("大号").rect.h, 42.0);
    b.tab_to("发送");
    b.key(Key::Enter);
    b.key(Key::Space);
    assert_eq!(b.number("button.count"), 10.0);
    b.click("已禁用");
    b.click("请稍候");
    assert_eq!(b.number("button.count"), 10.0, "disabled and loading do nothing");
    assert!(b.access("已禁用").disabled);
    assert_eq!(b.access("Link").role, Role::Link);
    let go = b.access("Default");
    assert_eq!(go.role, Role::Button);
    b.app.act(go.id, Action::Invoke);
    b.settle();
    assert_eq!(b.number("button.count"), 11.0, "assistive technology presses it too");
}

#[test]
fn goal_c02_button_group() {
    let mut b = Bench::open("Button Group");
    b.click("举报");
    assert_eq!(b.number("group.last"), 2.0);
    b.tab_to("稍后");
    b.key(Key::Enter);
    assert_eq!(b.number("group.last"), 3.0);
    b.key(Key::Tab);
    assert_eq!(b.focused(), "上移", "Tab goes on to the next group");
    b.click("下移");
    assert_eq!(b.number("group.last"), 5.0);
    assert_eq!(b.node("下移").rect.x, b.node("上移").rect.x, "a column");
    b.click("合并");
    assert_eq!(b.number("group.last"), 7.0);
    assert_eq!(b.access("button group").role, Role::Group);
}

#[test]
fn goal_c03_calendar() {
    let mut b = Bench::open("Calendar");
    let chosen = |b: &Bench, cal: &str| loog_ui::forms::chosen(&b.app.ui, id(cal));
    let day = loog_ui::forms::days(2026, 12, 15);
    let first: Vec<Node> = b.app.ui.nodes().iter().filter(|n| n.name == "2026-12-15").cloned().collect();
    assert_eq!(first.len(), 3, "three calendars");
    b.click_at(first[0].rect.center().0, first[0].rect.center().1);
    assert_eq!(chosen(&b, "calendar.one"), (Some(day), None));
    // The range takes two ends.
    b.click_at(first[1].rect.center().0, first[1].rect.center().1);
    let second: Vec<Node> = b.app.ui.nodes().iter().filter(|n| n.name == "2026-12-18").cloned().collect();
    b.click_at(second[1].rect.center().0, second[1].rect.center().1);
    assert_eq!(chosen(&b, "calendar.range"), (Some(day), Some(day + 3)));
    // Booked and disabled days refuse.
    let booked: Vec<Node> = b.app.ui.nodes().iter().filter(|n| n.name == "2026-12-28").cloned().collect();
    assert!(booked[0].disabled);
    b.click_at(booked[0].rect.center().0, booked[0].rect.center().1);
    assert_eq!(chosen(&b, "calendar.one"), (Some(day), None));
    // Arrows walk the grid, page keys change month.
    b.click_at(first[0].rect.center().0, first[0].rect.center().1);
    b.key(Key::Right);
    assert_eq!(b.focused(), "2026-12-16");
    b.key(Key::Down);
    assert_eq!(b.focused(), "2026-12-23");
    b.key(Key::Enter);
    assert_eq!(chosen(&b, "calendar.one").0, Some(day + 8));
    b.key(Key::PageDown);
    assert!(b.has("2027-01-15"));
    // Choosing a year from the list.
    b.click("Year");
    b.click("2025");
    assert!(b.has("2025-12-15"), "the third calendar went to the chosen year");
    b.click("Next month");
    assert!(b.has("2026-01-15"));
}

#[test]
fn goal_c04_checkbox() {
    let mut b = Bench::open("Checkbox");
    b.click("接受条款");
    assert!(b.flag("接受条款"));
    assert_eq!(b.access("接受条款").checked, Some(true));
    b.tab_to("开启通知");
    b.key(Key::Space);
    assert!(b.flag("开启通知"));
    b.key(Key::Space);
    assert!(!b.flag("开启通知"));
    b.click("卡片式");
    assert!(b.flag("卡片式"));
    b.click("不可用");
    assert!(!b.flag("不可用") && b.access("不可用").disabled);
}

#[test]
fn goal_c05_combobox() {
    let mut b = Bench::open("Combobox");
    let one = |b: &Bench| b.app.ui.number(part(id("combo.one"), 101));
    b.click("食材");
    assert_eq!(b.access("食材").expanded, Some(true));
    assert_eq!(b.focused(), "Search", "typing filters straight away");
    b.write("瓜");
    assert!(b.has("黄瓜") && !b.has("苹果"));
    b.key(Key::Enter);
    assert_eq!(one(&b), 5.0, "the first match is highlighted");
    assert!(!b.has("黄瓜"), "and the list closed");
    b.click("Close");
    assert_eq!(one(&b), 0.0);
    b.click("食材");
    b.write("没有这种东西");
    assert!(!b.has("苹果"));
    b.key(Key::Escape);
    b.tab_to("多种食材");
    b.key(Key::Enter);
    b.click("苹果");
    b.click("胡萝卜");
    assert_eq!(b.app.ui.number(part(id("combo.many"), 101)) as u32, 0b1001);
    assert!(b.has("苹果"), "a multiple choice stays open");
    b.key(Key::Down);
    b.key(Key::Enter);
    assert_eq!(b.app.ui.number(part(id("combo.many"), 101)) as u32, 0b11001, "arrows go on from the clicked item");
    b.key(Key::Escape);
    assert!(!b.has("苹果"));
    b.click("停用");
    assert!(!b.has("苹果"));
}

#[test]
fn goal_c06_date_picker() {
    let mut b = Bench::open("Date Picker");
    assert_eq!(b.access("出发日期").value, None, "a placeholder while empty");
    b.click("出发日期");
    b.click("2026-12-25");
    assert!(!b.has("2026-12-25"), "one date closes it");
    assert_eq!(b.access("出发日期").value.as_deref(), Some("2026-12-25"));
    b.tab_to("行程区间");
    b.key(Key::Enter);
    b.click("2026-12-10");
    b.click("2026-12-12");
    assert_eq!(b.access("行程区间").value.as_deref(), Some("2026-12-10 to 2026-12-12"));
    b.key(Key::Escape);
    b.click("出生日期");
    assert!(b.has("1995-06-15") && b.has("Year"));
}

#[test]
fn goal_c07_field() {
    let mut b = Bench::open("Field");
    b.click_at(b.node("姓名").rect.center().0, b.node("姓名").rect.center().1);
    b.write("林一");
    assert_eq!(b.text("field.name"), "林一");
    let label = b.app.ui.nodes().iter().find(|n| n.name == "邮箱" && n.role == Role::Text).unwrap().rect.center();
    b.click_at(label.0, label.1);
    b.write("abc");
    assert_eq!(b.text("field.mail"), "abc", "the label focused its field");
    let error = |b: &Bench| b.app.ui.text(id("field.mail")).contains('@');
    assert!(!error(&b));
    b.write("@x.cn");
    assert!(error(&b));
    b.tab_to("接收周报");
    b.key(Key::Space);
    assert!(b.flag("field.news"));
    assert_eq!(b.access("账户资料").role, Role::Group);
}

#[test]
fn goal_c08_input() {
    let mut b = Bench::open("Input");
    b.tab_to("搜索词");
    b.write("loog gpu");
    b.chord(Key::Left, SHIFT);
    b.chord(Key::Left, SHIFT);
    b.chord(Key::Left, SHIFT);
    assert_eq!(b.app.copy(false).as_deref(), Some("gpu"));
    b.app.paste("ui\nx");
    b.settle();
    assert_eq!(b.text("input.search"), "loog uix", "one line only");
    b.click("搜索");
    assert_eq!(b.text("input.result"), "loog uix");
    b.click("密码");
    b.write("secret");
    assert_eq!(b.access("密码").value.as_deref(), Some("••••••"), "never read out");
    b.click("停用");
    b.write("no");
    assert_eq!(b.text("停用"), "");
    let name = b.access("用户名");
    assert_eq!(name.role, Role::TextField);
    b.app.act(name.id, Action::SetValue("由辅助技术填写".into()));
    assert_eq!(b.text("用户名"), "由辅助技术填写");
}

#[test]
fn goal_c09_input_group() {
    let mut b = Bench::open("Input Group");
    b.click("站内搜索");
    b.write("abc");
    assert_eq!(b.text("ig.search"), "abc");
    b.click("邀请");
    assert!(b.flag("ig.sent"));
    b.app.ui.set_flag(id("ig.sent"), false);
    b.tab_to("邀请");
    b.key(Key::Enter);
    assert!(b.flag("ig.sent"));
    b.click("留言");
    b.write("一");
    b.key(Key::Enter);
    b.write("二");
    assert_eq!(b.text("ig.note"), "一\n二");
}

#[test]
fn goal_c10_input_otp() {
    let mut b = Bench::open("Input OTP");
    b.click("六位验证码");
    b.write("12a3");
    assert_eq!(b.text("六位验证码"), "123", "letters are refused");
    b.key(Key::Backspace);
    assert_eq!(b.text("六位验证码"), "12");
    b.app.paste("98-76-54");
    b.settle();
    assert_eq!(b.text("六位验证码"), "129876", "pasted whole, no further than six");
    b.tab_to("邀请码（字母数字）");
    b.write("a1!b2c3d4");
    assert_eq!(b.text("邀请码（字母数字）"), "a1b2c3");
    b.click("停用");
    b.write("1");
    assert_eq!(b.text("停用"), "");
}

#[test]
fn goal_c11_label() {
    let mut b = Bench::open("Label");
    b.click("点这行字也能勾选");
    assert!(b.flag("label.agree"));
    b.click("昵称（点我聚焦）");
    b.write("ok");
    assert_eq!(b.text("label.name"), "ok");
    b.tab_to("点这行字也能勾选");
    b.key(Key::Enter);
    assert!(!b.flag("label.agree"));
}

#[test]
fn goal_c12_native_select() {
    let mut b = Bench::open("Native Select");
    let value = |b: &Bench| b.access("食材").value;
    assert_eq!(value(&b).as_deref(), Some("苹果"), "something is always chosen");
    b.click("食材");
    b.click("香蕉");
    assert_eq!(value(&b).as_deref(), Some("香蕉"));
    b.tab_to("食材");
    b.key(Key::Enter);
    b.key(Key::Down);
    b.key(Key::Enter);
    assert_eq!(value(&b).as_deref(), Some("蓝莓"), "the list opens on what is chosen");
    b.click("食材");
    b.click("茄子（缺货）");
    assert_eq!(value(&b).as_deref(), Some("蓝莓"));
    b.key(Key::Escape);
    assert!(b.access("停用的").disabled);
}

#[test]
fn goal_c13_radio_group() {
    let mut b = Bench::open("Radio Group");
    b.click("紧凑");
    assert_eq!(b.number("radio.density"), 2.0);
    b.key(Key::Down);
    assert_eq!((b.number("radio.density"), b.focused().as_str()), (0.0, "默认"), "arrows choose and wrap");
    b.key(Key::Up);
    assert_eq!(b.number("radio.density"), 2.0);
    b.click("专业版");
    assert_eq!(b.number("radio.plan"), 1.0);
    assert_eq!(b.access("专业版").checked, Some(true));
    b.click("停用乙");
    assert_eq!(b.number("radio.off"), 0.0);
}

#[test]
fn goal_c14_select() {
    let mut b = Bench::open("Select");
    assert_eq!(b.access("水果蔬菜").value, None);
    b.click("水果蔬菜");
    b.click("蓝莓");
    assert_eq!(b.access("水果蔬菜").value.as_deref(), Some("蓝莓"));
    b.click("时区");
    let (x, y) = b.node("UTC-12:00").rect.center();
    assert!(b.node("UTC+12:00").rect.h < 1.0, "the end of a long list is out of view");
    for _ in 0..20 {
        b.send(Event::Wheel { x, y, delta: 2.0 });
    }
    b.click("UTC+12:00");
    assert_eq!(b.access("时区").value.as_deref(), Some("UTC+12:00"));
    b.tab_to("水果蔬菜");
    b.key(Key::Enter);
    b.key(Key::End);
    b.key(Key::Enter);
    assert_eq!(b.access("水果蔬菜").value.as_deref(), Some("黄瓜"), "End goes to the last that can be taken");
    b.click("停用选择");
    assert!(!b.has("蓝莓"));
}

#[test]
fn goal_c15_slider() {
    let mut b = Bench::open("Slider");
    let r = b.node("音量").rect;
    b.click_at(r.x + r.w * 0.75, r.y + r.h * 0.5);
    assert_eq!(b.number("slider.volume"), 75.0);
    b.app.event(Event::press(r.x + 10.0, r.y + 10.0));
    b.app.event(Event::PointerMove { x: r.x + r.w + 50.0, y: r.y });
    b.send(Event::release(r.x + r.w + 50.0, r.y));
    assert_eq!(b.number("slider.volume"), 100.0, "dragging past the end stops there");
    b.key(Key::Left);
    b.key(Key::Left);
    assert_eq!(b.number("slider.volume"), 98.0);
    b.key(Key::Home);
    assert_eq!(b.number("slider.volume"), 0.0);
    b.tab_to("价格 1");
    b.key(Key::End);
    assert_eq!(b.number("slider.low"), 800.0, "one thumb cannot pass the other");
    b.key(Key::Left);
    assert_eq!(b.number("slider.low"), 750.0);
    let v = b.node("纵向").rect;
    b.click_at(v.x + v.w * 0.5, v.y + 1.0);
    assert_eq!(b.number("slider.vertical"), 99.0);
    b.click("停用");
    assert_eq!(b.number("slider.off"), 30.0);
    assert_eq!(b.access("音量").value.as_deref(), Some("0"));
}

#[test]
fn goal_c16_switch() {
    let mut b = Bench::open("Switch");
    b.click("飞行模式");
    assert!(b.flag("飞行模式"));
    assert_eq!(b.access("飞行模式").role, Role::Switch);
    assert_eq!(b.access("飞行模式").checked, Some(true));
    b.tab_to("小号开关");
    b.key(Key::Space);
    assert!(b.flag("小号开关"));
    b.click("分享数据");
    assert!(b.flag("分享数据"));
    b.click("锁定项");
    assert!(!b.flag("锁定项"));
}

#[test]
fn goal_c17_textarea() {
    let mut b = Bench::open("Textarea");
    b.click("自我介绍");
    b.write("abcdef");
    b.key(Key::Enter);
    b.write("xy");
    b.key(Key::Up);
    b.write("-");
    assert_eq!(b.text("area.bio"), "ab-cdef\nxy", "up keeps the column");
    b.key(Key::Down);
    b.write("!");
    assert_eq!(b.text("area.bio"), "ab-cdef\nxy!");
    b.click("消息");
    b.write("hi");
    b.key(Key::Enter);
    b.write("yo");
    b.click("发送");
    assert_eq!((b.text("area.sent").as_str(), b.text("area.message").as_str()), ("hi\nyo", ""));
    b.click("停用");
    b.write("no");
    assert_eq!(b.text("area.off"), "");
}

#[test]
fn goal_c18_toggle() {
    let mut b = Bench::open("Toggle");
    b.click("加粗");
    assert!(b.flag("加粗"));
    assert_eq!(b.access("加粗").checked, Some(true));
    b.tab_to("斜体");
    b.key(Key::Enter);
    assert!(b.flag("斜体"));
    b.key(Key::Enter);
    assert!(!b.flag("斜体"));
    b.click("停用开关");
    assert!(!b.flag("停用开关"));
    assert_eq!((b.node("小").rect.h, b.node("大").rect.h), (30.0, 42.0));
}

#[test]
fn goal_c19_toggle_group() {
    let mut b = Bench::open("Toggle Group");
    b.click("粗");
    b.click("下划线");
    assert_eq!(b.number("tg.format"), 5.0, "several at once");
    b.click("居中");
    assert_eq!(b.number("tg.align"), 1.0);
    b.click("右对齐");
    assert_eq!(b.number("tg.align"), 2.0, "one at a time");
    b.tab_to("左对齐");
    b.key(Key::Enter);
    assert_eq!(b.number("tg.align"), 0.0);
    b.click("下");
    assert_eq!(b.number("tg.side"), 2.0);
    assert!(b.node("下").rect.y > b.node("上").rect.y, "a column");
    b.click("停用二");
    assert!(b.access("停用二").disabled && !b.access("停用二").selected);
}

impl Bench {
    fn secondary(&mut self, name: &str) {
        let (x, y) = self.node(name).rect.center();
        self.app.event(Event::PointerMove { x, y });
        let mods = Modifiers::default();
        self.send(Event::PointerDown { x, y, button: loog_render::Button::Secondary, mods, clicks: 1 });
    }

    fn hover(&mut self, name: &str) {
        let (x, y) = self.node(name).rect.center();
        self.send(Event::PointerMove { x, y });
    }

    /// Lets time pass, as timers would.
    fn pass(&mut self, seconds: f64) {
        self.time += seconds;
        self.send(Event::Tick);
    }
}

const CTRL: Modifiers = Modifiers { ctrl: true, shift: false, alt: false, meta: false };

#[test]
fn goal_c20_alert_dialog() {
    let mut b = Bench::open("Alert Dialog");
    b.click("默认对话框");
    assert!(b.has("Cancel") && b.has("继续"));
    b.key(Key::Escape);
    assert!(b.has("Cancel"), "Escape does not answer");
    b.click_at(1050.0, 700.0);
    assert!(b.has("Cancel"), "nor does pressing outside");
    b.key(Key::Tab);
    b.key(Key::Tab);
    b.key(Key::Tab);
    assert!(["Cancel", "继续"].contains(&b.focused().as_str()), "focus stays inside");
    b.click("Cancel");
    assert!(!b.has("Cancel"));
    assert_eq!(b.app.ui.text(part(id("alert"), 0)), "Cancel");
    b.tab_to("小尺寸");
    b.key(Key::Enter);
    b.tab_to("继续");
    b.key(Key::Enter);
    assert_eq!(b.app.ui.text(part(id("alert"), 1)), "继续");
    b.click("带图标的危险操作");
    b.click("删除");
    assert_eq!(b.app.ui.text(part(id("alert"), 2)), "删除");
}

#[test]
fn goal_c21_breadcrumb() {
    let mut b = Bench::open("Breadcrumb");
    b.click("组件");
    assert_eq!(b.text("crumb.last"), "组件");
    assert_eq!(b.access("组件").role, Role::Link);
    let current = b.access("Breadcrumb");
    assert!(current.role == Role::Text || current.role == Role::Group);
    b.tab_to("首页");
    b.key(Key::Enter);
    assert_eq!(b.text("crumb.last"), "首页");
    b.click("Show hidden levels");
    b.click("主题");
    assert_eq!(loog_ui::surfaces::last_choice(&b.app.ui, part(id("crumb"), 100)), "主题");
    assert!(!b.has("文档"), "choosing closes the menu");
}

#[test]
fn goal_c22_command() {
    let mut b = Bench::open("Command");
    b.click("Command");
    b.write("账");
    assert!(b.has("账单") && !b.has("日历"));
    b.key(Key::Enter);
    assert_eq!(b.text("cmd.inline"), "账单");
    b.app.ui.set_text(part(id("cmd.inline"), 1), "");
    b.write("zzz");
    assert!(!b.has("账单") && !b.has("日历"), "nothing matches");
    b.app.ui.set_text(part(id("cmd.inline"), 1), "");
    b.chord(Key::Char('K'), CTRL);
    assert!(b.app.ui.is_open(id("cmd.palette")));
    b.key(Key::Down);
    b.key(Key::Enter);
    assert!(!b.app.ui.is_open(id("cmd.palette")), "running one closes the palette");
    assert_eq!(b.text("cmd.dialog"), "搜索表情");
    b.click("计算器");
    assert_eq!(b.text("cmd.inline"), "计算器");
}

#[test]
fn goal_c23_context_menu() {
    let mut b = Bench::open("Context Menu");
    let target = "在此处右键（或聚焦后按 Shift+F10）";
    let chosen = |b: &Bench| loog_ui::surfaces::last_choice(&b.app.ui, part(id("ctx"), 100)).to_string();
    b.secondary(target);
    assert!(b.has("重新加载"));
    b.click("重新加载");
    assert_eq!(chosen(&b), "重新加载");
    assert!(!b.has("重新加载"));
    b.tab_to(target);
    b.chord(Key::F(10), SHIFT);
    assert_eq!(b.focused(), "返回");
    b.key(Key::Down);
    assert_eq!(b.focused(), "重新加载", "disabled items are passed over");
    b.key(Key::Down);
    b.key(Key::Right);
    assert!(b.has("开发者工具"));
    b.key(Key::Left);
    assert!(!b.has("开发者工具") && b.has("重新加载"));
    b.key(Key::Escape);
    b.secondary(target);
    b.click("显示书签栏");
    assert!(b.flag("ctx.bookmarks"));
    b.secondary(target);
    assert_eq!(b.access("显示书签栏").checked, Some(true));
    b.click("小李");
    assert_eq!(b.number("ctx.person"), 1.0);
    b.secondary(target);
    b.hover("更多工具");
    b.click("保存页面");
    assert_eq!(chosen(&b), "保存页面");
    assert!(!b.has("更多工具"), "a submenu item closes the whole menu");
}

#[test]
fn goal_c24_dialog() {
    let mut b = Bench::open("Dialog");
    b.click("编辑资料");
    b.click("名字");
    b.write("甲");
    for _ in 0..6 {
        b.key(Key::Tab);
        assert!(["名字", "保存", "Close"].contains(&b.focused().as_str()), "focus is trapped: {}", b.focused());
    }
    b.key(Key::Escape);
    assert!(!b.has("保存"));
    assert_eq!(b.focused(), "编辑资料", "focus goes back to the opener");
    b.key(Key::Enter);
    b.click("Close");
    assert!(!b.has("保存"));
    b.click("无关闭按钮");
    assert!(!b.has("Close"));
    b.click_at(1050.0, 700.0);
    assert!(!b.has("保存"), "outside press closes");
    b.click("长内容");
    let footer = b.node("保存").rect.y;
    for _ in 0..30 {
        b.send(Event::Wheel { x: 550.0, y: 360.0, delta: 2.0 });
    }
    assert_eq!(b.node("保存").rect.y, footer, "the footer stays");
    b.click("保存");
    assert!(b.flag("dialog.saved") && !b.has("保存"));
}

#[test]
fn goal_c25_drawer() {
    let mut b = Bench::open("Drawer");
    for name in ["从下方", "从上方", "从左侧", "从右侧"] {
        b.click(name);
        let (x, y) = b.node("Drag handle").rect.center();
        let (dx, dy): (f32, f32) = match name {
            "从下方" => (0.0, 1.0),
            "从上方" => (0.0, -1.0),
            "从左侧" => (-1.0, 0.0),
            _ => (1.0, 0.0),
        };
        // A short pull springs back.
        b.app.event(Event::press(x, y));
        b.send(Event::PointerMove { x: x + dx * 30.0, y: y + dy * 30.0 });
        b.send(Event::release(x + dx * 30.0, y + dy * 30.0));
        assert!(b.has("Drag handle"), "{name}");
        // A long one dismisses.
        let (x, y) = b.node("Drag handle").rect.center();
        b.app.event(Event::press(x, y));
        b.send(Event::PointerMove { x: x + dx * 160.0, y: y + dy * 160.0 });
        b.send(Event::release(x + dx * 160.0, y + dy * 160.0));
        assert!(!b.has("Drag handle"), "{name}");
    }
    b.tab_to("从下方");
    b.key(Key::Enter);
    assert_eq!(b.focused(), "Drag handle");
    b.key(Key::Escape);
    assert!(!b.has("Drag handle"));
}

#[test]
fn goal_c26_dropdown_menu() {
    let mut b = Bench::open("Dropdown Menu");
    let chosen = |b: &Bench| loog_ui::surfaces::last_choice(&b.app.ui, part(id("dd"), 100)).to_string();
    b.click("打开菜单");
    b.click("账单");
    assert_eq!(chosen(&b), "账单");
    b.tab_to("打开菜单");
    b.key(Key::Enter);
    assert_eq!(b.focused(), "个人资料");
    b.key(Key::End);
    assert_eq!(b.focused(), "退出登录");
    b.key(Key::Home);
    b.key(Key::Down);
    b.key(Key::Down);
    assert_eq!(b.focused(), "邀请成员");
    b.key(Key::Right);
    assert_eq!(b.focused(), "邮件邀请");
    b.key(Key::Enter);
    assert_eq!(chosen(&b), "邮件邀请");
    assert!(!b.has("个人资料"));
    b.click("打开菜单");
    b.click("状态栏");
    b.click("打开菜单");
    b.click("靠下");
    assert!(b.flag("dd.status"));
    assert_eq!(b.number("dd.position"), 1.0);
    b.click("打开菜单");
    b.click("API");
    assert!(b.has("API") && b.access("API").disabled);
}

#[test]
fn goal_c27_hover_card() {
    let mut b = Bench::open("Hover Card");
    for name in ["上方卡片", "下方卡片", "左侧卡片", "右侧卡片"] {
        b.hover(name);
        assert!(!b.has("Loog"), "not at once");
        b.pass(0.6);
        assert!(b.has("Loog"), "{name}");
        let card = b.node("Loog").rect;
        let trigger = b.node(name).rect;
        match name {
            "上方卡片" => assert!(card.y + card.h <= trigger.y),
            "下方卡片" => assert!(card.y >= trigger.y + trigger.h),
            "左侧卡片" => assert!(card.x + card.w <= trigger.x),
            _ => assert!(card.x >= trigger.x + trigger.w),
        }
        // It stays while the pointer is on the card, then lingers and goes.
        b.send(Event::PointerMove { x: card.center().0, y: card.center().1 });
        b.pass(1.0);
        assert!(b.has("Loog"));
        b.send(Event::PointerMove { x: 1090.0, y: 710.0 });
        assert!(b.has("Loog"), "not gone at once");
        b.pass(0.5);
        assert!(!b.has("Loog"));
    }
    b.tab_to("上方卡片");
    assert!(b.has("Loog"), "keyboard focus shows it");
}

#[test]
fn goal_c28_menubar() {
    let mut b = Bench::open("Menubar");
    b.click("文件");
    assert!(b.has("新建窗口"));
    b.click("编辑");
    assert!(b.has("撤销") && !b.has("新建窗口"), "one menu at a time");
    b.key(Key::Escape);
    b.tab_to("文件");
    b.key(Key::Enter);
    b.key(Key::Right);
    assert!(b.has("撤销") && !b.has("新建窗口"));
    b.key(Key::Right);
    assert!(b.has("书签栏"));
    b.key(Key::Left);
    assert!(b.has("撤销"));
    b.click("重做");
    assert_eq!(loog_ui::surfaces::last_choice(&b.app.ui, part(part(id("mb"), 1), 100)), "重做");
    b.click("视图");
    b.click("书签栏");
    b.click("视图");
    b.click("深色调");
    assert!(b.flag("mb.bookmarks"));
    assert_eq!(b.number("mb.theme"), 1.0);
    b.click("文件");
    b.hover("分享");
    assert!(b.has("邮件"));
}

#[test]
fn goal_c29_navigation_menu() {
    let mut b = Bench::open("Navigation Menu");
    b.click("产品");
    assert_eq!(b.access("产品").expanded, Some(true));
    b.click("组件库");
    assert_eq!(b.text("navmenu"), "组件库");
    assert!(!b.has("渲染引擎"));
    b.tab_to("指南");
    b.key(Key::Enter);
    b.key(Key::Down);
    b.key(Key::Enter);
    assert_eq!(b.text("navmenu"), "主题");
    b.click("文档");
    assert_eq!(b.text("navmenu"), "文档");
    assert_eq!(b.access("文档").role, Role::Link);
}

#[test]
fn goal_c30_pagination() {
    let mut b = Bench::open("Pagination");
    let page = |b: &Bench| b.number("pages");
    assert!(b.node("Page 12").rect.x > b.node("Page 2").rect.x);
    assert!(b.has("More pages") && !b.has("Page 6"));
    b.click("Page 2");
    assert_eq!(page(&b), 2.0);
    assert!(b.access("Page 2").selected);
    let next: Vec<Node> = b.app.ui.nodes().iter().filter(|n| n.name == "Next").cloned().collect();
    b.click_at(next[0].rect.center().0, next[0].rect.center().1);
    assert_eq!(page(&b), 3.0);
    b.tab_to("Page 12");
    b.key(Key::Enter);
    assert_eq!(page(&b), 12.0);
    assert!(b.node("Page 11").rect.w > 0.0);
    let next: Vec<Node> = b.app.ui.nodes().iter().filter(|n| n.name == "Next").cloned().collect();
    assert!(next[0].disabled && !next[1].disabled);
    b.click_at(next[1].rect.center().0, next[1].rect.center().1);
    assert_eq!(b.number("pages.arrows"), 2.0);
}

#[test]
fn goal_c31_popover() {
    let mut b = Bench::open("Popover");
    for (name, align) in [("左对齐弹出", 0.0), ("居中弹出", 0.5), ("右对齐弹出", 1.0)] {
        b.click(name);
        let trigger = b.node(name).rect;
        let field = b.node("宽度").rect;
        let panel_left = field.x - 8.0;
        assert!((panel_left - (trigger.x + (trigger.w - 240.0) * align)).abs() < 24.0, "{name}");
        b.click("宽度");
        b.write("80");
        b.key(Key::Escape);
        assert!(!b.has("宽度"));
    }
    b.tab_to("居中弹出");
    b.key(Key::Enter);
    b.click_at(1090.0, 700.0);
    assert!(!b.has("宽度"), "outside press closes");
    assert_eq!(b.app.ui.text(part(id("居中弹出"), 5)), "80", "what was typed is kept");
}

#[test]
fn goal_c32_sheet() {
    let mut b = Bench::open("Sheet");
    for name in ["右侧面板", "左侧面板", "顶部面板"] {
        b.click(name);
        let x = b.node("姓名").rect.x;
        match name {
            "右侧面板" => assert!(x > 700.0),
            "左侧面板" => assert!(x < 100.0),
            _ => assert!(b.node("姓名").rect.y < 220.0),
        }
        b.click("Close");
        assert!(!b.has("姓名"));
    }
    b.tab_to("底部无按钮");
    b.key(Key::Enter);
    assert!(b.node("姓名").rect.y > 500.0 && !b.has("Close"));
    b.key(Key::Tab);
    assert_eq!(b.focused(), "姓名", "focus is trapped");
    b.key(Key::Escape);
    assert_eq!(b.focused(), "底部无按钮");
}

#[test]
fn goal_c33_sidebar() {
    let mut b = Bench::open("Sidebar");
    let first = |b: &Bench, name: &str| {
        b.app.ui.nodes().iter().find(|n| n.name == name && n.rect.x >= SIDEBAR).cloned()
    };
    let wide = first(&b, "模型").unwrap().rect;
    assert!(wide.w > 150.0);
    b.click_at(wide.center().0, wide.center().1);
    assert_eq!(b.text("sb.icons"), "模型");
    let play = first(&b, "游乐场").unwrap().rect.center();
    b.click_at(play.0, play.1);
    let history = first(&b, "历史").expect("the group folds out").rect.center();
    b.click_at(history.0, history.1);
    assert_eq!(b.text("sb.icons"), "历史");
    b.chord(Key::Char('B'), CTRL);
    assert!(first(&b, "模型").unwrap().rect.w < 44.0, "down to icons");
    let toggles: Vec<Node> = b.app.ui.nodes().iter().filter(|n| n.name == "Collapse sidebar").cloned().collect();
    assert_eq!(toggles.len(), 2);
    b.click_at(toggles[1].rect.center().0, toggles[1].rect.center().1);
    let models = b.app.ui.nodes().iter().filter(|n| n.name == "模型").count();
    assert_eq!(models, 1, "the right one is out of the way");
    b.key(Key::Enter);
    let models = b.app.ui.nodes().iter().filter(|n| n.name == "模型").count();
    assert_eq!(models, 2, "Enter on the same button brings it back");
    b.chord(Key::Char('B'), CTRL);
    assert!(first(&b, "模型").unwrap().rect.w > 150.0);
}

#[test]
fn goal_c34_tabs() {
    let mut b = Bench::open("Tabs");
    b.click("密码");
    assert_eq!(b.number("tabs.boxed"), 1.0);
    assert!(b.access("密码").selected);
    b.key(Key::Right);
    assert_eq!(b.number("tabs.boxed"), 0.0, "the disabled one is skipped");
    b.click("停用页");
    assert_eq!(b.number("tabs.boxed"), 0.0);
    b.tab_to("概览");
    b.key(Key::End);
    assert_eq!(b.number("tabs.line"), 2.0);
    b.click("常规");
    b.key(Key::Down);
    assert_eq!(b.number("tabs.side"), 1.0, "a vertical bar goes down");
    assert_eq!(b.access("外观").role, Role::Tab);
}

#[test]
fn goal_c35_toast() {
    let mut b = Bench::open("Toast");
    let count = |b: &Bench| b.app.ui.toasts.len();
    b.click("默认通知");
    assert!(b.has("事件已创建"));
    b.click("撤销");
    assert_eq!((count(&b), b.text("toast.action").as_str()), (0, "撤销"));
    for name in ["成功通知", "信息通知", "警告通知", "错误通知"] {
        b.click(name);
    }
    assert_eq!(count(&b), 4);
    b.key(Key::F(8));
    assert_eq!(b.focused(), "Dismiss notification");
    b.pass(10.0);
    assert_eq!(count(&b), 4, "focus holds them");
    b.key(Key::Enter);
    assert_eq!(count(&b), 3);
    let resting = b.node("新版本可用").rect.center();
    b.send(Event::PointerMove { x: resting.0, y: resting.1 });
    b.pass(10.0);
    assert_eq!(count(&b), 3, "the pointer holds them");
    b.send(Event::PointerMove { x: 300.0, y: 300.0 });
    b.pass(10.0);
    assert_eq!(count(&b), 0, "then they go by themselves");
    b.click("异步任务");
    b.pass(20.0);
    assert!(b.has("正在上传…"), "loading stays");
    b.click("完成任务");
    assert!(b.has("上传完成") && !b.has("正在上传…"));
    b.pass(10.0);
    assert_eq!(count(&b), 0);
}

#[test]
fn goal_c36_tooltip() {
    let mut b = Bench::open("Tooltip");
    for name in ["提示在上", "提示在下", "提示在左", "提示在右"] {
        b.hover(name);
        assert!(!b.has("加入书库"), "not at once");
        b.pass(0.5);
        let tip = b.node("加入书库").rect;
        let target = b.node(name).rect;
        match name {
            "提示在上" => assert!(tip.y + tip.h <= target.y),
            "提示在下" => assert!(tip.y >= target.y + target.h),
            "提示在左" => assert!(tip.x + tip.w <= target.x),
            _ => assert!(tip.x >= target.x + target.w),
        }
        b.send(Event::PointerMove { x: 1090.0, y: 710.0 });
        assert!(!b.has("加入书库"));
    }
    b.tab_to("带快捷键");
    assert!(b.has("保存"), "keyboard focus shows it");
    b.hover("停用按钮说明");
    b.pass(0.5);
    assert!(b.has("即将开放"), "even over a disabled button");
}

#[test]
fn goal_d06_the_workbench_follows_the_system_theme() {
    let mut b = Bench::open("Button");
    assert_eq!(b.app.ui.theme, Theme::light());
    b.engine.preferences.dark = true;
    b.settle();
    assert_eq!(b.app.ui.theme, Theme::dark());
    assert_eq!(b.app.background(), Theme::dark().background);
    // The button on the page still overrides it, until the system changes.
    b.click("深色");
    assert_eq!(b.app.ui.theme, Theme::light());
    b.settle();
    assert_eq!(b.app.ui.theme, Theme::light());
    b.engine.preferences.dark = false;
    b.settle();
    b.engine.preferences.dark = true;
    b.settle();
    assert_eq!(b.app.ui.theme, Theme::dark());
}

#[test]
fn goal_f04_high_contrast_draws_with_the_system_colours_alone() {
    let colors = loog_render::Contrast {
        background: Color::rgb(0x000000),
        foreground: Color::rgb(0xffffff),
        highlight: Color::rgb(0x1aebff),
        highlight_text: Color::rgb(0x000001),
        disabled: Color::rgb(0x3ff23f),
        link: Color::rgb(0xffff00),
    };
    let t = Theme::contrast(colors);
    let rgb = |c: Color| c.0 & 0x00ff_ffff;
    let allowed: Vec<u32> =
        [t.background, t.foreground, t.muted, t.primary, t.primary_foreground, Color::BLACK].map(rgb).to_vec();
    let mut wrong = Vec::new();
    for (number, page) in pages::ALL.iter().enumerate() {
        let mut app = Workbench::open(number + 1);
        let mut engine = Engine::new(false);
        engine.preferences.contrast = Some(colors);
        let view = Viewport { width: 1100, height: 720, scale: 1.0 };
        let plan = engine.build(&mut app, &mut Inked, &view, 1.0, "test").expect("a first frame");
        let odd = plan.instances.iter().find(|i| i.color >> 24 != 0 && !allowed.contains(&(i.color & 0x00ff_ffff)));
        if let Some(i) = odd {
            wrong.push(format!("{}: #{:08x}", page.name, i.color.swap_bytes()));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn goal_e04_reduced_motion_stops_decorative_animation() {
    for name in ["Spinner", "Skeleton", "Button", "Trace"] {
        let mut b = Bench::open(name);
        assert!(!b.still_for_good(), "{name} should be moving");
        b.engine.preferences.reduced_motion = true;
        assert!(b.still_for_good(), "{name} should have stopped");
        b.engine.preferences.reduced_motion = false;
        assert!(!b.still_for_good(), "{name} should move again");
    }
}

/// Whether something of the ring's colour is drawn around `r`.
fn ringed(instances: &[loog_render::scene::Instance], ring: Color, r: loog_render::Rect) -> bool {
    let rgb = ring.0 & 0x00ff_ffff;
    instances.iter().any(|i| {
        let [x, y, w, h] = i.rect.map(|v| f32::from(v) / 4.0);
        let drawn = |c: u32| c >> 24 != 0 && c & 0x00ff_ffff == rgb;
        (drawn(i.color) || drawn(i.color2))
            // Around the control, or around the part of it that shows focus.
            && x < r.x + r.w && x + w > r.x && y < r.y + r.h && y + h > r.y
    })
}

#[test]
fn goal_f03_every_control_is_reached_by_keyboard_and_shows_it() {
    let mut wrong = Vec::new();
    for page in pages::ALL.iter() {
        let mut b = Bench::open(page.name);
        let wanted: Vec<Node> = b
            .app
            .ui
            .nodes()
            .iter()
            .filter(|n| !n.disabled && !matches!(n.behaviour, Behaviour::Still | Behaviour::Block))
            // Scrollbar thumbs leave the keys to what they scroll.
            .filter(|n| n.rect.x >= SIDEBAR && !(n.forward.is_some() && n.role == Role::Slider))
            .cloned()
            .collect();
        let mut reached = std::collections::HashSet::new();
        let mut unringed = std::collections::BTreeSet::new();
        let mut visit = |b: &mut Bench, reached: &mut std::collections::HashSet<u64>| {
            let Some(id) = b.app.ui.focused() else { return };
            if !reached.insert(id) {
                return;
            }
            let Some(node) = b.app.ui.node(id).cloned() else { return };
            // What scrolled out of sight is brought in by what scrolls it.
            let view = loog_render::Rect::new(0.0, 0.0, 1100.0, 720.0);
            if node.rect.x < SIDEBAR || !view.contains(node.rect.center().0, node.rect.center().1) {
                return;
            }
            b.engine.invalidate();
            // An invalid field keeps its own colour around the focus.
            let theme = b.app.ui.theme;
            b.time += 0.05;
            let view = Viewport { width: 1100, height: 720, scale: 1.0 };
            let plan = b.engine.build(&mut b.app, &mut Fixed, &view, b.time, "test").expect("a frame");
            if !ringed(plan.instances, theme.ring, node.rect) && !ringed(plan.instances, theme.destructive, node.rect.inset(-1.0)) {
                unringed.insert(node.name.clone());
            }
        };
        let mut explored = std::collections::HashSet::new();
        for _ in 0..260 {
            b.key(Key::Tab);
            visit(&mut b, &mut reached);
            // Arrows reach the rest of a group, tried once for each: doing it
            // at every member would keep Tab from ever leaving.
            // Not in the sidebar, where moving changes the page.
            let group = b.app.ui.focused().and_then(|id| b.app.ui.node(id));
            let group = group.filter(|n| n.rect.x >= SIDEBAR).and_then(|n| match n.behaviour {
                Behaviour::Pick(group, _) => Some(group),
                _ => None,
            });
            if group.is_some_and(|group| explored.insert(group)) {
                for key in [Key::Down, Key::Right] {
                    for _ in 0..80 {
                        b.key(key);
                        let before = reached.len();
                        visit(&mut b, &mut reached);
                        if reached.len() == before {
                            break;
                        }
                    }
                }
            }
        }
        let missed: Vec<&str> = wanted.iter().filter(|n| !reached.contains(&n.id)).map(|n| n.name.as_str()).collect();
        if !missed.is_empty() {
            wrong.push(format!("{}: never focused {missed:?}", page.name));
        }
        if !unringed.is_empty() {
            wrong.push(format!("{}: no ring on {unringed:?}", page.name));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Everything on every page that opens a popup when activated.
fn openers() -> Vec<(&'static str, u64, String)> {
    let mut all = Vec::new();
    for page in pages::ALL.iter() {
        let b = Bench::open(page.name);
        for n in b.app.ui.nodes() {
            if matches!(n.behaviour, Behaviour::Open(_)) && !n.disabled && n.rect.x >= SIDEBAR {
                all.push((page.name, n.id, n.name.clone()));
            }
        }
    }
    all
}

#[test]
fn goal_a06_popups_stay_on_screen_hold_focus_and_close() {
    let openers = openers();
    assert!(openers.len() > 20, "{}", openers.len());
    let mut wrong = Vec::new();
    for (page, id, name) in openers {
        let mut fail = |what: &str| wrong.push(format!("{page} / {name}: {what}"));
        let mut b = Bench::open(page);
        b.app.act(id, Action::Focus);
        b.settle();
        b.key(Key::Enter);
        let inside: Vec<Node> = b.app.ui.nodes().iter().filter(|n| n.scope != 0).cloned().collect();
        if inside.is_empty() {
            fail("Enter opens nothing");
            continue;
        }
        let scope = inside[inside.len() - 1].scope;
        let screen = loog_render::Rect::new(0.0, 0.0, 1100.0, 720.0);
        // Panels swallow presses; their area is the surface itself.
        for n in inside.iter().filter(|n| n.behaviour == Behaviour::Block) {
            let r = n.rect;
            if r.x < -0.5 || r.y < -0.5 || r.x + r.w > screen.w + 0.5 || r.y + r.h > screen.h + 0.5 {
                fail(&format!("off screen at {r:?}"));
            }
        }
        // Tab does not leave.
        for _ in 0..12 {
            b.key(Key::Tab);
            let at = b.app.ui.focused().and_then(|f| b.app.ui.node(f)).map(|n| n.scope);
            if at.is_some_and(|s| s == 0) {
                fail("Tab escapes");
                break;
            }
        }
        // Escape closes, except what must be answered, and focus goes back.
        b.key(Key::Escape);
        if b.app.ui.nodes().iter().any(|n| n.scope == scope) {
            if page != "Alert Dialog" {
                fail("Escape leaves it open");
            }
        } else if b.app.ui.focused() != Some(id) {
            fail("focus does not return");
        }
        // A press outside closes it too.
        let mut b = Bench::open(page);
        b.click_id(id);
        if !b.app.ui.nodes().iter().any(|n| n.scope != 0) {
            fail("a click opens nothing");
            continue;
        }
        let blocks: Vec<loog_render::Rect> =
            b.app.ui.nodes().iter().filter(|n| n.behaviour == Behaviour::Block).map(|n| n.rect).collect();
        let outside = [(2.0, 2.0), (1097.0, 2.0), (2.0, 717.0), (1097.0, 717.0), (550.0, 2.0)]
            .into_iter()
            .find(|&(x, y)| blocks.iter().all(|r| !r.contains(x, y)));
        if let Some((x, y)) = outside {
            b.click_at(x, y);
            let open = b.app.ui.nodes().iter().any(|n| n.scope != 0);
            if open != (page == "Alert Dialog") {
                fail(if open { "an outside press leaves it open" } else { "closed without an answer" });
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn goal_a06_popups_flip_at_the_edges() {
    // The same popover near the bottom goes above its button.
    let mut b = Bench::open("Popover");
    let first = b.app.ui.nodes().iter().find(|n| matches!(n.behaviour, Behaviour::Open(_))).expect("a popover").clone();
    let anchor = loog_render::Rect::new(1060.0, 690.0, 30.0, 20.0);
    let (area, side) = loog_ui::overlay::place(anchor, (260.0, 180.0), b.app.ui.screen, loog_ui::overlay::Side::Bottom, 4.0);
    assert_eq!(side, loog_ui::overlay::Side::Top);
    assert!(area.x + area.w <= 1100.0 && area.y + area.h <= anchor.y);
    b.click_id(first.id);
    let panel = b.app.ui.nodes().iter().find(|n| n.behaviour == Behaviour::Block).expect("a panel").rect;
    assert!(panel.y >= first.rect.y + first.rect.h, "below while there is room");
}

#[test]
fn goal_a07_tab_goes_both_ways_and_arrows_move_within_groups() {
    let mut b = Bench::open("Button");
    let mut there = Vec::new();
    for _ in 0..80 {
        b.key(Key::Tab);
        there.push(b.app.ui.focused().expect("focus"));
    }
    let shift = Modifiers { shift: true, ..Modifiers::default() };
    for &expected in there.iter().rev().skip(1) {
        b.chord(Key::Tab, shift);
        assert_eq!(b.app.ui.focused(), Some(expected));
    }
    let mut b = Bench::open("Radio Group");
    b.tab_to("默认");
    b.key(Key::Down);
    assert_eq!(b.focused(), "舒适");
    assert_eq!(b.access("舒适").checked, Some(true), "moving chooses a radio button");
    b.key(Key::End);
    assert_eq!(b.focused(), "紧凑");
    b.key(Key::Down);
    assert_eq!(b.focused(), "默认", "round again");
    // A click focuses without a ring; the next key shows it.
    b.click("舒适");
    let id = b.app.ui.focused().expect("focus");
    assert!(!b.app.ui.focus_ring(id));
    b.key(Key::Tab);
    assert!(b.app.ui.focus_ring(b.app.ui.focused().expect("focus")));
}

#[test]
fn goal_a05_pages_reflow_when_the_window_narrows() {
    let mut b = Bench::open("Button");
    let names = ["Default", "Outline", "Secondary", "Ghost", "Destructive", "Link"];
    let rows = |b: &Bench| {
        let mut tops: Vec<i32> = names.iter().map(|n| b.node(n).rect.y as i32).collect();
        tops.dedup();
        tops.len()
    };
    assert_eq!(rows(&b), 1);
    let sidebar = b.app.ui.nodes().iter().find(|n| n.name == "Calendar").expect("a tab").rect;
    b.width = 520;
    b.settle();
    assert!(rows(&b) > 1, "the buttons wrap");
    for name in names {
        let r = b.node(name).rect;
        assert!(r.x >= SIDEBAR && r.x + r.w <= 520.0, "{name} at {r:?}");
    }
    // Nothing overlaps.
    let all: Vec<_> = names.iter().map(|n| b.node(n).rect).collect();
    for (i, a) in all.iter().enumerate() {
        for z in &all[i + 1..] {
            assert!(a.x + a.w <= z.x || z.x + z.w <= a.x || a.y + a.h <= z.y || z.y + z.h <= a.y, "{a:?} {z:?}");
        }
    }
    let narrowed = b.app.ui.nodes().iter().find(|n| n.name == "Calendar").expect("a tab").rect;
    assert_eq!(sidebar, narrowed, "the sidebar keeps its width");
}

#[test]
fn goal_a05_a_scroll_container_clips_and_scrolls() {
    // The page at the top of the list, and one far enough down to start scrolled.
    let (top, far) = (pages::ALL[0].name, pages::ALL[36].name);
    let mut b = Bench::open(far);
    b.width = 1100;
    // The sidebar lists more pages than fit.
    let tab = |b: &Bench, name: &str| b.app.ui.nodes().iter().find(|n| n.name == name && n.rect.x < SIDEBAR).expect("a tab").rect;
    let last = pages::ALL.last().expect("a page").name;
    assert!(tab(&b, last).y > 720.0, "out of view");
    let before = tab(&b, far).y;
    b.send(Event::Wheel { x: 50.0, y: 300.0, delta: 100.0 });
    assert!(tab(&b, last).y < 720.0, "scrolled to the end");
    assert!(tab(&b, far).y < before);
    // What scrolled out of view cannot be pressed.
    let first = tab(&b, top);
    assert_eq!(first.h, 0.0, "nothing of it is left to press: {first:?}");
    let page = b.app.page();
    // Where it would be drawn without the clip.
    b.click_at(first.x + 10.0, 24.0);
    assert_eq!(b.app.page(), page);
    b.send(Event::Wheel { x: 50.0, y: 300.0, delta: -100.0 });
    assert!(tab(&b, top).y >= 48.0);
}

#[test]
fn goal_a08_both_themes_come_from_the_same_variables() {
    let rgb = |c: Color| c.0 & 0x00ff_ffff;
    let light = Theme::light();
    let dark = Theme::dark();
    // Shades only the light theme has: drawn in the dark, one was written in.
    let only_light = [light.border, light.muted, light.muted_foreground].map(rgb);
    let only_dark = [dark.border, dark.muted, dark.muted_foreground].map(rgb);
    let mut wrong = Vec::new();
    for (number, page) in pages::ALL.iter().enumerate() {
        for (is_dark, theme, foreign) in [(false, light, only_dark), (true, dark, only_light)] {
            let mut app = Workbench::open(number + 1);
            let mut engine = Engine::new(false);
            engine.preferences.dark = is_dark;
            let view = Viewport { width: 1100, height: 720, scale: 1.0 };
            let plan = engine.build(&mut app, &mut Inked, &view, 1.0, "test").expect("a first frame");
            // What an instance fills with and what it borders with.
            let drawn = || plan.instances.iter().flat_map(|i| [i.color, i.color2]).filter(|c| c >> 24 != 0);
            let seen = |token: Color| drawn().any(|c| c & 0x00ff_ffff == rgb(token));
            assert!(seen(theme.foreground) && seen(theme.border), "{}: draws with the theme", page.name);
            if let Some(c) = drawn().find(|c| foreign.contains(&(c & 0x00ff_ffff))) {
                wrong.push(format!("{} dark={is_dark}: #{:08x}", page.name, c.swap_bytes()));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn goal_a09_every_page_mirrors_from_right_to_left() {
    let mut wrong = Vec::new();
    for page in pages::ALL.iter() {
        let b = Bench::open(page.name);
        let mut mirrored = Bench::open(page.name);
        mirrored.click("从右到左");
        assert!(mirrored.app.ui.rtl);
        let mut off = Vec::new();
        for n in b.app.ui.nodes() {
            let Some(m) = mirrored.app.ui.node(n.id) else { continue };
            if n.rect.w <= 0.0 || n.rect.h <= 0.0 || n.name.is_empty() {
                continue;
            }
            // The same control sits as far from the right as it did from the left.
            if (1100.0 - n.rect.x - n.rect.w - m.rect.x).abs() > 3.0 || (n.rect.y - m.rect.y).abs() > 0.5 {
                off.push(format!("{} {:.0}+{:.0} -> {:.0}+{:.0}", n.name, n.rect.x, n.rect.w, m.rect.x, m.rect.w));
            }
        }
        if !off.is_empty() {
            off.truncate(4);
            wrong.push(format!("{}: {off:?}", page.name));
        }
    }
    assert!(wrong.is_empty(), "{} pages: {wrong:#?}", wrong.len());
}

/// Presses at one point and lets go at another, as selecting text does.
fn select(b: &mut Bench, name: &str) {
    let r = b.node(name).rect;
    let stops = b.node(name).stops;
    let (first, last) = (stops[0], stops[stops.len() - 1]);
    assert!(r.contains(first.0 + 1.0, first.1), "{name}: {r:?} {first:?}");
    b.drag((first.0, first.1), (last.0, last.1));
}

fn ctrl() -> Modifiers {
    Modifiers { ctrl: true, ..Modifiers::default() }
}

#[test]
fn goal_b03_read_only_text_can_be_selected_and_copied() {
    let mut b = Bench::open("Typography");
    let lead = "一个关于国王和玩笑的小故事。";
    let node = b.node(lead);
    let at = |n: usize| (node.stops[n].0, node.stops[n].1);
    // By dragging over some of it.
    b.drag(at(1), at(5));
    assert_eq!(b.app.copy(false).as_deref(), Some("个关于国"));
    // Cutting copies and leaves it; typing and pasting do nothing.
    assert_eq!(b.app.copy(true).as_deref(), Some("个关于国"));
    b.write("x");
    b.key(Key::Backspace);
    b.key(Key::Delete);
    assert!(!b.app.paste("y"));
    b.settle();
    assert_eq!(b.node(lead).name, lead);
    assert!(!b.app.act(b.node(lead).id, Action::SetValue("z".into())));
    // All of it by keys, and part of it by Shift and arrows.
    b.chord(Key::Char('A'), ctrl());
    assert_eq!(b.app.copy(false).as_deref(), Some(lead));
    b.key(Key::Home);
    let shift = Modifiers { shift: true, ..Modifiers::default() };
    (0..3).for_each(|_| b.chord(Key::Right, shift));
    assert_eq!(b.app.copy(false).as_deref(), Some("一个关"));
    // A chat bubble too, reached by keyboard alone.
    let mut b = Bench::open("Bubble");
    b.tab_to("次要样式的气泡");
    b.chord(Key::Char('A'), ctrl());
    assert_eq!(b.app.copy(false).as_deref(), Some("次要样式的气泡"));
    select(&mut b, "默认样式的气泡");
    assert_eq!(b.app.copy(false).as_deref(), Some("默认样式的气泡"));
}

#[test]
fn goal_b01_a_textarea_takes_lines_and_moves_between_them() {
    let mut b = Bench::open("Textarea");
    b.click("自我介绍");
    b.write("第一行");
    b.key(Key::Enter);
    b.write("second");
    b.key(Key::Enter);
    b.write("三");
    let bio = id("area.bio");
    assert_eq!(b.app.ui.text(bio), "第一行\nsecond\n三");
    // Home and End stay on the line; with Ctrl they go to the ends.
    b.key(Key::Up);
    b.key(Key::Home);
    b.write(">");
    b.key(Key::End);
    b.write("<");
    assert_eq!(b.app.ui.text(bio), "第一行\n>second<\n三");
    b.chord(Key::Home, ctrl());
    b.write("0");
    b.chord(Key::End, ctrl());
    b.write("9");
    assert_eq!(b.app.ui.text(bio), "0第一行\n>second<\n三9");
    // Shift selects across lines.
    b.chord(Key::Home, ctrl());
    b.chord(Key::Down, Modifiers { shift: true, ..Modifiers::default() });
    assert_eq!(b.app.copy(false).as_deref(), Some("0第一行\n"));
    // A click lands on the line clicked.
    let stops = b.node("自我介绍").stops;
    let second = stops.iter().filter(|s| s.1 > stops[0].1).map(|s| s.1).fold(f32::MAX, f32::min);
    let x = stops[0].0;
    b.click_at(x + 1.0, second);
    b.write("*");
    assert_eq!(b.app.ui.text(bio), "0第一行\n*>second<\n三9");
}

#[test]
fn goal_b01_long_text_wraps_and_scrolls() {
    let mut b = Bench::open("Textarea");
    b.click("自我介绍");
    b.write(&"很长的一段话".repeat(20));
    let node = b.node("自我介绍");
    let mut rows: Vec<i32> = node.stops.iter().map(|s| s.1 as i32).collect();
    rows.dedup();
    assert!(rows.len() > 2, "wrapped onto {} lines", rows.len());
    (0..12).for_each(|i| {
        b.key(Key::Enter);
        b.write(&format!("行{i}"));
    });
    // The caret's line is in view after typing past the bottom.
    let caret_y = |b: &Bench| {
        let caret = b.app.ui.text(id("area.bio")).len();
        b.node("自我介绍").stops.iter().rev().find(|s| s.2 == caret).expect("a stop").1
    };
    let r = b.node("自我介绍").rect;
    let below = caret_y(&b);
    assert!(below > r.y && below < r.y + r.h, "{below} in {r:?}");
    // The wheel moves away from it, and the next key comes back.
    let (x, y) = r.center();
    b.send(Event::Wheel { x, y, delta: -30.0 });
    assert!(caret_y(&b) > r.y + r.h, "scrolled to the top");
    b.write("末");
    let back = caret_y(&b);
    assert!(back > r.y && back < r.y + r.h);
    // Page keys move by what is in view.
    b.key(Key::PageUp);
    b.write("P");
    let text = b.app.ui.text(id("area.bio")).to_string();
    let line = text.lines().position(|l| l.contains('P')).expect("typed");
    assert!(line < text.lines().count() - 2, "several lines up, on {line}");
}

/// Tab goes all the way round without ever landing on `name`.
fn never_focused(b: &mut Bench, name: &str) {
    for _ in 0..200 {
        b.key(Key::Tab);
        assert_ne!(b.focused(), name);
    }
}

#[test]
fn goal_c37_accordion() {
    let mut b = Bench::open("Accordion");
    let (single, multi) = (id("acc.single"), id("acc.multi"));
    b.click_id(part(single, 0));
    assert!(b.has("是的，遵循 WAI-ARIA 的做法。"));
    b.click_id(part(single, 1));
    assert_eq!((b.app.ui.flag(part(single, 0)), b.app.ui.flag(part(single, 1))), (false, true), "one at a time");
    b.click_id(part(multi, 0));
    b.click_id(part(multi, 1));
    assert!(b.app.ui.flag(part(multi, 0)) && b.app.ui.flag(part(multi, 1)), "both stay open");
    b.click("企业功能（停用）");
    assert!(!b.has("暂未开放。"));
    b.tab_to("订阅与计费");
    b.key(Key::Enter);
    assert!(b.has("按月计费，随时取消。"));
    assert_eq!(b.access("订阅与计费").expanded, Some(true));
    b.key(Key::Space);
    assert!(!b.has("按月计费，随时取消。"));
}

#[test]
fn goal_c38_alert() {
    let mut b = Bench::open("Alert");
    assert_eq!(b.access("付款成功").role, Role::Group);
    assert_eq!(b.access("付款失败").role, Role::Group);
    b.click("开启");
    b.tab_to("开启");
    b.key(Key::Enter);
    assert_eq!(b.number("alert.count"), 2.0);
}

#[test]
fn goal_c39_aspect_ratio() {
    let b = Bench::open("Aspect Ratio");
    for (name, ratio) in [("16:9 图片", 16.0 / 9.0), ("1:1 图片", 1.0), ("9:16 图片", 9.0 / 16.0)] {
        let r = b.node(name).rect;
        assert!((r.w / r.h - ratio).abs() < 0.01, "{name}: {r:?}");
        assert_eq!(b.access(name).role, Role::Image);
    }
}

#[test]
fn goal_c40_avatar() {
    let mut b = Bench::open("Avatar");
    let sizes: Vec<f32> = ["Ada Lovelace", "Grace Hopper", "林 小明"].iter().map(|n| b.node(n).rect.w).collect();
    assert_eq!(sizes, [32.0, 40.0, 52.0]);
    assert_eq!(b.access("Ada Lovelace").role, Role::Image);
    assert_eq!(loog_ui::display::initials("grace hopper"), "GH");
    assert!(b.has("+3"), "six in the group, three shown");
    assert!(b.node("Carl Dee").rect.x < b.node("Ann Bee").rect.x + b.node("Ann Bee").rect.w, "they overlap");
    never_focused(&mut b, "Ada Lovelace");
}

#[test]
fn goal_c41_badge() {
    let mut b = Bench::open("Badge");
    for name in ["默认", "次要", "危险", "描边", "幽灵", "已验证", "生成中"] {
        assert_eq!(b.access(name).role, Role::Text, "{name}");
    }
    assert!(b.node("已验证").rect.w > b.node("默认").rect.w, "room for the icon");
    assert_eq!(b.access("链接徽标").role, Role::Link);
    b.click("链接徽标");
    b.tab_to("链接徽标");
    b.key(Key::Enter);
    assert_eq!(b.number("badge.count"), 2.0);
}

#[test]
fn goal_c42_card() {
    let mut b = Bench::open("Card");
    for name in ["注册", "登录", "用其他方式"] {
        b.click(name);
        assert_eq!(b.text("card.last"), name);
    }
    b.tab_to("邮箱");
    b.write("a@b.c");
    assert_eq!(b.text("card.mail"), "a@b.c");
    b.tab_to("登录");
    b.key(Key::Enter);
    assert_eq!(b.text("card.last"), "登录");
    assert_eq!(b.access("登录账户").role, Role::Group);
    assert!(b.node("小号卡片").rect.h < b.node("登录账户").rect.h);
}

#[test]
fn goal_c43_carousel() {
    let mut b = Bench::open("Carousel");
    let (row, column) = (id("car.row"), id("car.column"));
    assert!(b.at(part(row, 1)).disabled, "no going back from the first");
    b.click_id(part(row, 2));
    assert_eq!(b.number("car.row"), 1.0);
    b.click_id(part(row, 3));
    b.key(Key::Right);
    assert_eq!(b.number("car.row"), 2.0);
    b.key(Key::Left);
    assert_eq!(b.number("car.row"), 1.0);
    let (x, y) = b.at(part(row, 3)).rect.center();
    b.drag((x, y), (x - 120.0, y));
    assert_eq!(b.number("car.row"), 2.0, "pulled to the next");
    b.drag((x, y), (x - 20.0, y));
    assert_eq!(b.number("car.row"), 2.0, "too short a pull springs back");
    assert_eq!(b.at(part(row, 3)).value.as_deref(), Some("Slide 3 of 5"));
    b.click_id(part(column, 1));
    assert_eq!(b.number("car.column"), 2.0, "wraps to the last");
    b.click_id(part(column, 3));
    b.key(Key::Down);
    assert_eq!(b.number("car.column"), 0.0);
}

#[test]
fn goal_c44_chart() {
    let mut b = Bench::open("Chart");
    assert!(b.node("二月 桌面").rect.h > b.node("四月 桌面").rect.h, "taller for more");
    assert!(!b.has("一月 桌面: 186"));
    b.hover("一月 桌面");
    assert!(b.has("一月 桌面: 186"));
    b.send(Event::PointerMove { x: 1090.0, y: 710.0 });
    assert!(!b.has("一月 桌面: 186"));
    b.tab_to("一月 桌面");
    assert!(b.has("一月 桌面: 186"), "keyboard focus reads it out");
    b.key(Key::Right);
    assert_eq!(b.focused(), "一月 移动");
    b.key(Key::Right);
    assert_eq!(b.focused(), "二月 桌面");
    assert!(b.has("二月 桌面: 305"));
    assert_eq!(b.access("二月 桌面").value.as_deref(), Some("305"));
}

#[test]
fn goal_c45_collapsible() {
    let mut b = Bench::open("Collapsible");
    assert!(!b.has("loog/ui"));
    b.click("收藏了 3 个仓库");
    assert!(b.has("loog/ui"));
    b.click("嵌套：更多");
    assert!(b.has("里层条目"));
    b.tab_to("收藏了 3 个仓库");
    b.key(Key::Enter);
    assert!(!b.has("loog/ui") && !b.has("里层条目"));
    assert_eq!(b.access("收藏了 3 个仓库").expanded, Some(false));
    b.key(Key::Space);
    assert!(b.has("里层条目"), "the inner one is as it was left");
}

#[test]
fn goal_c46_data_table() {
    let mut b = Bench::open("Data Table");
    let table = id("payments");
    let rows = |b: &Bench| {
        let mut all: Vec<Node> = b.app.ui.nodes().iter().filter(|n| n.role == Role::ListItem && n.name.contains('@')).cloned().collect();
        all.sort_by(|a, b| a.rect.y.total_cmp(&b.rect.y));
        all.into_iter().map(|n| n.name).collect::<Vec<_>>()
    };
    assert_eq!(rows(&b).len(), 10);
    b.click("Filter");
    b.write("lee");
    assert_eq!(rows(&b), ["lee12@example.com 待付款 ¥100.00"]);
    (0..3).for_each(|_| b.key(Key::Backspace));
    b.click("金额");
    assert!(rows(&b)[0].ends_with("¥18.00"));
    b.click("金额");
    assert!(rows(&b)[0].ends_with("¥920.00"));
    b.click("Next");
    assert!(!rows(&b)[0].ends_with("¥920.00"));
    b.tab_to("Previous");
    b.key(Key::Enter);
    assert!(rows(&b)[0].ends_with("¥920.00"));
    b.click("Choose vic48@example.com");
    assert_eq!(b.access("Choose vic48@example.com").checked, Some(true));
    b.click("Choose all");
    assert_eq!((0..24).filter(|&i| b.app.ui.flag(part(table, 1000 + i))).count(), 10);
    b.click("Choose all");
    assert_eq!((0..24).filter(|&i| b.app.ui.flag(part(table, 1000 + i))).count(), 0);
    b.click("Rows a page");
    b.click("20 a page");
    let listed = b.app.ui.nodes().iter().filter(|n| n.role == Role::ListItem && n.name.contains('@')).count();
    assert!(listed > 10, "{listed}");
    b.click("Columns");
    b.click("Show 状态");
    assert!(!b.has("状态"));
    b.key(Key::Escape);
    b.click("Actions for vic48@example.com");
    b.click("查看详情");
    assert_eq!(b.text("payments.done"), "vic48@example.com：查看详情");
}

#[test]
fn goal_c47_direction() {
    let mut b = Bench::open("Direction");
    // How far along its row the action sits.
    let along = |b: &Bench| (b.node("操作").rect.x - b.node("方向示例").rect.x) / b.node("方向示例").rect.w;
    let row = b.node("方向示例").rect.x;
    assert!(along(&b) > 0.5);
    b.click("从右到左排版");
    assert!(b.app.ui.rtl);
    assert!(along(&b) < 0.5, "the action moved to the other end");
    assert!(b.node("方向示例").rect.x > row, "the whole page is mirrored");
    b.tab_to("从右到左排版");
    b.key(Key::Up);
    assert!(!b.app.ui.rtl);
    assert_eq!(b.node("方向示例").rect.x, row);
}

#[test]
fn goal_c48_empty() {
    let mut b = Bench::open("Empty");
    for name in ["创建项目", "导入项目", "刷新"] {
        b.click(name);
        assert_eq!(b.text("empty.last"), name);
    }
    b.tab_to("留言");
    b.key(Key::Enter);
    assert_eq!(b.text("empty.last"), "留言");
    for title in ["还没有项目", "没有通知", "成员不在线"] {
        assert_eq!(b.access(title).role, Role::Group);
    }
}

#[test]
fn goal_c49_item() {
    let mut b = Bench::open("Item");
    let heights: Vec<f32> = ["默认条目", "描边条目", "紧凑条目"].iter().map(|n| b.node(n).rect.h).collect();
    assert_eq!(heights, [64.0, 52.0, 36.0]);
    for name in ["查看", "添加", "链接条目"] {
        b.click(name);
        assert_eq!(b.text("item.last"), name);
    }
    assert_eq!(b.access("链接条目").role, Role::Link);
    b.tab_to("查看");
    b.key(Key::Enter);
    assert_eq!(b.text("item.last"), "查看");
    b.tab_to("链接条目");
    b.key(Key::Enter);
    assert_eq!(b.text("item.last"), "链接条目");
    assert!(b.has("甲成员") && b.has("乙成员"));
}

#[test]
fn goal_c50_kbd() {
    let mut b = Bench::open("Kbd");
    for name in ["⌘", "⇧", "Esc", "Enter", "Ctrl+B", "Ctrl+Shift+P"] {
        assert_eq!(b.access(name).role, Role::Text, "{name}");
    }
    assert!(b.node("Ctrl+Shift+P").rect.w > b.node("Ctrl+B").rect.w);
    never_focused(&mut b, "Ctrl+B");
}

#[test]
fn goal_c51_progress() {
    let mut b = Bench::open("Progress");
    assert_eq!(b.access("上传进度").value.as_deref(), Some("33%"));
    assert_eq!(b.access("上传进度").role, Role::ProgressBar);
    b.tab_to("调节进度");
    b.key(Key::Right);
    assert_eq!(b.access("上传进度").value.as_deref(), Some("34%"));
    b.key(Key::End);
    assert_eq!(b.access("纯进度条").value.as_deref(), Some("100%"));
    let track = b.node("调节进度").rect;
    b.click_at(track.x + 2.0, track.center().1);
    assert!(b.number("progress.amount") < 5.0);
}

#[test]
fn goal_c52_resizable() {
    let mut b = Bench::open("Resizable");
    b.tab_to("左右分栏");
    let x = b.node("左右分栏").rect.x;
    b.key(Key::Right);
    assert!(b.node("左右分栏").rect.x > x);
    b.key(Key::Home);
    assert_eq!(b.number("split.row"), 15.0, "a pane never closes");
    b.key(Key::End);
    assert_eq!(b.number("split.row"), 85.0);
    let (hx, hy) = b.node("左右分栏").rect.center();
    b.drag((hx, hy), (hx - 147.0, hy));
    assert!((b.number("split.row") - 50.0).abs() <= 1.0, "{}", b.number("split.row"));
    let y = b.node("上下分栏").rect.y;
    b.tab_to("上下分栏");
    b.key(Key::Down);
    assert!(b.node("上下分栏").rect.y > y);
    let (vx, vy) = b.node("上下分栏").rect.center();
    b.drag((vx, vy), (vx, vy - 40.0));
    assert!(b.node("上下分栏").rect.y < y);
}

#[test]
fn goal_c53_scroll_area() {
    let mut b = Bench::open("Scroll Area");
    let offset = |b: &Bench, name: &str| b.access(name).value.unwrap().parse::<f32>().unwrap();
    let (x, y) = b.node("版本列表").rect.center();
    b.send(Event::Wheel { x, y, delta: 2.0 });
    assert!(offset(&b, "版本列表") > 0.0);
    b.tab_to("版本列表");
    b.key(Key::End);
    let end = offset(&b, "版本列表");
    assert!(end > 800.0);
    b.key(Key::Home);
    assert_eq!(offset(&b, "版本列表"), 0.0);
    let (tx, ty) = b.node("版本列表 scrollbar").rect.center();
    b.drag((tx, ty), (tx, ty + 400.0));
    assert_eq!(offset(&b, "版本列表"), end, "the bar drags to the end");
    b.tab_to("图片行");
    b.key(Key::Right);
    assert_eq!(offset(&b, "图片行"), 40.0);
    let (tx, ty) = b.node("图片行 scrollbar").rect.center();
    b.drag((tx, ty), (tx + 40.0, ty));
    assert!(offset(&b, "图片行") > 80.0);
}

#[test]
fn goal_c54_separator() {
    let mut b = Bench::open("Separator");
    let all: Vec<Node> = b.app.ui.nodes().iter().filter(|n| n.role == Role::Separator).cloned().collect();
    assert_eq!(all.len(), 3);
    assert_eq!(all.iter().filter(|n| n.rect.w > n.rect.h).count(), 1, "one across, two down");
    never_focused(&mut b, "Divider");
}

#[test]
fn goal_c55_skeleton() {
    let mut b = Bench::open("Skeleton");
    let shapes = b.app.ui.nodes().iter().filter(|n| n.name == "Loading").count();
    assert_eq!(shapes, 19, "avatar, lines, card and table");
    assert_eq!(b.access("Loading").role, Role::ProgressBar);
    assert!(!b.still_for_good(), "it pulses");
    b.app.ui.reduced_motion = true;
    b.app.event(Event::Woken);
    assert!(b.still_for_good(), "and rests when motion is to be reduced");
}

#[test]
fn goal_c56_spinner() {
    let mut b = Bench::open("Spinner");
    let sizes: Vec<f32> = b.app.ui.nodes().iter().filter(|n| n.name == "Loading").map(|n| n.rect.w).collect();
    assert_eq!(sizes, [14.0, 20.0, 28.0, 40.0]);
    assert!(b.has("处理中") && b.has("同步中"), "in a button and in a badge");
    assert!(!b.still_for_good());
    b.app.ui.reduced_motion = true;
    b.app.event(Event::Woken);
    assert!(b.still_for_good());
}

#[test]
fn goal_c57_table() {
    let mut b = Bench::open("Table");
    assert!(b.has("INV001 已支付 银行卡 ¥250.00"));
    assert_eq!(b.access("最近的账单").role, Role::Group);
    b.click("Actions for INV001");
    b.click("删除");
    assert_eq!(b.text("invoices.done"), "INV001：删除");
    b.tab_to("Actions for INV002");
    b.key(Key::Enter);
    b.key(Key::Enter);
    assert_eq!(b.text("invoices.done"), "INV002：复制编号");
}

#[test]
fn goal_c58_typography() {
    let mut b = Bench::open("Typography");
    let long = "从前在一个遥远的地方，有一位很懒的国王，整天躺在宝座上。有一天大臣们带来一个难题：国库快要空了。他想了很久，决定向人们的玩笑征税。";
    let paragraph = b.node(long).rect;
    assert!(paragraph.h >= 30.0, "a long paragraph wraps: {paragraph:?}");
    assert!(b.node("笑税的故事").rect.h > b.node("税率").rect.h, "heading levels");
    for name in ["一个关于国王和玩笑的小故事。", "他说：人们每讲一个笑话，就应当缴税。", "一级双关：五个铜板", "cargo run --release", "国库与心情"] {
        assert!(b.has(name), "{name}");
    }
    let quote = b.node("他说：人们每讲一个笑话，就应当缴税。").rect;
    assert!(quote.y > paragraph.y + paragraph.h, "nothing overlaps");
    b.click("从右到左");
    assert!(b.app.ui.rtl && b.has(long));
}

#[test]
fn goal_c59_attachment() {
    let mut b = Bench::open("Attachment");
    let value = |b: &Bench, name: &str| b.access(name).value.unwrap();
    assert_eq!(value(&b, "报告.pdf"), "Waiting to upload");
    assert_eq!(value(&b, "数据.csv"), "Uploading 62%");
    assert_eq!(value(&b, "录音.mp3"), "Processing…");
    assert_eq!(value(&b, "损坏.zip"), "Upload failed");
    assert_eq!(value(&b, "风景.png"), "Uploaded");
    let heights: Vec<f32> = ["报告.pdf", "小号.txt", "超小.txt"].iter().map(|n| b.node(n).rect.h).collect();
    assert_eq!(heights, [60.0, 48.0, 36.0]);
    assert!(b.node("纵向.png").rect.h > b.node("纵向.png").rect.w);
    b.click("报告.pdf");
    assert_eq!(b.text("files.last"), "打开 报告.pdf");
    b.click("Remove 报告.pdf");
    assert!(!b.has("报告.pdf"), "the button acts, not the card under it");
    assert_eq!(b.text("files.last"), "移除了 报告.pdf");
    b.tab_to("Remove 数据.csv");
    b.key(Key::Enter);
    assert!(!b.has("数据.csv"));
    b.click("全部恢复");
    assert!(b.has("报告.pdf") && b.has("数据.csv"));
}

#[test]
fn goal_c60_bubble() {
    let mut b = Bench::open("Bubble");
    let mine = b.node("默认样式的气泡").rect;
    let theirs = b.node("次要样式的气泡").rect;
    assert!(mine.x > theirs.x, "mine on the right");
    for name in ["弱化", "着色", "描边", "幽灵", "危险"] {
        assert!(b.has(&format!("{name}样式的气泡")));
    }
    let long = id("long");
    let short = b.at(long).rect.h;
    b.click("Show more");
    assert!(b.at(long).rect.h > short);
    b.tab_to("Show less");
    b.key(Key::Enter);
    assert_eq!(b.at(long).rect.h, short);
    assert_eq!(b.access("React 👍").value.as_deref(), Some("👍 2"));
    b.click("React 👍");
    assert_eq!(b.access("React 👍").value.as_deref(), Some("👍 3"));
    assert_eq!(b.access("React 👍").checked, Some(true));
    b.tab_to("React 👍");
    b.key(Key::Space);
    assert_eq!(b.access("React 👍").value.as_deref(), Some("👍 2"));
    let gap = b.node("两条靠在一起").rect.y - (b.node("同一个人连续发").rect.y + b.node("同一个人连续发").rect.h);
    assert!(gap < 8.0, "a group sits close");
}

#[test]
fn goal_c61_code_block() {
    let mut b = Bench::open("Code Block");
    b.click_id(part(id("code.main"), 1));
    assert_eq!(b.copied.as_deref(), Some(pages::chat::SAMPLE));
    assert!(b.has("Copied"));
    b.pass(2.0);
    assert!(!b.has("Copied"), "the note goes away");
    let long = id("code.long");
    let folded = b.at(long).rect.h;
    b.click("Show all");
    let unfolded = b.at(long).rect.h;
    assert!(unfolded > folded);
    b.click_id(part(long, 2));
    assert!(b.at(long).rect.h > unfolded, "wrapping takes more lines");
    b.click_id(part(long, 2));
    let (x, y) = b.at(part(long, 6)).rect.center();
    b.send(Event::Wheel { x, y, delta: 2.0 });
    assert!(b.app.ui.scroll(part(long, 6)).offset > 0.0, "a long line scrolls sideways");
    b.tab_to("Collapse code");
    b.key(Key::Enter);
    assert_eq!(b.at(long).rect.h, folded);
    assert!(b.has("price.rs 差异"));
}

#[test]
fn goal_c62_marker() {
    let mut b = Bench::open("Marker");
    for name in ["已浏览 4 个文件", "正在运行测试", "今天", "对话已被整理"] {
        assert_eq!(b.access(name).role, Role::Text, "{name}");
    }
    b.click("查看改动");
    b.tab_to("查看改动");
    b.key(Key::Enter);
    assert_eq!(b.number("mark.count"), 2.0);
    assert!(!b.still_for_good(), "the busy one turns");
}

#[test]
fn goal_c63_message() {
    let mut b = Bench::open("Message");
    assert!(b.has("小组助手 · 10:24") && b.has("我 · 10:25") && b.has("已读"));
    assert!(b.node("好的，发吧。").rect.x > b.node("构建已经通过。").rect.x);
    assert!(b.node("我").rect.x > b.node("小组助手").rect.x, "each avatar on its own side");
    assert_eq!(b.app.ui.nodes().iter().filter(|n| n.name == "小组助手").count(), 1, "a group shows it once");
    b.click("复制消息");
    assert_eq!(b.copied.as_deref(), Some("要我把结果发给大家吗？"));
    b.tab_to("赞同");
    b.key(Key::Enter);
    assert_eq!(b.text("thread.last"), "赞同");
}

#[test]
fn goal_c64_message_scroller() {
    let mut b = Bench::open("Message Scroller");
    assert!(b.has("第 11 条消息") && !b.has("第 0 条消息"), "starts at the newest");
    assert!(!b.has("Scroll to the end"));
    b.click("收到新消息");
    assert!(b.has("第 12 条消息"), "and follows");
    let (x, y) = b.node("Messages").rect.center();
    b.send(Event::Wheel { x, y, delta: -2.0 });
    assert!(b.has("Scroll to the end"));
    let held = b.node("第 8 条消息").rect.y;
    b.click("收到新消息");
    assert_eq!(b.node("第 8 条消息").rect.y, held, "scrolled away, it stays put");
    b.click("加载更早消息");
    assert_eq!(b.node("第 8 条消息").rect.y, held, "history arrives above without moving it");
    b.click("Scroll to the end");
    assert!(b.has("第 13 条消息") && !b.has("Scroll to the end"));
    b.click("跳到第 3 条");
    let top = b.node("Messages").rect.y;
    assert!(b.node("第 3 条消息").rect.y - top < 20.0);
    b.tab_to("Messages");
    b.key(Key::Home);
    assert!(b.has("第 -5 条消息"));
    b.key(Key::End);
    assert!(b.has("第 13 条消息"));
}

#[test]
fn goal_c65_questionnaire() {
    let mut b = Bench::open("Questionnaire");
    let survey = id("survey");
    let answer = |b: &Bench, i: usize| loog_ui::chat::answer(&b.app.ui, id("survey"), i, &pages::chat::QUESTIONS[i]);
    b.click("Next");
    assert!(b.has("Answer this one first"));
    assert_eq!(b.focused(), "Windows");
    b.key(Key::Char('2'));
    assert_eq!(answer(&b, 0), "macOS");
    assert!(!b.has("Answer this one first"));
    b.click("Next");
    assert_eq!(b.access("Question 2 of 3").value.as_deref(), Some("67%"));
    b.key(Key::Char('1'));
    b.click("耗电");
    assert_eq!(answer(&b, 1), "内存, 耗电");
    b.click("Back");
    assert_eq!(b.access("macOS").checked, Some(true), "going back keeps the answer");
    b.tab_to("Next");
    b.key(Key::Enter);
    b.tab_to("Next");
    b.key(Key::Enter);
    b.write("更省一点");
    assert_eq!(answer(&b, 2), "更省一点");
    b.click("Submit");
    assert!(b.app.ui.flag(part(survey, 3)));
    b.click("Start over");
    assert!(b.has("Question 1 of 3"));
    b.click("Next");
    b.click("Next");
    b.click("Skip");
    assert!(b.app.ui.flag(part(survey, 3)));
    assert_eq!(answer(&b, 2), "", "a skipped question has no answer");
}

#[test]
fn goal_c66_trace() {
    let mut b = Bench::open("Trace");
    assert_eq!(b.access("读取项目文件").value.as_deref(), Some("Done"));
    assert_eq!(b.access("子任务：界面检查").value.as_deref(), Some("Failed"));
    assert_eq!(b.access("修复并重新构建").value.as_deref(), Some("Running"));
    assert_eq!(b.access("提交").value.as_deref(), Some("Waiting"));
    assert!(b.node("子任务：界面检查").rect.x > b.node("运行测试").rect.x);
    b.click("读取项目文件");
    assert!(b.has("crates/ui/src/core.rs"));
    b.tab_to("子任务：界面检查");
    b.key(Key::Enter);
    assert!(b.has("第 3 页有一帧不一致"));
    assert_eq!(b.access("子任务：界面检查").expanded, Some(true));
    assert!(!b.still_for_good(), "the running line shimmers");
    b.app.ui.reduced_motion = true;
    b.app.event(Event::Woken);
    assert!(b.still_for_good());
}


// ---- AI Elements -------------------------------------------------------------

/// The pages of the AI Elements group, from its heading to the next one.
fn elements() -> &'static [pages::Page] {
    let from = pages::ALL.iter().position(|p| p.heading == "AI Elements").expect("the group");
    let to = from + 1 + pages::ALL[from + 1..].iter().position(|p| !p.heading.is_empty()).expect("the next group");
    &pages::ALL[from..to]
}

#[test]
fn ai_elements_all_rest_without_frames() {
    assert_eq!(elements().len(), 21);
    for page in elements() {
        let mut b = Bench::open(page.name);
        assert!(b.still_for_good(), "{} asks for frames at rest", page.name);
    }
}

#[test]
fn ai_chain_of_thought_opens_step_by_step() {
    let mut b = Bench::open("Chain of Thought");
    assert_eq!(b.access("研究了 3 步").expanded, Some(false));
    assert!(!b.has("读了部署日志"));
    b.click("研究了 3 步");
    b.pass(1.0);
    b.click("读了部署日志");
    b.pass(1.0);
    assert!(b.has("优化阶段耗时 3 分 52 秒。"));
    b.click("重放");
    assert!(b.has("正在研究"));
    assert!(!b.still_for_good());
    b.pass(6.0);
    b.pass(1.0);
    assert!(b.has("研究了 3 步"));
    assert!(b.still_for_good());
}

#[test]
fn ai_reasoning_follows_the_stream_until_the_person_chooses() {
    let mut b = Bench::open("Reasoning");
    b.click("重放");
    assert_eq!(b.access("Thinking").expanded, Some(true), "open while thinking");
    b.pass(5.0);
    b.pass(1.0);
    assert_eq!(b.access("Thought").expanded, Some(false), "closed when done");
    b.click("Thought");
    b.pass(1.0);
    b.click("重放");
    b.pass(5.0);
    b.pass(1.0);
    assert_eq!(b.access("Thought").expanded, Some(true), "the person opened it");
    assert!(b.still_for_good());
}

#[test]
fn ai_chat_streams_a_reply_to_what_is_sent() {
    let mut b = Bench::open("Chat");
    b.click("能快多少？");
    assert!(b.has("Stop"), "a reply is arriving");
    assert!(!b.still_for_good());
    b.pass(10.0);
    b.pass(1.0);
    b.pass(1.0);
    assert!(b.has("Send") && !b.has("Stop"));
    assert_eq!(b.text("chat.sent"), "能快多少？");
    assert!(b.still_for_good());
    b.click("Message");
    b.write("第一行");
    b.chord(Key::Enter, Modifiers { shift: true, ..Default::default() });
    b.write("第二行");
    assert_eq!(b.app.ui.text(part(id("chat.prompt"), 0)), "第一行\n第二行", "Shift+Enter adds a line");
    b.key(Key::Enter);
    assert!(b.text("chat.sent").ends_with("第一行\n第二行"), "Enter sends");
    assert_eq!(b.app.ui.text(part(id("chat.prompt"), 0)), "");
}

#[test]
fn ai_checkpoint_drops_the_turns_after_it() {
    let mut b = Bench::open("Checkpoint");
    assert!(b.has("还有 3 轮"));
    let first = b.app.ui.nodes().iter().find(|n| n.name == "Restore here").expect("one").id;
    b.click_id(first);
    b.pass(1.0);
    assert!(b.has("还有 1 轮") && !b.has("检查点 2"));
    b.click("还原示例");
    assert!(b.has("还有 3 轮"));
}

#[test]
fn ai_confirmation_and_tool_wait_for_an_answer() {
    let mut b = Bench::open("Confirmation");
    b.click("Approve");
    assert!(b.has("Running 清理构建目录"));
    b.pass(3.0);
    b.pass(1.0);
    assert!(b.has("Ran 清理构建目录"));
    b.click("再问一次");
    b.click("Deny");
    assert!(b.has("Denied 清理构建目录"));

    let mut b = Bench::open("Tool");
    assert_eq!(b.access("Running pnpm -v failed").value.as_deref(), Some("failed"));
    b.click("Ran node -v");
    b.pass(1.0);
    assert!(b.has("node -v && npm -v"));
    b.click("Approve");
    b.pass(3.0);
    b.pass(1.0);
    assert!(b.has("Ran npm install -g pnpm"));
}

#[test]
fn ai_context_shows_the_numbers_on_hover() {
    let mut b = Bench::open("Context");
    b.hover("Context used 21%");
    b.pass(1.0);
    b.pass(1.0);
    assert!(b.has("Used 42.3K / 200.0K, In 38.2K · out 4.1K"));
    b.click("再聊一轮");
    assert!(b.has("Context used 28%"));
}

#[test]
fn ai_file_tree_opens_files_and_closes_folders() {
    let mut b = Bench::open("File Tree");
    b.click("button.tsx");
    assert_eq!(b.app.ui.text(part(id("tree"), 1)), "components/ui/button.tsx");
    b.click("ui");
    b.pass(1.0);
    assert!(!b.has("button.tsx"), "a closed folder hides what is in it");
    assert_eq!(b.access("ui").expanded, Some(false));
    b.click("ui");
    b.pass(1.0);
    assert!(b.has("button.tsx"));
}

#[test]
fn ai_inline_citation_shows_its_source() {
    let mut b = Bench::open("Inline Citation");
    b.hover("Source: Suspense");
    b.pass(1.0);
    b.pass(1.0);
    assert!(b.has("Source"));
    b.click("Source: Suspense");
    let asked = std::mem::take(&mut b.asked);
    assert!(matches!(&asked[..], [loog_render::desktop::Request::OpenLink(a)] if a.contains("react.dev")));
}

#[test]
fn ai_message_actions_work() {
    let mut b = Bench::open("AI Message");
    b.click("Copy");
    // The code block has a copy button of its own, above this one.
    assert!(b.copied.as_deref().is_some_and(|t| t.contains("DialogContent")));
    b.click("Helpful");
    assert_eq!(b.access("Helpful").checked, Some(true));
    b.click("Not helpful");
    assert_eq!(b.access("Helpful").checked, Some(false), "one rating takes the other back");
    b.click("Regenerate");
    assert_eq!(b.number("msg.version"), 1.0);
    b.click("Edit");
    assert!(b.text("msg.field").starts_with("装一个 Dialog"));
}

#[test]
fn ai_model_selector_picks_from_its_menus() {
    let mut b = Bench::open("Model Selector");
    b.click("Model: Sonnet 5.6");
    b.pass(1.0);
    b.click("Opus 5.6");
    b.pass(1.0);
    b.click("Effort: 中");
    b.pass(1.0);
    b.click("高");
    b.pass(1.0);
    assert!(b.has("用 Opus 5.6，推理强度高"));
}

#[test]
fn ai_plan_task_and_queue_show_progress() {
    let mut b = Bench::open("Plan");
    assert!(b.has("Plan: 2/4 done"));
    assert_eq!(b.access("跑类型检查").value.as_deref(), Some("waiting"));
    b.click("重放");
    b.pass(6.0);
    b.pass(1.0);
    assert!(b.has("Plan: 4/4 done"));
    assert!(b.still_for_good());

    let mut b = Bench::open("Task");
    assert_eq!(b.access("找到了项目文件").expanded, Some(false), "done is closed");
    assert_eq!(b.access("更新页面元数据失败").expanded, Some(true));
    b.click("重放");
    assert!(b.has("正在更新页面元数据"));
    b.pass(5.0);
    b.pass(1.0);
    assert!(b.has("更新了页面元数据"));

    let mut b = Bench::open("Queue");
    assert!(!b.has("存进 cookie，服务端渲染时就是对的。"));
    b.click("记住上次的选择");
    b.pass(1.0);
    assert!(b.has("存进 cookie，服务端渲染时就是对的。"));
}

#[test]
fn ai_prompt_input_sends_text_and_drops_files() {
    let mut b = Bench::open("Prompt Input");
    b.click("Remove 截图.png");
    b.pass(1.0);
    assert!(!b.has("Remove 截图.png"));
    b.click("Attach files");
    let asked = std::mem::take(&mut b.asked);
    assert!(matches!(&asked[..], [loog_render::desktop::Request::OpenFile { tag: pages::ATTACH, .. }]));
    b.click("Message");
    b.write("你好");
    b.key(Key::Enter);
    assert!(b.has("发出：你好（0 个附件）"));
}

#[test]
fn ai_sources_and_stack_trace_lead_somewhere() {
    let mut b = Bench::open("Sources");
    b.click("Used 3 sources");
    b.pass(1.0);
    b.click("Install Astro (opens in the browser)");
    let asked = std::mem::take(&mut b.asked);
    assert!(matches!(&asked[..], [loog_render::desktop::Request::OpenLink(a)] if a.contains("astro.build")));

    let mut b = Bench::open("Stack Trace");
    b.click("失败：TypeError");
    b.pass(1.0);
    assert!(!b.has("at processTicksAndRejections  node:internal/process/task_queues:105:5"), "folded away");
    b.click("at seedUsers  scripts/seed.ts:24:31");
    assert!(b.has("打开 scripts/seed.ts:24:31"));
}

#[test]
fn ai_subagent_terminal_and_test_results_fold() {
    let mut b = Bench::open("Subagent");
    b.click("Ran 调研代理");
    b.pass(1.0);
    assert!(b.has("搜索了缓存配置") && b.has("Haiku 5.5"));

    let mut b = Bench::open("Terminal");
    assert_eq!(b.access("Ran pnpm build").expanded, Some(false));
    b.click("重放");
    assert!(b.has("Running pnpm build"));
    b.pass(1.5);
    b.pass(1.0);
    b.pass(3.0);
    b.pass(1.0);
    assert_eq!(b.access("Ran pnpm build").expanded, Some(true), "it opened with the output and stays so");

    let mut b = Bench::open("Test Results");
    assert_eq!(b.access("payment.test.ts").value.as_deref(), Some("failed"));
    assert_eq!(b.access("payment.test.ts").expanded, Some(true));
    assert_eq!(b.access("cart.test.ts").expanded, Some(false));
    b.click("cart.test.ts");
    b.pass(1.0);
    assert!(b.has("空购物车为零"));
}

#[test]
fn ai_suggestions_scroll_to_what_the_keyboard_is_on() {
    let mut b = Bench::open("Suggestion");
    b.click("写一个测试");
    assert!(b.has("发出：写一个测试"));
    b.tab_to("检查无障碍问题");
    assert!(b.node("检查无障碍问题").rect.w > 20.0, "scrolled into sight");
}

#[test]
fn a_shimmer_draws_frames_only_while_it_sweeps() {
    let mut b = Bench::open("shimmer");
    assert!(!b.still_for_good(), "the looping ones go on");
    b.app.ui.reduced_motion = true;
    b.app.event(Event::Woken);
    assert!(b.still_for_good(), "plain text where motion is reduced");
}

#[test]
fn a_fade_box_scrolls_what_runs_past_it() {
    let mut b = Bench::open("fade-box");
    assert!(b.still_for_good());
    let (row, chip) = (b.node("第 1 行").rect, b.node("设计").rect);
    let (x, y) = b.node("第 1 行").rect.center();
    b.send(Event::Wheel { x, y: y + 60.0, delta: 0.3 });
    assert!(b.node("第 1 行").rect.h < row.h, "gone up out of the box, and cut off there");
    let (x, y) = b.node("市场").rect.center();
    b.send(Event::Wheel { x, y, delta: 1.0 });
    assert!(b.node("设计").rect.w < chip.w, "gone across");
    assert!(b.still_for_good());
}

#[test]
fn a_fade_costs_nothing_at_rest_and_its_boxes_scroll() {
    let mut b = Bench::open("scroll-fade");
    assert!(b.still_for_good());
    b.tab_to("scroll-fade 列表");
    b.key(Key::End);
    b.settle();
    assert_eq!(b.access("scroll-fade 列表").value.as_deref(), Some("312"), "12 rows of 44 and 4, seen 220 at a time");
    assert!(b.still_for_good());
}
