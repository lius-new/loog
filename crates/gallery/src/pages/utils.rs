//! shadcn/ui's two utilities, one page each, with the variations its
//! documentation shows.

use loog_render::{Canvas, Color, Rect};
use loog_ui::chat::{self as ch, Marker};
use loog_ui::display as d;
use loog_ui::effects::{self, Depth, ScrollFade, Shimmer};
use loog_ui::forms::{self, ButtonStyle, Size, Variant};
use loog_ui::kit::{self, SMALL, TEXT};
use loog_ui::{id, part, Ui};

fn at(ui: &Ui, area: Rect, x: f32, y: f32, w: f32, h: f32) -> Rect {
    kit::flip(ui, Rect::new(area.x + x, area.y + y, w, h), area)
}

fn note(c: &mut Canvas<'_>, ui: &Ui, area: Rect, x: f32, y: f32, text: &str) {
    let r = at(ui, area, x, y, 190.0, 18.0);
    kit::label(c, ui, r, SMALL, ui.theme.muted_foreground, text);
}

/// `count` rows in a scrolling box that fades as `fade` says.
fn list(c: &mut Canvas<'_>, ui: &mut Ui, name: &str, r: Rect, count: usize, fade: ScrollFade) {
    let length = count as f32 * 44.0 + 4.0;
    let said = format!("{name} 列表");
    d::scroll_area_faded(c, ui, id(name), r, &said, length, false, fade, |c, ui, x, y| {
        for i in 0..count {
            let row = Rect::new(x + 8.0, y + 6.0 + i as f32 * 44.0, r.w - 22.0, 36.0);
            c.round(row, 8.0, ui.theme.muted);
            kit::label(c, ui, row.inset(10.0), TEXT, ui.theme.foreground, &format!("项目 {}", i + 1));
        }
    });
}

const TAGS: [&str; 12] = ["设计", "工程", "市场", "产品", "研究", "销售", "支持", "运营", "财务", "法务", "人事", "安全"];

/// A row of tags that scrolls sideways.
fn tags(c: &mut Canvas<'_>, ui: &mut Ui, name: &str, r: Rect, fade: ScrollFade) {
    let widths = TAGS.map(|tag| c.text_width(TEXT, tag) + 28.0);
    let length = widths.iter().map(|w| w + 8.0).sum::<f32>() + 8.0;
    let said = format!("{name} 标签");
    d::scroll_area_faded(c, ui, id(name), r, &said, length, true, fade, |c, ui, x, y| {
        let mut from = x + 8.0;
        for (tag, w) in TAGS.iter().zip(widths) {
            // From the leading edge, scrolling included.
            let chip = kit::flip(ui, Rect::new(from, y + 9.0, w, 30.0), r);
            c.round(chip, 8.0, ui.theme.muted);
            kit::centered(c, chip, TEXT, ui.theme.foreground, tag);
            from += w + 8.0;
        }
    });
}

pub fn scroll_fade(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let top = [
        ("scroll-fade", 12, ScrollFade::BOTH),
        ("内容不溢出：不渐隐", 3, ScrollFade::BOTH),
        ("scroll-fade-t", 12, ScrollFade::START),
        ("scroll-fade-b", 12, ScrollFade::END),
    ];
    // Four columns, narrower where the window is.
    let wide = ((area.w - 48.0) / 4.0).min(190.0);
    let step = wide + 16.0;
    for (i, (name, count, fade)) in top.into_iter().enumerate() {
        let x = i as f32 * step;
        note(c, ui, area, x, 0.0, name);
        let r = at(ui, area, x, 22.0, wide, 220.0);
        list(c, ui, name, r, count, fade);
    }
    let sized = [
        ("scroll-fade-4", ScrollFade::deep(16.0)),
        ("scroll-fade-24", ScrollFade::deep(96.0)),
        ("scroll-fade-[25%]", ScrollFade { start: Depth::Share(0.25), end: Depth::Share(0.25), reveal: 96.0 }),
        ("scroll-fade-none", ScrollFade::NONE),
    ];
    for (i, (name, fade)) in sized.into_iter().enumerate() {
        let x = i as f32 * step;
        note(c, ui, area, x, 262.0, name);
        let r = at(ui, area, x, 284.0, wide, 180.0);
        list(c, ui, name, r, 12, fade);
    }
    let across = [
        ("scroll-fade-x", 0.0, step + wide, ScrollFade::BOTH),
        ("scroll-fade-s", 2.0 * step, wide, ScrollFade::START),
        ("scroll-fade-e", 3.0 * step, wide, ScrollFade::END),
    ];
    for (name, x, w, fade) in across {
        note(c, ui, area, x, 484.0, name);
        let r = at(ui, area, x, 506.0, w, 56.0);
        tags(c, ui, name, r, fade);
    }
}

const LONG: &str = "crates/ui/src/components/a_very_long_file_name_that_does_not_fit.rs";

/// What does not fit its box fades at the edge it runs past.
pub fn fade_box(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let t = ui.theme;
    note(c, ui, area, 0.0, 0.0, "文字：fade_text");
    for (i, wide) in [120.0, 200.0, 300.0, 560.0].into_iter().enumerate() {
        let r = at(ui, area, 0.0, 22.0 + i as f32 * 26.0, wide, 22.0);
        d::fade_text(c, ui, part(id("fade-text"), i), r, TEXT, t.foreground, LONG);
    }
    note(c, ui, area, 0.0, 140.0, "横向溢出：滚轮滚动");
    let widths = TAGS.map(|tag| c.text_width(TEXT, tag) + 28.0);
    let length = widths.iter().map(|w| w + 8.0).sum::<f32>() - 8.0;
    let r = at(ui, area, 0.0, 162.0, 320.0, 32.0);
    d::fade_box(c, ui, id("fade-across"), r, d::FadeBox::new(length, r.h), |c, ui, inner| {
        let mut from = inner.x;
        for (i, (tag, w)) in TAGS.iter().zip(widths).enumerate() {
            let chip = kit::flip(ui, Rect::new(from, inner.y + 1.0, w, 30.0), inner);
            let look = kit::hot(ui, part(id("fade-chip"), i), tag, chip);
            c.round(chip, 8.0, t.muted.mix(t.border, look.glow));
            kit::centered(c, chip, TEXT, t.foreground, tag);
            kit::ring(c, ui, chip, 8.0, look.ring);
            from += w + 8.0;
        }
    });
    note(c, ui, area, 0.0, 214.0, "纵向溢出：滚轮滚动");
    let r = at(ui, area, 0.0, 236.0, 200.0, 160.0);
    d::fade_box(c, ui, id("fade-down"), r, d::FadeBox::new(r.w, 12.0 * 30.0), |c, ui, inner| {
        for i in 0..12 {
            let row = Rect::new(inner.x, inner.y + i as f32 * 30.0, r.w, 30.0);
            let name = format!("第 {} 行", i + 1);
            let look = kit::hot(ui, part(id("fade-row"), i), &name, row);
            c.round(row, 6.0, t.muted.fade(look.glow));
            kit::label(c, ui, row.inset(8.0), TEXT, t.foreground, &name);
            kit::ring(c, ui, row, 6.0, look.ring);
        }
    });
    note(c, ui, area, 240.0, 214.0, "两个方向，不滚动：still()");
    let r = at(ui, area, 240.0, 236.0, 240.0, 120.0);
    d::fade_box(c, ui, id("fade-both"), r, d::FadeBox::new(420.0, 8.0 * 22.0).still(), |c, _, inner| {
        for i in 0..8 {
            c.text(inner.x, inner.y + i as f32 * 22.0, TEXT, t.foreground, LONG);
        }
    });
}

pub fn shimmer(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let t = ui.theme;
    let base = Shimmer::default();
    let text = "正在生成回复…";
    let rows = [
        ("shimmer", Some(base)),
        ("文字用前景色", Some(base)),
        ("shimmer-color-blue-500/60", Some(Shimmer { color: Some(Color::rgba(0x3b82f6, 153)), ..base })),
        ("shimmer-color-[#378ADD]", Some(Shimmer { color: Some(Color::rgb(0x378add)), ..base })),
        ("shimmer-duration-1000", Some(Shimmer { seconds: 1.0, ..base })),
        ("shimmer-angle-45", Some(Shimmer { angle: 45.0, ..base })),
        ("shimmer-spread-4", Some(Shimmer { spread: Some(16.0), ..base })),
        ("shimmer-spread-24", Some(Shimmer { spread: Some(96.0), ..base })),
        ("shimmer-reverse", Some(Shimmer { reverse: true, ..base })),
        ("shimmer-none", None),
    ];
    for (i, (name, how)) in rows.into_iter().enumerate() {
        let (x, y) = ((i % 2) as f32 * 340.0, (i / 2) as f32 * 62.0);
        note(c, ui, area, x, y, name);
        let line = at(ui, area, x, y + 22.0, 300.0, 22.0);
        let ink = if i == 1 { t.foreground } else { t.muted_foreground };
        match how {
            Some(how) => effects::label(c, ui, part(id("shimmer.row"), i), line, TEXT, ink, text, how),
            None => kit::label(c, ui, line, TEXT, ink, text),
        }
    }

    note(c, ui, area, 0.0, 324.0, "shimmer-once：只扫一次");
    let replay = id("shimmer.replay");
    let style = ButtonStyle { variant: Variant::Outline, size: Size::Sm, ..Default::default() };
    if forms::button(c, ui, replay, at(ui, area, 340.0, 340.0, 72.0, 30.0), "重播", style) {
        let times = ui.number(part(replay, 1));
        ui.set_number(part(replay, 1), times + 1.0);
    }
    // A new id each time, so the sweep starts again.
    let once = part(id("shimmer.once"), ui.number(part(replay, 1)) as usize);
    let line = at(ui, area, 0.0, 344.0, 300.0, 22.0);
    let how = Shimmer { seconds: 1.1, once: true, ..base };
    effects::label(c, ui, once, line, TEXT, t.muted_foreground, "回复已生成。", how);

    note(c, ui, area, 0.0, 400.0, "和 Marker 一起用");
    for (i, text) in ["正在思考…", "正在读取 4 个文件"].into_iter().enumerate() {
        let r = at(ui, area, 0.0, 424.0 + i as f32 * 30.0, 300.0, 24.0);
        ch::marker(c, ui, part(id("shimmer.marker"), i), r, text, Marker::Inline, None, true, false);
    }
}
