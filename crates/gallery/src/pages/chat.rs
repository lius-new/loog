use loog_render::{Canvas, Rect};
use loog_ui::chat::{self as ch, Ask, Attachment, Bubble, Code, Line, Marker, Message, Question, State, Step, Tone};
use loog_ui::forms::{self, ButtonStyle, Size, Variant};
use loog_ui::icons::Icon;
use loog_ui::kit::{self, SMALL};
use loog_ui::{id, part, Ui};

fn at(ui: &Ui, area: Rect, x: f32, y: f32, w: f32, h: f32) -> Rect {
    kit::flip(ui, Rect::new(area.x + x, area.y + y, w, h), area)
}

fn note(c: &mut Canvas<'_>, ui: &Ui, area: Rect, y: f32, text: &str) {
    let r = Rect::new(area.x, area.y + y, area.w, 18.0);
    kit::label(c, ui, r, SMALL, ui.theme.muted_foreground, text);
}

fn small(c: &mut Canvas<'_>, ui: &mut Ui, key: &str, r: Rect) -> bool {
    let style = ButtonStyle { size: Size::Sm, variant: Variant::Outline, ..Default::default() };
    forms::button(c, ui, id(key), r, key, style)
}

pub fn attachment(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let photo = super::display::picture(2);
    let base = Attachment { name: "", image: None, state: State::Done, size: Size::Md, vertical: false };
    let files = [
        Attachment { name: "报告.pdf", state: State::Idle, ..base },
        Attachment { name: "数据.csv", state: State::Uploading(62), ..base },
        Attachment { name: "录音.mp3", state: State::Processing, ..base },
        Attachment { name: "损坏.zip", state: State::Error, ..base },
        Attachment { name: "风景.png", image: Some(&photo), ..base },
        Attachment { name: "小号.txt", size: Size::Sm, ..base },
        Attachment { name: "超小.txt", size: Size::Xs, ..base },
        Attachment { name: "纵向.png", image: Some(&photo), vertical: true, ..base },
    ];
    for (i, file) in files.into_iter().enumerate() {
        let item = part(id("files"), i);
        // Removed ones stay away until restored.
        if ui.flag(part(item, 50)) {
            continue;
        }
        let (w, h) = ch::attachment_size(file);
        let r = at(ui, area, (i % 3) as f32 * 260.0, (i / 3) as f32 * 80.0, w, h);
        let (opened, removed) = ch::attachment(c, ui, item, r.x, r.y, file);
        if opened {
            ui.set_text(id("files.last"), &format!("打开 {}", file.name));
            c.animate();
        }
        if removed {
            ui.set_flag(part(item, 50), true);
            ui.set_text(id("files.last"), &format!("移除了 {}", file.name));
            c.animate();
        }
    }
    let text = ui.text(id("files.last")).to_string();
    note(c, ui, area, 320.0, &text);
    let r = at(ui, area, 0.0, 346.0, 100.0, 30.0);
    if small(c, ui, "全部恢复", r) {
        (0..8).for_each(|i| ui.set_flag(part(part(id("files"), i), 50), false));
        c.animate();
    }
}

pub fn bubble(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let base = Bubble { text: "", tone: Tone::Default, mine: false, reactions: &[], clamp: 0 };
    let tones = [
        ("默认样式的气泡", Tone::Default, true),
        ("次要样式的气泡", Tone::Secondary, false),
        ("弱化样式的气泡", Tone::Muted, false),
        ("着色样式的气泡", Tone::Tinted, true),
        ("描边样式的气泡", Tone::Outline, false),
        ("幽灵样式的气泡", Tone::Ghost, false),
        ("危险样式的气泡", Tone::Destructive, true),
    ];
    let mut y = 0.0;
    for (i, (text, tone, mine)) in tones.into_iter().enumerate() {
        let lane = at(ui, area, 0.0, y, 360.0, 100.0);
        y += ch::bubble(c, ui, part(id("tones"), i), lane, Bubble { text, tone, mine, ..base }) + 8.0;
    }
    let long = "这是一段比较长的消息，用来演示只显示前两行，按下“显示更多”之后再展开全部内容，再按一次又会收起来。收起时不占多余的高度，下面的消息随之上移。";
    let lane = at(ui, area, 400.0, 0.0, 340.0, 200.0);
    let used = ch::bubble(c, ui, id("long"), lane, Bubble { text: long, tone: Tone::Secondary, clamp: 2, ..base });
    let lane = at(ui, area, 400.0, used + 16.0, 340.0, 100.0);
    let reactions: &[(&str, u32)] = &[("👍", 2), ("🎉", 1)];
    let used2 = ch::bubble(c, ui, id("react"), lane, Bubble { text: "发布成功了！", tone: Tone::Secondary, reactions, ..base });
    let lane = at(ui, area, 400.0, used + used2 + 32.0, 340.0, 100.0);
    let first = ch::bubble(c, ui, part(id("group"), 0), lane, Bubble { text: "同一个人连续发", tone: Tone::Muted, ..base });
    let lane = at(ui, area, 400.0, used + used2 + 36.0 + first, 340.0, 100.0);
    ch::bubble(c, ui, part(id("group"), 1), lane, Bubble { text: "两条靠在一起", tone: Tone::Muted, ..base });
}

pub const SAMPLE: &str = "fn main() {\n    let answer = 42;\n    println!(\"{answer}\");\n}";

const LONG: &str = "use std::time::Duration;\n\n/// Waits longer each time, up to a limit that keeps the retry loop from stalling the whole interface.\npub fn backoff(attempt: u32) -> Duration {\n    let millis = 50u64.saturating_mul(1 << attempt.min(8));\n    Duration::from_millis(millis.min(5_000))\n}\n\n#[test]\nfn grows() {\n    assert!(backoff(2) > backoff(1));\n}";

pub fn code_block(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let base = Code { title: "", source: "", first_line: 1, highlight: &[], diff: false, most: 0 };
    let r = at(ui, area, 0.0, 0.0, 380.0, 0.0);
    let used = ch::code_block(c, ui, id("code.main"), r, Code { title: "main.rs", source: SAMPLE, highlight: &[2], ..base });
    let diff = " fn price() -> u32 {\n-    100\n+    120\n }";
    let r = at(ui, area, 0.0, used + 14.0, 380.0, 0.0);
    let o = Code { title: "price.rs 差异", source: diff, first_line: 0, diff: true, ..base };
    ch::code_block(c, ui, id("code.diff"), r, o);
    let r = at(ui, area, 400.0, 0.0, 420.0, 0.0);
    let o = Code { title: "backoff.rs", source: LONG, first_line: 20, most: 6, ..base };
    ch::code_block(c, ui, id("code.long"), r, o);
}

pub fn marker(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let r = at(ui, area, 0.0, 0.0, 420.0, 24.0);
    ch::marker(c, ui, id("mark.check"), r, "已浏览 4 个文件", Marker::Inline, Some(Icon::Check), false, false);
    let r = at(ui, area, 0.0, 34.0, 420.0, 24.0);
    ch::marker(c, ui, id("mark.busy"), r, "正在运行测试", Marker::Inline, None, true, false);
    let r = at(ui, area, 0.0, 68.0, 420.0, 24.0);
    ch::marker(c, ui, id("mark.day"), r, "今天", Marker::Separator, None, false, false);
    let r = at(ui, area, 0.0, 102.0, 420.0, 30.0);
    ch::marker(c, ui, id("mark.row"), r, "对话已被整理", Marker::Bordered, Some(Icon::Info), false, false);
    let r = at(ui, area, 0.0, 144.0, 420.0, 28.0);
    if ch::marker(c, ui, id("mark.press"), r, "查看改动", Marker::Inline, Some(Icon::File), false, true) {
        ui.set_number(id("mark.count"), ui.number(id("mark.count")) + 1.0);
        c.animate();
    }
    let text = format!("查看了 {} 次", ui.number(id("mark.count")));
    note(c, ui, area, 186.0, &text);
}

pub fn message(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    const ACTIONS: &[(&str, Icon)] = &[("复制消息", Icon::Copy), ("赞同", Icon::Check)];
    let base = Message { who: "小组助手", when: "10:24", text: "", mine: false, head: true, actions: &[], status: "" };
    let list = [
        Message { text: "构建已经通过。", ..base },
        Message { text: "要我把结果发给大家吗？", head: false, actions: ACTIONS, ..base },
        Message { who: "我", when: "10:25", text: "好的，发吧。", mine: true, status: "已读", ..base },
    ];
    let mut y = 0.0;
    for (i, message) in list.into_iter().enumerate() {
        let lane = at(ui, area, 0.0, y, 440.0, 200.0);
        let (used, pressed) = ch::message(c, ui, part(id("thread"), i), lane, message);
        y += used;
        if let Some(n) = pressed {
            if n == 0 {
                c.set_clipboard(message.text);
            }
            ui.set_text(id("thread.last"), ACTIONS[n].0);
            c.animate();
        }
    }
    let text = format!("按了：{}", ui.text(id("thread.last")));
    note(c, ui, area, y + 8.0, &text);
}

pub fn message_scroller(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let scroller = id("log");
    // How many have arrived at each end.
    let older = ui.number(id("log.older")) as i32;
    let newer = ui.number(id("log.newer")) as i32;
    let messages: Vec<(i32, bool, String)> =
        (-older..12 + newer).map(|i| (i, i.rem_euclid(3) == 0, format!("第 {i} 条消息"))).collect();
    let r = at(ui, area, 0.0, 0.0, 420.0, 360.0);
    ch::message_scroller(c, ui, scroller, r, &messages);
    if small(c, ui, "收到新消息", at(ui, area, 440.0, 0.0, 130.0, 30.0)) {
        ui.set_number(id("log.newer"), newer as f32 + 1.0);
        c.animate();
    }
    if small(c, ui, "加载更早消息", at(ui, area, 440.0, 40.0, 130.0, 30.0)) {
        ui.set_number(id("log.older"), older as f32 + 5.0);
        c.animate();
    }
    if small(c, ui, "跳到第 3 条", at(ui, area, 440.0, 80.0, 130.0, 30.0)) {
        ch::scroll_to_message(ui, scroller, 3);
        c.animate();
    }
}

pub const QUESTIONS: &[Question] = &[
    Question { title: "你用哪个系统？", ask: Ask::One(&["Windows", "macOS", "Linux"]), optional: false },
    Question { title: "关心哪些方面？", ask: Ask::Many(&["内存", "处理器", "显卡", "耗电"]), optional: false },
    Question { title: "还有什么建议？", ask: Ask::Text, optional: true },
];

pub fn questionnaire(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let r = at(ui, area, 0.0, 0.0, 420.0, 320.0);
    ch::questionnaire(c, ui, id("survey"), r, QUESTIONS);
}

pub fn trace(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    const LINES: &[Line] = &[
        Line { title: "读取项目文件", detail: "0.4 秒", state: Step::Done, more: &["crates/render/src/lib.rs", "crates/ui/src/core.rs"], depth: 0 },
        Line { title: "运行测试", detail: "12 秒", state: Step::Done, more: &[], depth: 0 },
        Line { title: "子任务：界面检查", detail: "3 秒", state: Step::Failed, more: &["第 3 页有一帧不一致"], depth: 1 },
        Line { title: "修复并重新构建", detail: "进行中", state: Step::Running, more: &[], depth: 0 },
        Line { title: "提交", detail: "", state: Step::Pending, more: &[], depth: 0 },
    ];
    let r = at(ui, area, 0.0, 0.0, 440.0, 0.0);
    ch::trace(c, ui, id("run"), r, LINES);
}
