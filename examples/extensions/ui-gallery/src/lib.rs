//! A panel that uses the node tree's larger parts: style roles, a windowed list of ten
//! thousand rows, a scroll area and a canvas.
//!
//! What it shows:
//! - `loog:ui/style`: text weight and theme color roles, so the panel follows the theme with no
//!   message to the extension.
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
use loog::extension::types::{HostError, Inbound, RoundStatus, UiDescription, UiKind, UiParent};
use loog::ui::canvas::{self, Event as CanvasEvent, Phase};
use loog::ui::rows::{self, Event as RowsEvent};
use loog::ui::style::{self, Color, ColorRole, Colors, Layout, Style, TextStyle, Weight};
use loog::ui::tree::{self, Placement, Relation, Target};
use std::cell::RefCell;
use std::collections::BTreeMap;

const WIDTH: f32 = 336.0;
const ROWS: u32 = 10_000;
const ROW_HEIGHT: f32 = 24.0;
const CANVAS_W: u32 = 336;
const CANVAS_H: u32 = 120;

#[derive(Default)]
struct Gallery {
    root: Option<u64>,
    status: Option<u64>,
    list: Option<u64>,
    canvas: Option<u64>,
    /// The row nodes that exist, by row index.
    row_nodes: BTreeMap<u32, u64>,
    /// Where the pointer last pressed the canvas.
    marker: Option<(u32, u32)>,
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

/// Everything the panel is made of.
fn open() {
    if GALLERY.with(|g| g.borrow().root.is_some()) {
        return;
    }
    let mut root_description = describe("gallery", UiKind::Column, None, WIDTH + 24.0, 520.0);
    root_description.padding = 12.0;
    root_description.gap = 8.0;
    let root = create(UiParent::Mount("ui.detached".into()), root_description);
    // Colors by role: the theme decides the values.
    style::set(
        root,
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
                weight: None,
                wrap: None,
            },
            colors: Colors {
                foreground: None,
                background: Some(Color::Role(ColorRole::Panel)),
            },
        }),
    )
    .ok();
    tree::place(
        root,
        &Placement {
            target: Target::PublicId("window.overlays".into()),
            relation: Relation::Append,
            order: 0,
        },
    )
    .ok();

    let title = create(
        UiParent::Node(root),
        describe("title", UiKind::Text, Some("UI gallery"), WIDTH, 24.0),
    );
    style::set(
        title,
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
                weight: Some(Weight::Bold),
                wrap: None,
            },
            colors: Colors {
                foreground: Some(Color::Role(ColorRole::Accent)),
                background: None,
            },
        }),
    )
    .ok();
    let status = create(
        UiParent::Node(root),
        describe(
            "status",
            UiKind::Text,
            Some("Select a row, scroll, or press the canvas"),
            WIDTH,
            20.0,
        ),
    );

    // A scroll area: twelve lines of content, 96 pixels of view.
    let scroll = create(
        UiParent::Node(root),
        describe("scroll", UiKind::Column, None, WIDTH, 96.0),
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
        describe("list", UiKind::Column, None, WIDTH, 160.0),
    );
    rows::configure(
        list,
        Some(rows::Spec {
            count: ROWS,
            row_height: ROW_HEIGHT,
            selected: None,
        }),
    )
    .ok();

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

    GALLERY.with(|g| {
        let mut g = g.borrow_mut();
        g.root = Some(root);
        g.status = Some(status);
        g.list = Some(list);
        g.canvas = Some(surface);
    });
    draw(None);
}

/// Premultiplied BGRA: a gradient, and a marker where the pointer pressed.
fn draw(marker: Option<(u32, u32)>) {
    let Some(node) = GALLERY.with(|g| g.borrow().canvas) else {
        return;
    };
    let mut pixels = Vec::with_capacity((CANVAS_W * CANVAS_H * 4) as usize);
    for y in 0..CANVAS_H {
        for x in 0..CANVAS_W {
            let near = marker.is_some_and(|(mx, my)| x.abs_diff(mx) <= 4 && y.abs_diff(my) <= 4);
            if near {
                pixels.extend_from_slice(&[255, 255, 255, 255]);
            } else {
                let blue = (x * 255 / CANVAS_W) as u8;
                let green = (y * 255 / CANVAS_H) as u8;
                pixels.extend_from_slice(&[blue, green, 90, 255]);
            }
        }
    }
    canvas::present(node, &pixels).ok();
}

/// Make the rows `first..last` and drop the rest.
fn show_rows(first: u32, last: u32) {
    let Some(list) = GALLERY.with(|g| g.borrow().list) else {
        return;
    };
    let last = last.min(ROWS);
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
        let node = create(
            UiParent::Node(list),
            describe(
                &format!("row-{index}"),
                UiKind::Text,
                Some(&format!("Row {index}")),
                WIDTH,
                ROW_HEIGHT,
            ),
        );
        rows::row(node, Some(index)).ok();
        GALLERY.with(|g| g.borrow_mut().row_nodes.insert(index, node));
    }
}

impl Guest for Extension {
    fn dispatch(batch: Vec<Inbound>) -> Result<RoundStatus, HostError> {
        for message in batch {
            if let Inbound::RunCommand(context) = message {
                match context.command.as_str() {
                    "example.ui-gallery.open" => open(),
                    other => host::log(1, &format!("unknown command {other}")),
                }
            }
        }
        for event in rows::poll() {
            match event {
                RowsEvent::Range(range) => show_rows(range.first, range.last),
                RowsEvent::Selected(at) => set_status(&format!("Selected row {}", at.index)),
                RowsEvent::Activated(at) => set_status(&format!("Opened row {}", at.index)),
            }
        }
        for event in canvas::poll() {
            if let CanvasEvent::Pointer(pointer) = event
                && pointer.phase == Phase::Down
            {
                let at = (pointer.x.max(0.0) as u32, pointer.y.max(0.0) as u32);
                GALLERY.with(|g| g.borrow_mut().marker = Some(at));
                set_status(&format!("Canvas pressed at {}, {}", at.0, at.1));
                draw(Some(at));
            }
        }
        Ok(RoundStatus::Idle)
    }
}

export!(Extension);
