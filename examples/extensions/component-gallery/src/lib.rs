//! One of each application component an extension can ask for, in a scrolling panel.
//!
//! A component is a node of the tree with `loog:ui/components` set on it: the component's name
//! and a JSON object saying what it shows. The extension holds that state; what the person does
//! arrives by polling.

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
use loog::ui::components::{self, Component};
use loog::ui::controls::{self, ButtonRole, Control, Role};
use loog::ui::scroll;
use loog::ui::style::{self, Color, ColorRole, Colors, Layout, Style, TextStyle, Weight};
use loog::ui::tree::{self, Placement, Relation, Target};
use std::cell::RefCell;

const WIDTH: f32 = 440.0;
const VIEW: f32 = 420.0;
const CAPTION: f32 = 18.0;
const GAP: f32 = 8.0;

/// The panel shows one page at a time: a round may change only so many nodes, and each
/// component here takes three of those changes.
const PAGES: &[(&str, &[Shown])] = &[
    ("Display", DISPLAY),
    ("Data", DATA),
    ("Chat", READING),
    ("Choices", CHOICES),
    ("Text", TEXT),
    ("Pickers", PICKERS),
    ("Navigate", NAVIGATE),
    ("Boxes", BOXES),
    ("Menus", MENUS),
    ("Overlays", OVERLAYS),
];

/// A component: its name, what it is told and the height it is given.
type Shown = (&'static str, &'static str, f32);

const DISPLAY: &[Shown] = &[
    ("alert", r#"{"title":"Changes saved","text":"Three files were written.","action":"Undo"}"#, 66.0),
    ("alert", r#"{"title":"Build failed","text":"The linker returned 1.","destructive":true}"#, 66.0),
    ("aspect-ratio", r#"{"ratio":1.7778,"name":"A 16 by 9 box"}"#, 135.0),
    ("badge", r#"{"text":"Verified","icon":"check"}"#, 22.0),
    ("badge", r#"{"text":"Syncing","variant":"secondary","spinner":true}"#, 22.0),
    ("badge", r#"{"text":"Blocked","variant":"destructive"}"#, 22.0),
];

const DATA: &[Shown] = &[
    ("avatar-group", r#"{"names":["Ada Lovelace","Alan Turing","Grace Hopper","Linus Torvalds"],"most":3}"#, 40.0),
    ("avatar", r#"{"name":"Ada Lovelace","badge":true}"#, 40.0),
    ("card", r#"{"title":"Project","description":"A card with an action and a footer","action":"Edit","footer":["Deploy","Cancel"]}"#, 154.0),
    ("chart", r#"{"labels":["Jan","Feb","Mar","Apr"],"series":[{"name":"Desktop","values":[186,305,237,173]},{"name":"Mobile","values":[80,200,120,190]}]}"#, 200.0),
    ("empty", r#"{"icon":"folder","title":"No projects yet","text":"Create one to get started.","actions":["Create project","Import"]}"#, 180.0),
    ("item", r#"{"title":"Release notes","text":"Press the row","link":true,"surface":"outline","icon":"file"}"#, 58.0),
    ("item", r#"{"title":"Grace Hopper","text":"Invited you to a review","avatar":"Grace Hopper","surface":"muted","action":"Open"}"#, 58.0),
    ("kbd", r#"{"keys":["Ctrl","Shift","P"]}"#, 22.0),
    ("label", r#"{"text":"A label"}"#, 22.0),
    ("progress", r#"{"name":"Downloading","value":64}"#, 28.0),
    ("separator", "{}", 1.0),
    ("skeleton", r#"{"radius":6}"#, 16.0),
    ("spinner", "{}", 20.0),
    ("table", r#"{"caption":"Recent invoices","head":["Invoice","Status","Amount"],"rows":[["INV001","Paid","$250"],["INV002","Pending","$150"]],"footer":["Total","$400"]}"#, 146.0),
];

const READING: &[Shown] = &[
    ("attachment", r#"{"name":"report.pdf","state":"uploading","progress":62}"#, 60.0),
    ("bubble", r#"{"text":"Does the panel follow the theme?","tone":"secondary"}"#, 44.0),
    ("bubble", r#"{"text":"It does, with no message to the extension.","mine":true,"reactions":[{"emoji":"👍","count":2}]}"#, 74.0),
    ("code-block", r#"{"title":"main.rs","source":"fn main() {\n    let name = \"Loog\";\n    println!(\"Hello, {name}\");\n}","first-line":1,"highlight":[2]}"#, 130.0),
    ("marker", r#"{"text":"Indexing the project","busy":true}"#, 28.0),
    ("marker", r#"{"text":"Restored from a checkpoint","kind":"separator","icon":"check","pressable":true}"#, 28.0),
    ("message", r#"{"who":"Alan Turing","when":"09:41","text":"Can the machine draw this?","actions":[{"name":"Copy","icon":"file"}],"status":"Read"}"#, 120.0),
    ("trace", r#"{"lines":[{"title":"Read the project","detail":"0.4 s","state":"done","more":["src/main.rs","Cargo.toml"]},{"title":"Run the tests","state":"running"},{"title":"Commit","state":"pending"}]}"#, 150.0),
    ("typography", r#"{"blocks":[{"kind":"heading","level":2,"text":"Typography"},{"kind":"paragraph","text":"Prose wraps to the width of the node."},{"kind":"quote","text":"Quotes are set apart."},{"kind":"bullet","text":"And lists have bullets."}]}"#, 150.0),
];

const CHOICES: &[Shown] = &[
    ("button", r#"{"text":"Save","icon":"check"}"#, 32.0),
    ("button-group", r#"{"labels":["Day","Week","Month"]}"#, 36.0),
    ("checkbox", r#"{"text":"Format on save","description":"Run the formatter first","checked":true}"#, 42.0),
    ("switch", r#"{"text":"Word wrap"}"#, 24.0),
    ("radio-group", r#"{"items":[{"text":"Spaces"},{"text":"Tabs"}],"selected":0}"#, 64.0),
    ("toggle", r#"{"name":"Bold","text":"B","outline":true}"#, 36.0),
    ("toggle-group", r#"{"items":[{"text":"Left"},{"text":"Center"},{"text":"Right"}],"outline":true,"joined":true}"#, 36.0),
    ("slider", r#"{"name":"Volume","values":[40]}"#, 24.0),
    ("slider", r#"{"name":"Price","values":[20,70],"step":5}"#, 24.0),
];

const TEXT: &[Shown] = &[
    ("input", r#"{"name":"Name","placeholder":"Your name"}"#, 36.0),
    ("input", r#"{"name":"Password","value":"secret","secret":true}"#, 36.0),
    ("textarea", r#"{"name":"Notes","placeholder":"Several lines"}"#, 80.0),
    ("input-group", r#"{"name":"Address","placeholder":"example.com","start":[{"kind":"text","text":"https://"}],"end":[{"kind":"button","text":"Go"}]}"#, 40.0),
    ("input-otp", r#"{"name":"Code","length":6,"group":3,"digits":true}"#, 40.0),
    ("field", r#"{"label":"Email","description":"Never shared","placeholder":"you@example.com"}"#, 86.0),
    ("fieldset", r#"{"legend":"Account"}"#, 40.0),
];

const PICKERS: &[Shown] = &[
    ("select", r#"{"name":"Theme","placeholder":"Choose a theme","options":[{"text":"Built in","heading":true},{"text":"Dark"},{"text":"Light"},{"separator":true},{"text":"Sepia","disabled":true}]}"#, 36.0),
    ("native-select", r#"{"name":"Encoding","options":[{"text":"UTF-8"},{"text":"UTF-16"}],"selected":0}"#, 36.0),
    ("combobox", r#"{"name":"Languages","placeholder":"Choose languages","options":[{"text":"Rust"},{"text":"TypeScript"},{"text":"Go"}],"multiple":true,"selected":[0]}"#, 36.0),
    ("date-picker", r#"{"name":"Due","month":"2026-12"}"#, 36.0),
    ("calendar", r#"{"month":"2026-12","selected":["2026-12-28"],"disabled":["2026-12-25"],"dropdowns":true}"#, 292.0),
];

const NAVIGATE: &[Shown] = &[
    ("tabs", r#"{"items":[{"text":"Account"},{"text":"Password"},{"text":"Billing","disabled":true}]}"#, 40.0),
    ("pagination", r#"{"count":9,"page":4}"#, 36.0),
    ("breadcrumb", r#"{"steps":["Home","Projects","Loog"]}"#, 28.0),
    ("navigation-menu", r#"{"entries":[{"text":"Products","links":[{"title":"Editor","about":"Write code"},{"title":"Terminal","about":"Run it"}]},{"text":"Docs"}]}"#, 36.0),
    ("command", r#"{"groups":[{"title":"File","commands":[{"name":"New File","keys":"Ctrl+N"},{"name":"Open File","keys":"Ctrl+O"}]},{"title":"View","commands":[{"name":"Toggle Terminal"}]}]}"#, 250.0),
];

const BOXES: &[Shown] = &[
    ("accordion", r#"{"items":[{"title":"Is it accessible?","body":"Yes, with the keyboard too."},{"title":"Is it animated?","body":"It folds and unfolds."}],"open":[0]}"#, 116.0),
    ("collapsible", r#"{"text":"Three recent files","lines":["src/main.rs","Cargo.toml","README.md"]}"#, 36.0),
    ("carousel", r#"{"count":4}"#, 140.0),
    ("resizable", r#"{"name":"Split","first":"Left pane","second":"Right pane","split":40}"#, 100.0),
    ("scroll-area", r#"{"name":"Releases","lines":["v1.9.0","v1.8.0","v1.7.0","v1.6.0","v1.5.0","v1.4.0","v1.3.0","v1.2.0","v1.1.0","v1.0.0"]}"#, 120.0),
    ("sidebar", r#"{"sections":[{"title":"Workspace","items":[{"name":"Files","icon":"folder","children":["Recent","Starred"]},{"name":"Search","icon":"search","badge":"3"}]}],"selected":"Search","collapse":"icons"}"#, 200.0),
    ("fade-text", r#"{"text":"A line much longer than the room it has fades out at its end instead of being cut off or closed with dots."}"#, 22.0),
];

const MENUS: &[Shown] = &[
    ("dropdown", r#"{"text":"Open menu","items":[{"kind":"label","text":"Account"},{"kind":"item","text":"Profile","keys":"Ctrl+P"},{"kind":"sub","text":"More","items":[{"kind":"item","text":"Settings"}]},{"kind":"separator"},{"kind":"danger","text":"Sign out"}]}"#, 32.0),
    ("context-menu", r#"{"text":"Right-click here","items":[{"kind":"item","text":"Copy"},{"kind":"disabled","text":"Paste"}]}"#, 72.0),
    ("menubar", r#"{"menus":[{"text":"File","items":[{"kind":"item","text":"New File"}]},{"text":"Edit","items":[{"kind":"item","text":"Undo"}]}]}"#, 36.0),
    ("table", r#"{"caption":"Each row has a menu","head":["Name","Status"],"rows":[["build","Passed"]],"actions":[{"kind":"item","text":"Run again"}]}"#, 116.0),
    ("data-table", r#"{"head":["Name","Status","Time"],"rows":[{"cells":["build","Passed","12 s"],"amount":12},{"cells":["test","Failed","48 s"],"amount":48},{"cells":["lint","Passed","3 s"],"amount":3}],"actions":[{"kind":"item","text":"Open log"}]}"#, 260.0),
];

const OVERLAYS: &[Shown] = &[
    ("dialog", r#"{"text":"Dialog","title":"Edit profile","description":"A panel in the middle of the window.","lines":["Name: Ada","Role: Engineer"],"actions":["Save","Cancel"]}"#, 32.0),
    ("alert-dialog", r#"{"text":"Alert dialog","title":"Delete the project?","description":"This cannot be undone.","action":"Delete","destructive":true}"#, 32.0),
    ("sheet", r#"{"text":"Sheet","title":"Details","side":"right","lines":["Three files changed"],"actions":["Done"]}"#, 32.0),
    ("drawer", r#"{"text":"Drawer","title":"Drag me down"}"#, 32.0),
    ("popover", r#"{"text":"Popover","lines":["A panel beside its button"],"actions":["Got it"]}"#, 32.0),
    ("hover-card", r#"{"text":"Hover card","title":"Loog","body":"Rest the pointer here and a card shows."}"#, 32.0),
    ("tooltip", r#"{"text":"Tooltip","tip":"Save the file","keys":"Ctrl+S"}"#, 32.0),
    ("toast", r#"{"text":"Toast","message":"Saved","kind":"success","action":"Undo"}"#, 32.0),
];

#[derive(Default)]
struct Panel {
    root: Option<u64>,
    close: Option<u64>,
    status: Option<u64>,
    /// The button of each page, and the list of the page shown.
    tabs: Vec<u64>,
    /// The page shown, once one is.
    page: Option<usize>,
    list: Option<u64>,
    /// The component nodes and which component each is.
    shown: Vec<(u64, &'static str)>,
}

thread_local! {
    static PANEL: RefCell<Panel> = RefCell::new(Panel::default());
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

fn paint(node: u64, weight: Option<Weight>, foreground: Option<ColorRole>, background: Option<ColorRole>) {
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

fn set_status(text: &str) {
    let Some(node) = PANEL.with(|p| p.borrow().status) else {
        return;
    };
    host::ui_update(node, &describe("status", UiKind::Text, Some(text), WIDTH, 20.0)).ok();
}

fn open() {
    if PANEL.with(|p| p.borrow().root.is_some()) {
        return;
    }
    let mut frame = describe("components", UiKind::Column, None, WIDTH + 24.0, VIEW + 158.0);
    frame.padding = 12.0;
    frame.gap = GAP;
    let root = create(UiParent::Mount("ui.detached".into()), frame);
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

    let header = create(UiParent::Node(root), describe("header", UiKind::Row, None, WIDTH, 26.0));
    let title = create(
        UiParent::Node(header),
        describe("title", UiKind::Text, Some("Component gallery"), WIDTH - 72.0, 26.0),
    );
    paint(title, Some(Weight::Bold), Some(ColorRole::Accent), None);
    let close = button(header, "close", "Close", 72.0, ButtonRole::Secondary);
    // The pages' buttons, four to a row.
    let rows: Vec<u64> = (0..PAGES.len().div_ceil(4))
        .map(|at| {
            let mut row = describe(&format!("pages-{at}"), UiKind::Row, None, WIDTH, 26.0);
            row.gap = GAP;
            create(UiParent::Node(root), row)
        })
        .collect();
    let tabs = PAGES
        .iter()
        .enumerate()
        // Their look is set by `show`, which says which page is open.
        .map(|(at, (title, _))| {
            let width = (WIDTH - GAP * 3.0) / 4.0;
            create(UiParent::Node(rows[at / 4]), describe(&format!("page-{at}"), UiKind::Block, Some(title), width, 26.0))
        })
        .collect();
    let status = create(
        UiParent::Node(root),
        describe("status", UiKind::Text, Some("Press a component to hear from it"), WIDTH, 20.0),
    );
    paint(status, None, Some(ColorRole::MutedForeground), None);

    PANEL.with(|p| {
        *p.borrow_mut() = Panel {
            root: Some(root),
            close: Some(close),
            status: Some(status),
            tabs,
            page: None,
            list: None,
            shown: Vec::new(),
        };
    });
    show(0);
}

fn button(parent: u64, id: &str, label: &str, width: f32, role: ButtonRole) -> u64 {
    let node = create(UiParent::Node(parent), describe(id, UiKind::Block, Some(label), width, 26.0));
    controls::set(
        node,
        Some(Control {
            role: Role::Button(role),
            enabled: true,
        }),
    )
    .ok();
    node
}

/// Replaces the list with the one of page `page`.
fn show(page: usize) {
    let (root, old, tabs, was) = PANEL.with(|p| {
        let p = p.borrow();
        (p.root, p.list, p.tabs.clone(), p.page)
    });
    let Some(root) = root else {
        return;
    };
    if let Some(old) = old {
        host::ui_remove(old).ok();
    }
    // Every button the first time, then only the two whose look changes.
    for (at, tab) in tabs.iter().enumerate() {
        if was.is_some_and(|was| at != was && at != page) {
            continue;
        }
        let role = if at == page { ButtonRole::Primary } else { ButtonRole::Quiet };
        controls::set(
            *tab,
            Some(Control {
                role: Role::Button(role),
                enabled: true,
            }),
        )
        .ok();
    }
    let list = create(UiParent::Node(root), describe("list", UiKind::Column, None, WIDTH, VIEW));
    let mut shown = Vec::new();
    let mut content = 0.0;
    for (index, (name, props, height)) in PAGES[page].1.iter().enumerate() {
        create(
            UiParent::Node(list),
            describe(&format!("caption-{index}"), UiKind::Text, Some(&format!("· {name}")), WIDTH - 16.0, CAPTION),
        );
        let node = create(
            UiParent::Node(list),
            describe(&format!("component-{index}"), UiKind::Block, None, WIDTH - 16.0, *height),
        );
        if let Err(error) = components::set(
            node,
            Some(&Component {
                name: (*name).into(),
                props: (*props).into(),
            }),
        ) {
            host::log(3, &error);
        }
        shown.push((node, *name));
        content += CAPTION + height;
    }
    scroll::configure(
        list,
        Some(scroll::Spec {
            content_height: content,
        }),
    )
    .ok();

    PANEL.with(|p| {
        let mut p = p.borrow_mut();
        p.page = Some(page);
        p.list = Some(list);
        p.shown = shown;
    });
}

fn close() {
    if let Some(root) = PANEL.with(|p| std::mem::take(&mut *p.borrow_mut()).root) {
        host::ui_remove(root).ok();
    }
}

impl Guest for Extension {
    fn dispatch(batch: Vec<Inbound>) -> Result<RoundStatus, HostError> {
        for message in batch {
            match message {
                Inbound::RunCommand(context) => match context.command.as_str() {
                    "example.component-gallery.open" => open(),
                    other => host::log(1, &format!("unknown command {other}")),
                },
                Inbound::UiEvent(event) => {
                    if matches!(event.payload, UiEventPayload::Click) {
                        let (closes, page) = PANEL.with(|p| {
                            let p = p.borrow();
                            (p.close == Some(event.node), p.tabs.iter().position(|tab| *tab == event.node))
                        });
                        if closes {
                            close();
                        } else if let Some(page) = page {
                            show(page);
                        }
                    }
                }
                _ => {}
            }
        }
        for event in components::poll() {
            let name = PANEL.with(|p| p.borrow().shown.iter().find(|(node, _)| *node == event.node).map(|(_, name)| *name));
            if let Some(name) = name {
                let which = if event.value == "null" { String::new() } else { format!(" {}", event.value) };
                set_status(&format!("{name}: {}{which}", event.action));
            }
        }
        Ok(RoundStatus::Idle)
    }
}

export!(Extension);
