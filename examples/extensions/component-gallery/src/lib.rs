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
    ("Messages", MESSAGES),
    ("Conversation", CONVERSATION),
    ("Answers", ANSWERS),
    ("Thinking", THINKING),
    ("Tools", TOOLS),
    ("Results", RESULTS),
    ("References", REFERENCES),
    ("Effects", EFFECTS),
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

const MESSAGES: &[Shown] = &[
    ("message-scroller", r#"{"messages":[{"text":"Why is the build slow?","mine":true},{"text":"Image optimisation takes four minutes."},{"text":"Can we cache it?","mine":true},{"text":"Yes. Key the cache on the image folder."},{"text":"Show me the log.","mine":true},{"text":"optimize 232s, build 41s"},{"text":"Thanks","mine":true}]}"#, 220.0),
    ("ai-message", r#"{"prompt":"Add a dialog.","reply":"Wrap the button in `DialogTrigger`.\n\n- Focus moves inside\n- **Esc** closes it"}"#, -200.0),
];

const CONVERSATION: &[Shown] = &[
    ("chat", r#"{"turns":[{"text":"Why is the deploy slow?","mine":true},{"text":"**Image optimisation** is the bottleneck:\n\n- The cache key holds the commit\n- Every deploy starts over"}]}"#, 240.0),
    ("suggestion", r#"{"prompts":["Explain this error","Write a test","Speed up the build","Draft release notes"]}"#, -38.0),
    ("prompt-input", r#"{"placeholder":"Ask something","files":["shot.png"],"models":["Sonnet 5.6","Opus 5.6","Haiku 5.5"],"efforts":["Low","Medium","High"],"effort":1}"#, -116.0),
];

const ANSWERS: &[Shown] = &[
    ("questionnaire", r#"{"questions":[{"title":"Which editor?","options":["Loog","Another"]},{"title":"What matters?","kind":"many","options":["Speed","Memory"]},{"title":"Anything else?","kind":"text","optional":true}]}"#, 260.0),
    ("model-selector", r#"{"models":["Sonnet 5.6","Opus 5.6"],"efforts":["Low","High"]}"#, 32.0),
    ("context", r#"{"input":38200,"output":4100,"limit":200000}"#, 32.0),
];

const THINKING: &[Shown] = &[
    ("chain-of-thought", r#"{"title":"Looked into it","steps":[{"title":"Searched the cache setup","sources":["nextjs.org","vercel.com"]},{"title":"Read the deploy log","detail":"Optimising took 232 s."},{"title":"Comparing cache keys","status":"running"}]}"#, -150.0),
    ("reasoning", r#"{"text":"The cache key holds the commit, so nothing is reused.","seconds":3}"#, -60.0),
    ("plan", r#"{"description":"Swap the base, keep the API.","steps":[{"title":"Move Dialog","status":"done"},{"title":"Update callers","status":"running"},{"title":"Run the type check","status":"waiting"}]}"#, -150.0),
    ("queue", r#"{"items":[{"title":"Add dark tokens","status":"done"},{"title":"Build the toggle","detail":"Under Appearance.","status":"waiting"}]}"#, -150.0),
];

const TOOLS: &[Shown] = &[
    ("tool", r#"{"title":"node -v","input":"node -v","output":"v24.1.0"}"#, -32.0),
    ("confirmation", r#"{"title":"Run rm -rf dist?","detail":"rm -rf dist"}"#, -110.0),
    ("task", r#"{"doing":"Updating metadata","did":"Updated metadata","failed":"Could not update metadata","steps":[{"title":"Read page.tsx"},{"title":"Edit layout.tsx","status":"error"}]}"#, -32.0),
    ("subagent", r#"{"title":"Research agent","task":"Find why every deploy optimises again.","model":"Haiku 5.5","tools":["search","read"],"seconds":42,"calls":[{"title":"Searched the config","icon":"search"}],"result":"The cache is keyed on the commit."}"#, -36.0),
    ("checkpoint", r#"{"text":"Checkpoint 1"}"#, -32.0),
];

const RESULTS: &[Shown] = &[
    ("terminal", r#"{"command":"pnpm lint","output":"app/page.tsx\n  12:7  error  'data' is never used","exit":1}"#, -150.0),
    ("test-results", r#"{"suites":[{"file":"cart.test.ts","tests":[{"name":"adds shipping"}]},{"file":"pay.test.ts","tests":[{"name":"retries a refused card","error":"expected 2 calls, got 1"}]}]}"#, -180.0),
    ("stack-trace", r#"{"summary":"Failed: TypeError","error":"TypeError: cannot read 'email' of undefined","frames":[{"call":"seedUsers","place":"scripts/seed.ts:24:31"},{"call":"processTicks","place":"node:internal/task_queues:105","library":true}]}"#, -150.0),
];

const REFERENCES: &[Shown] = &[
    ("sources", r#"{"links":[{"title":"Install Astro","url":"https://docs.astro.build/en/install-and-setup/"},{"url":"https://pnpm.io/cli/create"}]}"#, -100.0),
    ("inline-citation", r#"{"pieces":[{"text":"Streaming sends a route in chunks. "},{"title":"Suspense","url":"https://react.dev/reference/react/Suspense","quote":"Suspense lets you display a fallback."}]}"#, -60.0),
    ("file-tree", r#"{"entries":[{"name":"app","children":[{"name":"layout.tsx"},{"name":"page.tsx"}]},{"name":"package.json"}]}"#, -140.0),
];

const EFFECTS: &[Shown] = &[
    ("shimmer", r#"{"text":"Generating a reply..."}"#, 22.0),
    ("scroll-fade", r#"{"lines":["one","two","three","four","five","six","seven","eight","nine","ten"]}"#, 120.0),
    ("fade-box", r#"{"lines":["crates/ui/src/components/a_very_long_file_name_that_does_not_fit_in_the_box_it_is_given.rs","second","third","fourth","fifth","sixth","seventh"]}"#, 100.0),
    ("direction", r#"{"rtl":true,"text":"Laid out from right to left","value":30}"#, 64.0),
];

#[derive(Default)]
struct Panel {
    root: Option<u64>,
    close: Option<u64>,
    status: Option<u64>,
    /// The select the pages are chosen in, and the list of the page shown.
    picker: Option<u64>,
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
    let mut frame = describe("components", UiKind::Column, None, WIDTH + 24.0, VIEW + 110.0);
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
    // One component rather than a button a page: a round may change only so much.
    let picker = create(UiParent::Node(root), describe("pages", UiKind::Block, None, 240.0, 36.0));
    let options: Vec<String> = PAGES.iter().map(|(title, _)| format!(r#"{{"text":"{title}"}}"#)).collect();
    let props = format!(r#"{{"name":"Page","options":[{}],"selected":0}}"#, options.join(","));
    if let Err(error) = components::set(picker, Some(&Component { name: "select".into(), props })) {
        host::log(3, &error);
    }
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
            picker: Some(picker),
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
    let (root, old) = PANEL.with(|p| {
        let p = p.borrow();
        (p.root, p.list)
    });
    let Some(root) = root else {
        return;
    };
    if let Some(old) = old {
        host::ui_remove(old).ok();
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
            UiDescription {
                height: (*height > 0.0).then_some(*height),
                ..describe(&format!("component-{index}"), UiKind::Block, None, WIDTH - 16.0, 0.0)
            },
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
        // Room for one that unfolds further than it starts.
        content += CAPTION + if *height > 0.0 { *height } else { -height * 1.5 };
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
                        if PANEL.with(|p| p.borrow().close == Some(event.node)) {
                            close();
                        }
                    }
                }
                _ => {}
            }
        }
        for event in components::poll() {
            if PANEL.with(|p| p.borrow().picker == Some(event.node)) {
                if let Ok(page) = event.value.parse::<usize>()
                    && page < PAGES.len()
                {
                    show(page);
                }
                continue;
            }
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
