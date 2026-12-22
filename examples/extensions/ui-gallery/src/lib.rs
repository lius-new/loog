//! A panel that uses the node tree's larger parts: style roles, buttons and a text input, a
//! windowed list of ten thousand rows that the input filters, a scroll area and a canvas.
//!
//! What it shows:
//! - `loog:ui/style`: text weight and theme color roles, so the panel follows the theme with no
//!   message to the extension.
//! - `ui-event`: clicks and typed text arrive as messages to the node that owns them.
//! - `loog:ui/rows`: the extension makes only the rows the host reports as visible. The host
//!   owns scrolling, the scrollbar and the selection highlight.
//! - `loog:ui/scroll`: the extension says how tall its content is and is not called while the
//!   person scrolls.
//! - `loog:ui/canvas`: the extension owns every pixel. It also owns what widgets give for free
//!   (text selection, accessibility, redrawing on a theme change), so prefer the node tree.
//! - `loog:ui/tree`: nodes are placed against a public target; here the application-wide
//!   overlay layer.

wit_bindgen::generate!({
    path: "../../../wit/loog-extension",
    world: "extension-workspace",
    generate_all,
});

use exports::loog::extension::guest::Guest;
use loog::extension::host;
use loog::extension::types::{
    HostError, Inbound, RoundStatus, UiDescription, UiEventPayload, UiKind, UiParent,
};
use loog::ui::canvas::{self, Event as CanvasEvent, Phase};
use loog::ui::controls::{self, ButtonRole, CheckState, Control, Role};
use loog::ui::rows::{self, Event as RowsEvent};
use loog::ui::style::{self, Color, ColorRole, Colors, Justify, Layout, Style, TextStyle, Weight};
use loog::ui::tree::{self, Placement, Relation, Target};
use std::cell::RefCell;
use std::collections::BTreeMap;

const WIDTH: f32 = 336.0;
const ROWS: u32 = 10_000;
const ROW_HEIGHT: f32 = 24.0;
const CANVAS_W: u32 = 336;
const CANVAS_H: u32 = 120;
/// The most points a drawing keeps.
const MAX_POINTS: usize = 4000;

#[derive(Default)]
struct Gallery {
    root: Option<u64>,
    status: Option<u64>,
    list: Option<u64>,
    canvas: Option<u64>,
    close: Option<u64>,
    clear: Option<u64>,
    filter: Option<u64>,
    /// The checkbox and the progress bar it fills.
    check: Option<(u64, u64)>,
    checked: bool,
    /// The row nodes that exist, by row index.
    row_nodes: BTreeMap<u32, u64>,
    /// What the list shows: the numbers that contain the typed text.
    matches: Vec<u32>,
    /// The rows the host last reported as visible.
    visible: (u32, u32),
    /// Where the person has drawn.
    points: Vec<(u32, u32)>,
    drawing: bool,
}

thread_local! {
    static GALLERY: RefCell<Gallery> = RefCell::new(Gallery::default());
}

struct Extension;

fn describe(id: &str, kind: UiKind, text: Option<&str>, width: f32, height: f32) -> UiDescription {
    UiDescription {
        id: id.into(),
        kind,
        text: text.map(str::to_owned),
        icon: None,
        foreground: None,
        background: None,
        width: Some(width),
        height: Some(height),
        padding: 0.0,
        gap: 0.0,
        visible: true,
        label: None,
    }
}

fn create(parent: UiParent, description: UiDescription) -> u64 {
    host::ui_create(&parent, &description).expect("the host accepts the node")
}

fn set_status(text: &str) {
    if let Some(node) = GALLERY.with(|g| g.borrow().status) {
        let mut description = describe("status", UiKind::Text, Some(text), WIDTH, 20.0);
        description.label = Some(text.into());
        host::ui_update(node, &description).ok();
    }
}

/// The layout of a row of buttons or of a header.
fn spread(node: u64) {
    style::set(
        node,
        Some(Style {
            layout: Layout {
                grow: None,
                shrink: None,
                align_self: None,
                align_items: None,
                justify: Some(Justify::SpaceBetween),
                wrap: None,
            },
            text: TextStyle {
                family: None,
                size: None,
                weight: None,
                wrap: None,
            },
            colors: Colors {
                foreground: None,
                background: None,
            },
        }),
    )
    .ok();
}

fn paint(
    node: u64,
    weight: Option<Weight>,
    foreground: Option<ColorRole>,
    background: Option<ColorRole>,
) {
    style::set(
        node,
        Some(Style {
            layout: Layout {
                grow: None,
                shrink: None,
                align_self: None,
                align_items: None,
                justify: None,
                wrap: None,
            },
            text: TextStyle {
                family: None,
                size: None,
                weight,
                wrap: None,
            },
            colors: Colors {
                foreground: foreground.map(Color::Role),
                background: background.map(Color::Role),
            },
        }),
    )
    .ok();
}

fn button(parent: u64, id: &str, label: &str, width: f32) -> u64 {
    let node = create(
        UiParent::Node(parent),
        describe(id, UiKind::Button, Some(label), width, 24.0),
    );
    paint(node, None, None, Some(ColorRole::Surface));
    node
}

/// Draw `node` as one of the application's own controls.
fn control(node: u64, role: Role) {
    controls::set(
        node,
        Some(Control {
            role,
            enabled: true,
        }),
    )
    .ok();
}

/// The checkbox and what it stands for: the extension holds the state.
fn show_checked() {
    let (nodes, checked) = GALLERY.with(|g| {
        let g = g.borrow();
        (g.check, g.checked)
    });
    let Some((check, progress)) = nodes else {
        return;
    };
    let state = if checked {
        CheckState::On
    } else {
        CheckState::Off
    };
    control(check, Role::Checkbox(state));
    control(progress, Role::Progress(if checked { 1.0 } else { 0.25 }));
}

/// Everything the panel is made of.
fn open() {
    if GALLERY.with(|g| g.borrow().root.is_some()) {
        return;
    }
    let mut root_description = describe("gallery", UiKind::Column, None, WIDTH + 24.0, 572.0);
    root_description.padding = 12.0;
    root_description.gap = 8.0;
    let root = create(UiParent::Mount("ui.detached".into()), root_description);
    // Colors by role: the theme decides the values.
    paint(root, None, None, Some(ColorRole::Panel));
    tree::place(
        root,
        &Placement {
            target: Target::PublicId("window.overlays".into()),
            relation: Relation::Append,
            order: 0,
        },
    )
    .ok();

    let header = create(
        UiParent::Node(root),
        describe("header", UiKind::Row, None, WIDTH, 24.0),
    );
    spread(header);
    let title = create(
        UiParent::Node(header),
        describe("title", UiKind::Text, Some("UI gallery"), 200.0, 24.0),
    );
    paint(title, Some(Weight::Bold), Some(ColorRole::Accent), None);
    let close = button(header, "close", "Close", 64.0);

    let filter = create(
        UiParent::Node(root),
        describe("filter", UiKind::TextInput, Some(""), WIDTH, 28.0),
    );
    let status = create(
        UiParent::Node(root),
        describe(
            "status",
            UiKind::Text,
            Some("Type digits to filter 10,000 rows"),
            WIDTH,
            20.0,
        ),
    );
    paint(status, None, Some(ColorRole::MutedForeground), None);

    // The application's controls: a checkbox, a progress bar and a badge.
    let row = create(
        UiParent::Node(root),
        describe("controls", UiKind::Row, None, WIDTH, 24.0),
    );
    spread(row);
    let mut named = describe("check", UiKind::Block, None, 22.0, 22.0);
    named.label = Some("Done".into());
    let check = create(UiParent::Node(row), named);
    let progress = create(
        UiParent::Node(row),
        describe("progress", UiKind::Block, None, 160.0, 4.0),
    );
    let badge = create(
        UiParent::Node(row),
        describe("badge", UiKind::Block, Some("example"), 64.0, 18.0),
    );
    control(badge, Role::Badge);

    // A scroll area: twelve lines of content, 64 pixels of view.
    let scroll = create(
        UiParent::Node(root),
        describe("scroll", UiKind::Column, None, WIDTH, 64.0),
    );
    for line in 0..12 {
        create(
            UiParent::Node(scroll),
            describe(
                &format!("line-{line}"),
                UiKind::Text,
                Some(&format!("Scrolling line {line}")),
                WIDTH,
                20.0,
            ),
        );
    }
    loog::ui::scroll::configure(
        scroll,
        Some(loog::ui::scroll::Spec {
            content_height: 240.0,
        }),
    )
    .ok();

    // A windowed list: ten thousand rows, only the visible ones exist.
    let list = create(
        UiParent::Node(root),
        describe("list", UiKind::Column, None, WIDTH, 144.0),
    );

    // A canvas: 336 by 120 pixels the extension draws itself.
    let surface = create(
        UiParent::Node(root),
        describe("canvas", UiKind::Block, None, WIDTH, CANVAS_H as f32),
    );
    canvas::configure(
        surface,
        Some(canvas::Spec {
            width: CANVAS_W,
            height: CANVAS_H,
        }),
    )
    .ok();
    let clear = button(root, "clear", "Clear drawing", 120.0);
    control(clear, Role::Button(ButtonRole::Secondary));

    GALLERY.with(|g| {
        let mut g = g.borrow_mut();
        g.root = Some(root);
        g.status = Some(status);
        g.list = Some(list);
        g.canvas = Some(surface);
        g.close = Some(close);
        g.clear = Some(clear);
        g.filter = Some(filter);
        g.check = Some((check, progress));
    });
    show_checked();
    filter_rows("");
    draw();
}

fn close() {
    let root = GALLERY.with(|g| {
        // Every node goes with the root; the handles are forgotten with it.
        std::mem::take(&mut *g.borrow_mut()).root
    });
    if let Some(root) = root {
        host::ui_remove(root).ok();
    }
}

/// Show the numbers that contain `text`.
fn filter_rows(text: &str) {
    let matches: Vec<u32> = (0..ROWS).filter(|n| n.to_string().contains(text)).collect();
    let count = matches.len() as u32;
    let Some(list) = GALLERY.with(|g| {
        let mut g = g.borrow_mut();
        g.matches = matches;
        g.list
    }) else {
        return;
    };
    rows::configure(
        list,
        Some(rows::Spec {
            count,
            row_height: ROW_HEIGHT,
            selected: None,
        }),
    )
    .ok();
    // The nodes stand for other numbers now: drop them and make the visible ones again.
    let old: Vec<u64> = GALLERY.with(|g| {
        std::mem::take(&mut g.borrow_mut().row_nodes)
            .into_values()
            .collect()
    });
    for node in old {
        host::ui_remove(node).ok();
    }
    let (first, last) = GALLERY.with(|g| g.borrow().visible);
    show_rows(first, last);
    set_status(&format!("{count} of {ROWS} rows"));
}

/// Premultiplied BGRA: a gradient, and the points the person drew.
fn draw() {
    let Some(node) = GALLERY.with(|g| g.borrow().canvas) else {
        return;
    };
    let mut pixels = Vec::with_capacity((CANVAS_W * CANVAS_H * 4) as usize);
    for y in 0..CANVAS_H {
        for x in 0..CANVAS_W {
            let blue = (x * 255 / CANVAS_W) as u8;
            let green = (y * 255 / CANVAS_H) as u8;
            pixels.extend_from_slice(&[blue, green, 90, 255]);
        }
    }
    GALLERY.with(|g| {
        for &(x, y) in &g.borrow().points {
            for dy in y.saturating_sub(2)..=(y + 2).min(CANVAS_H - 1) {
                for dx in x.saturating_sub(2)..=(x + 2).min(CANVAS_W - 1) {
                    let at = ((dy * CANVAS_W + dx) * 4) as usize;
                    pixels[at..at + 4].copy_from_slice(&[255, 255, 255, 255]);
                }
            }
        }
    });
    canvas::present(node, &pixels).ok();
}

/// Record the pointer: a drag draws a line, point by point.
fn pointer(x: f32, y: f32) {
    let to = (
        (x.max(0.0) as u32).min(CANVAS_W - 1),
        (y.max(0.0) as u32).min(CANVAS_H - 1),
    );
    GALLERY.with(|g| {
        let mut g = g.borrow_mut();
        // Fill the gap from the last point, so a fast drag stays a line.
        if let Some(&from) = g.points.last().filter(|_| g.drawing) {
            let steps = from.0.abs_diff(to.0).max(from.1.abs_diff(to.1)).max(1);
            for step in 1..steps {
                let mix = |a: u32, b: u32| {
                    (a as i64 + (b as i64 - a as i64) * step as i64 / steps as i64) as u32
                };
                g.points.push((mix(from.0, to.0), mix(from.1, to.1)));
            }
        }
        g.points.push(to);
        g.drawing = true;
        let extra = g.points.len().saturating_sub(MAX_POINTS);
        g.points.drain(..extra);
    });
    draw();
    set_status(&format!("Drawing at {}, {}", to.0, to.1));
}

/// Make the rows `first..last` and drop the rest.
fn show_rows(first: u32, last: u32) {
    let Some(list) = GALLERY.with(|g| g.borrow().list) else {
        return;
    };
    let count = GALLERY.with(|g| {
        let mut g = g.borrow_mut();
        g.visible = (first, last);
        g.matches.len() as u32
    });
    let last = last.min(count);
    let stale: Vec<(u32, u64)> = GALLERY.with(|g| {
        g.borrow()
            .row_nodes
            .iter()
            .filter(|(index, _)| **index < first || **index >= last)
            .map(|(index, node)| (*index, *node))
            .collect()
    });
    for (index, node) in stale {
        host::ui_remove(node).ok();
        GALLERY.with(|g| g.borrow_mut().row_nodes.remove(&index));
    }
    for index in first..last {
        if GALLERY.with(|g| g.borrow().row_nodes.contains_key(&index)) {
            continue;
        }
        let number = GALLERY.with(|g| g.borrow().matches[index as usize]);
        let node = create(
            UiParent::Node(list),
            describe(
                &format!("row-{index}"),
                UiKind::Text,
                Some(&format!("Row {number}")),
                WIDTH,
                ROW_HEIGHT,
            ),
        );
        rows::row(node, Some(index)).ok();
        GALLERY.with(|g| g.borrow_mut().row_nodes.insert(index, node));
    }
}

/// The number a row of the list stands for.
fn number(index: u32) -> u32 {
    GALLERY.with(|g| {
        g.borrow()
            .matches
            .get(index as usize)
            .copied()
            .unwrap_or(index)
    })
}

impl Guest for Extension {
    fn dispatch(batch: Vec<Inbound>) -> Result<RoundStatus, HostError> {
        for message in batch {
            match message {
                Inbound::RunCommand(context) => match context.command.as_str() {
                    "example.ui-gallery.open" => open(),
                    other => host::log(1, &format!("unknown command {other}")),
                },
                Inbound::UiEvent(event) => match event.payload {
                    UiEventPayload::Click => {
                        let (close_button, clear) = GALLERY.with(|g| {
                            let g = g.borrow();
                            (g.close, g.clear)
                        });
                        if Some(event.node) == close_button {
                            close();
                        } else if GALLERY
                            .with(|g| g.borrow().check.is_some_and(|(n, _)| n == event.node))
                        {
                            GALLERY.with(|g| {
                                let mut g = g.borrow_mut();
                                g.checked = !g.checked;
                            });
                            show_checked();
                        } else if Some(event.node) == clear {
                            GALLERY.with(|g| g.borrow_mut().points.clear());
                            draw();
                            set_status("Drawing cleared");
                        }
                    }
                    UiEventPayload::Input(text)
                        if Some(event.node) == GALLERY.with(|g| g.borrow().filter) =>
                    {
                        filter_rows(text.trim());
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        for event in rows::poll() {
            match event {
                RowsEvent::Range(range) => show_rows(range.first, range.last),
                RowsEvent::Selected(at) => {
                    set_status(&format!("Selected row {}", number(at.index)))
                }
                RowsEvent::Activated(at) => set_status(&format!("Opened row {}", number(at.index))),
            }
        }
        for event in canvas::poll() {
            if let CanvasEvent::Pointer(event) = event {
                match event.phase {
                    Phase::Down => pointer(event.x, event.y),
                    Phase::Move if GALLERY.with(|g| g.borrow().drawing) => {
                        pointer(event.x, event.y)
                    }
                    Phase::Up => GALLERY.with(|g| g.borrow_mut().drawing = false),
                    _ => {}
                }
            }
        }
        Ok(RoundStatus::Idle)
    }
}

export!(Extension);
