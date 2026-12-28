//! Every icon the components use, and one an application brings itself.

use loog_render::{Canvas, Rect, Role, Svg};
use loog_ui::icons::{self, Icon};
use loog_ui::kit::{self, SMALL, TEXT};
use loog_ui::{id, part, Behaviour, Node, Ui};
use std::sync::OnceLock;

pub const NAME: &str = "图标";

/// Stands for a file of the application's own: a filled shape on a faint disc.
const OWN: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor">
  <circle cx="12" cy="12" r="11" fill-opacity="0.2"/>
  <path d="M12 5l2 4.3 4.7.6-3.4 3.3.9 4.7-4.2-2.3-4.2 2.3.9-4.7-3.4-3.3 4.7-.6z"/>
</svg>"#;

fn own() -> &'static Svg {
    static PARSED: OnceLock<Svg> = OnceLock::new();
    PARSED.get_or_init(|| Svg::parse(OWN).expect("the sample"))
}

/// Says what is drawn at `r`, to a screen reader.
fn named(ui: &mut Ui, n: usize, name: &str, r: Rect) {
    ui.add(Node::new(part(id("icons"), n), Role::Text, name, r, Behaviour::Still));
}

pub fn page(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let t = ui.theme;
    let spot = |ui: &Ui, x: f32, y: f32, w: f32, h: f32| kit::flip(ui, Rect::new(area.x + x, area.y + y, w, h), area);

    // One at the sizes it is likely to be drawn.
    let mut x = 0.0;
    for (i, size) in [12.0, 14.0, 16.0, 24.0, 32.0, 48.0].into_iter().enumerate() {
        let r = spot(ui, x, (48.0 - size) * 0.5, size, size);
        c.svg(r, icons::svg(Icon::Sparkle), t.foreground);
        named(ui, i, &format!("sparkles {size:.0}"), r);
        x += size + 20.0;
    }
    let r = spot(ui, x + 24.0, 0.0, 48.0, 48.0);
    c.svg(r, own(), t.foreground);
    named(ui, 10, "自带的 SVG", r);
    let words = spot(ui, x + 84.0, 14.0, 200.0, 20.0);
    kit::label(c, ui, words, TEXT, t.muted_foreground, "应用自带的 SVG");

    let across = ((area.w / 120.0) as usize).max(1);
    let wide = area.w / across as f32;
    for (i, &icon) in Icon::ALL.iter().enumerate() {
        let (col, row) = ((i % across) as f32, (i / across) as f32);
        let cell = spot(ui, col * wide, 66.0 + row * 66.0, wide, 62.0);
        c.outline(cell.inset(3.0), t.radius, 1.0, t.background, t.border);
        let (cx, _) = cell.center();
        icons::draw(c, icon, cx, cell.y + 23.0, 24.0, t.foreground);
        kit::centered(c, Rect::new(cell.x + 5.0, cell.y + 38.0, cell.w - 10.0, 18.0), SMALL, t.muted_foreground, icon.name());
        named(ui, 100 + i, icon.name(), cell);
    }
}
