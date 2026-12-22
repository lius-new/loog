//! Every component of the checklist, rendered offscreen. The test checks that
//! each one lays out; with `LOOG_GALLERY_OUT` set to a directory it also writes
//! the sheets there for review.

use std::sync::Arc;

use lgui::application::{AppView, ApplicationContext};
use lgui::core::{PhysicalRect, SemanticRole, UiId, UiImageSource, UiScale};
use lgui::icons::IconRegistration;
use lgui::prelude::{Element, State, UiRect, VisualStyle, group, panel, text};
use lgui::renderer::{FrameInfo, FrameReason};
use lgui::session::UiSession;

use super::data::{self, Column, Sort, Type};
use super::feedback::{self, Tone};
use super::form::{self, Date};
use super::input::{self, AccessInputOptions, InputBinding, InputState, InputStyle};
use super::navigation::{self, Direction, Menu};
use super::overlay::{self, Edge};
use super::{button, dialog, display, divider, item, loading_indicator, menu, multiline, toggle};
use crate::ui::{popover, theme};

const CELL: (f32, f32) = (320.0, 240.0);
const COLUMNS: usize = 4;
const PER_SHEET: usize = 20;
const SCALE: f32 = 1.5;

#[derive(Clone)]
struct Fields {
    one: InputState,
    many: InputState,
}

type Draw =
    Box<dyn Fn(UiRect, &State<Fields>, UiId, lgui::core::UiFocusHandle) -> Element + Send + Sync>;

fn quiet<T: 'static>() -> Arc<dyn Fn(T) + Send + Sync> {
    Arc::new(|_| {})
}

fn options() -> AccessInputOptions {
    let c = theme::c();
    AccessInputOptions {
        label: "Name",
        placeholder: "Type here",
        style: InputStyle {
            text: theme::mono(c.text, theme::UI_SIZE),
            placeholder: theme::mono(c.text_dim, theme::UI_SIZE),
            caret: c.accent,
            selection: c.selection,
        },
        on_submit: None,
        on_cancel: None,
        on_blur: None,
    }
}

fn single(
    rect: UiRect,
    state: &State<Fields>,
    id: UiId,
    focus: lgui::core::UiFocusHandle,
) -> Element {
    input::render_access(
        rect,
        id,
        focus,
        InputBinding::new(state.clone(), |f| &f.one, |f| &mut f.one),
        options(),
    )
}

/// `height` of `area`, from its top, `width` wide.
fn top(area: UiRect, width: f32, height: f32) -> UiRect {
    UiRect::new(
        area.left,
        area.top,
        area.left + width.min(area.width()),
        area.top + height,
    )
}

fn cell(
    name: &'static str,
    draw: impl Fn(UiRect) -> Element + Send + Sync + 'static,
) -> (&'static str, Draw) {
    (name, Box::new(move |area, _, _, _| draw(area)))
}

fn rows() -> Vec<Vec<String>> {
    [
        ("main.rs", "12", "rust"),
        ("lib.rs", "4", "rust"),
        ("app.ts", "31", "ts"),
    ]
    .iter()
    .map(|(a, b, c)| vec![(*a).into(), (*b).into(), (*c).into()])
    .collect()
}

const COLUMNS_OF_ROWS: [Column; 3] = [
    Column {
        title: "File",
        weight: 3.0,
    },
    Column {
        title: "KB",
        weight: 1.0,
    },
    Column {
        title: "Kind",
        weight: 1.0,
    },
];

const MENUS: [Menu; 3] = [
    Menu {
        title: "File",
        items: &["New", "Open", "Save"],
    },
    Menu {
        title: "Edit",
        items: &["Undo", "Redo"],
    },
    Menu {
        title: "View",
        items: &["Zoom"],
    },
];

fn entries() -> Vec<(&'static str, Draw)> {
    let day = Date {
        year: 2026,
        month: 12,
        day: 22,
    };
    let mut all: Vec<(&'static str, Draw)> = Vec::new();

    // Form controls.
    all.push(cell("Button", |a| {
        group(a)
            .child(
                button::text(top(a, 90.0, 28.0), "Primary", button::Kind::Primary).on_click(|_| {}),
            )
            .child(
                button::text(
                    UiRect::new(a.left + 98.0, a.top, a.left + 188.0, a.top + 28.0),
                    "Secondary",
                    button::Kind::Secondary,
                )
                .on_click(|_| {}),
            )
            .child(
                button::text(
                    UiRect::new(a.left, a.top + 36.0, a.left + 90.0, a.top + 64.0),
                    "Delete",
                    button::Kind::Destructive,
                )
                .on_click(|_| {}),
            )
    }));
    all.push(cell("Checkbox", |a| {
        let row = |n: f32| {
            UiRect::new(
                a.left,
                a.top + 24.0 * n,
                a.left + 140.0,
                a.top + 24.0 * n + 20.0,
            )
        };
        group(a)
            .child(
                toggle::checkbox("g-off", row(0.0), "Off", false)
                    .label("Off", 12.0)
                    .on_toggle(|_| {}),
            )
            .child(
                toggle::checkbox("g-on", row(1.0), "On", true)
                    .label("On", 12.0)
                    .on_toggle(|_| {}),
            )
            .child(
                toggle::checkbox("g-part", row(2.0), "Partial", toggle::Check::Partial)
                    .label("Partial", 12.0)
                    .on_toggle(|_| {}),
            )
    }));
    all.push(cell("Switch", |a| {
        group(a)
            .child(toggle::switch(top(a, 34.0, 20.0), true, "On"))
            .child(toggle::switch(
                UiRect::new(a.left + 48.0, a.top, a.left + 82.0, a.top + 20.0),
                false,
                "Off",
            ))
    }));
    all.push(cell("Toggle", |a| {
        group(a)
            .child(form::toggle_button(
                top(a, 90.0, 28.0),
                "Wrap",
                true,
                quiet(),
            ))
            .child(form::toggle_button(
                UiRect::new(a.left + 98.0, a.top, a.left + 188.0, a.top + 28.0),
                "Minimap",
                false,
                quiet(),
            ))
    }));
    all.push(cell("Toggle Group", |a| {
        form::toggle_group(
            top(a, 220.0, 28.0),
            "View",
            &["List", "Tree", "Flat"],
            1,
            quiet(),
        )
    }));
    all.push(cell("Button Group", |a| {
        form::button_group(
            top(a, 220.0, 28.0),
            "History",
            &["Undo", "Redo", "Reset"],
            quiet(),
        )
    }));
    all.push(cell("Radio Group", |a| {
        form::radio_group(
            top(a, 200.0, 80.0),
            "Line ending",
            &["LF", "CRLF", "Auto"],
            0,
            quiet(),
        )
    }));
    all.push((
        "Input",
        Box::new(|a, s, id, f| {
            let slot = top(a, 240.0, 28.0);
            theme::bordered(slot, theme::c().bg, theme::c().border, 4.0, 1.0).child(single(
                slot.inflate(-1.0, -1.0),
                s,
                id,
                f,
            ))
        }),
    ));
    all.push((
        "Textarea",
        Box::new(|a, state, id, focus| {
            let slot = top(a, 260.0, 80.0);
            theme::bordered(slot, theme::c().bg, theme::c().border, 4.0, 1.0).child(
                multiline::render(
                    slot.inflate(-1.0, -1.0),
                    id,
                    focus,
                    InputBinding::new(state.clone(), |f| &f.many, |f| &mut f.many),
                    options(),
                ),
            )
        }),
    ));
    all.push((
        "Input Group",
        Box::new(|a, s, id, f| {
            form::input_group(top(a, 260.0, 28.0), Some("https://"), Some(".git"), |r| {
                single(r, s, id, f)
            })
        }),
    ));
    all.push(cell("Label", |a| {
        group(a)
            .child(form::label(top(a, 200.0, 18.0), "Branch name", true))
            .child(form::label(
                UiRect::new(a.left, a.top + 24.0, a.right, a.top + 42.0),
                "Remote",
                false,
            ))
    }));
    all.push((
        "Field",
        Box::new(|a, s, id, f| {
            form::field(
                top(a, 260.0, 68.0),
                "Branch name",
                "",
                Some("A branch with this name exists."),
                |r| {
                    theme::bordered(r, theme::c().bg, theme::c().error, 4.0, 1.0).child(single(
                        r.inflate(-1.0, -1.0),
                        s,
                        id,
                        f,
                    ))
                },
            )
        }),
    ));
    all.push(cell("Select", |a| {
        form::select(top(a, 200.0, 28.0), &["Spaces", "Tabs"], 0, quiet())
    }));
    all.push(cell("Native Select", |a| {
        form::native_select(
            top(a, 200.0, 28.0),
            "Indent",
            &["2 spaces", "4 spaces"],
            1,
            quiet(),
        )
    }));
    all.push((
        "Combobox",
        Box::new(|a, s, id, f| {
            form::combobox(
                top(a, 240.0, 130.0),
                "Branch",
                |r| single(r, s, id, f),
                &["main", "feat/extension-platform", "fix/tabs"],
                1,
                true,
                quiet(),
                quiet(),
            )
        }),
    ));
    all.push(cell("Slider", |a| {
        form::slider(top(a, 240.0, 24.0), "Scale", 0.6, (0.0, 1.0), quiet())
    }));
    all.push(cell("Input OTP", |a| {
        form::input_otp(top(a, 260.0, 32.0), "Code", "042", 6, quiet())
    }));
    all.push(cell("Calendar", move |a| {
        form::calendar(
            top(a, 220.0, 170.0),
            (2026, 12),
            Some(day),
            quiet(),
            quiet(),
        )
    }));
    all.push(cell("Date Picker", move |a| {
        form::date_picker(
            top(a, 220.0, 208.0),
            (2026, 12),
            Some(day),
            true,
            quiet(),
            quiet(),
            quiet(),
        )
    }));

    // Overlays.
    all.push(cell("Dialog", |a| {
        let view = a.inflate(0.0, 0.0);
        let card = dialog::card_rect(view, 260.0, 130.0);
        dialog::frame(view, UiId::new("gallery-dialog"), "Rename file", card)
            .child(dialog::title(card, "Rename file"))
    }));
    all.push(cell("Alert Dialog", |a| {
        overlay::alert_dialog(
            a,
            UiId::new("gallery-alert"),
            "Delete branch?",
            "This cannot be undone.",
            "Delete",
            true,
            quiet(),
        )
    }));
    all.push(cell("Popover", |a| {
        popover::Popover::new(
            a,
            top(a, 80.0, 28.0),
            popover::Placement::BELOW,
            (200.0, 90.0),
            Arc::new(|| {}),
        )
        .modal(false)
        .render("gallery-popover", |r| {
            vec![
                text(
                    r,
                    "Card at a control",
                    theme::sans(theme::c().text_soft, theme::UI_SIZE),
                )
                .into(),
            ]
        })
    }));
    for name in ["Dropdown Menu", "Context Menu"] {
        all.push(cell(name, |a| {
            let card = top(a, 200.0, 90.0);
            let row = |n: f32| {
                UiRect::new(
                    card.left,
                    card.top + 4.0 + 26.0 * n,
                    card.right,
                    card.top + 30.0 + 26.0 * n,
                )
            };
            menu::surface(card)
                .child(menu::row(row(0.0), "Rename").hint("F2").build())
                .child(menu::row(row(1.0), "Word wrap").checked(Some(true)).build())
                .child(menu::row(row(2.0), "Delete").enabled(false).build())
        }));
    }
    all.push((
        "Command",
        Box::new(|a, s, id, f| {
            let commands = [
                overlay::Command {
                    group: "File",
                    label: "New file",
                    shortcut: "Ctrl+N",
                },
                overlay::Command {
                    group: "File",
                    label: "Save all",
                    shortcut: "",
                },
                overlay::Command {
                    group: "View",
                    label: "Toggle sidebar",
                    shortcut: "Ctrl+B",
                },
            ];
            overlay::command(
                top(a, 280.0, 170.0),
                |r| single(r, s, id, f),
                &commands,
                0,
                quiet(),
                quiet(),
            )
        }),
    ));
    all.push(cell("Tooltip", |a| {
        let slot = top(a, 120.0, 26.0);
        display::tooltip(slot).child(text(
            slot.inflate(-8.0, -6.0),
            "Go to line",
            theme::sans(theme::c().text_soft, 11.0),
        ))
    }));
    all.push(cell("Hover Card", |a| {
        overlay::hover_card(
            top(a, 240.0, 80.0),
            "fn render",
            &["src/ui/toast.rs:47", "3 references"],
        )
    }));
    all.push(cell("Toast", |a| {
        crate::ui::toast::render(
            a,
            0.0,
            Some(crate::domain::notification::Toast {
                id: 1,
                kind: crate::domain::notification::ToastKind::Success,
                message: "Saved".into(),
            }),
            |_| {},
        )
    }));
    all.push(cell("Sheet", |a| {
        overlay::sheet(a, Edge::Right, 190.0, "Details", quiet(), |r| {
            text(
                r,
                "Side panel",
                theme::sans(theme::c().text_soft, theme::UI_SIZE),
            )
            .into()
        })
    }));
    all.push(cell("Drawer", |a| {
        overlay::drawer(a, 110.0, "Output", quiet(), |r| {
            text(
                r,
                "Bottom panel",
                theme::sans(theme::c().text_soft, theme::UI_SIZE),
            )
            .into()
        })
    }));

    // Data display.
    all.push(cell("Item", |a| {
        let row = |n: f32| UiRect::new(a.left, a.top + 26.0 * n, a.right, a.top + 26.0 * n + 26.0);
        let draw = |n: f32, label: &'static str, selected: bool| {
            panel(row(n), item::fill(selected, false))
                .semantics(item::semantics(item::Kind::List, label, selected))
                .child(text(
                    row(n).inflate(-8.0, -5.0),
                    label,
                    theme::sans(theme::c().text_soft, 12.0),
                ))
        };
        group(a)
            .child(draw(0.0, "README.md", false))
            .child(draw(1.0, "Cargo.toml", true))
    }));
    all.push(cell("Table", |a| {
        data::table(top(a, 280.0, 110.0), "Files", &COLUMNS_OF_ROWS, &rows())
    }));
    all.push(cell("Data Table", |a| {
        let sort = Sort {
            column: 1,
            ascending: false,
        };
        data::data_table(
            top(a, 280.0, 120.0),
            "Files",
            &COLUMNS_OF_ROWS,
            &rows(),
            sort,
            0,
            2,
            quiet(),
            quiet(),
        )
    }));
    all.push(cell("Accordion", |a| {
        data::accordion(
            top(a, 260.0, 120.0),
            &[
                ("Problems", "Two warnings"),
                ("Outline", "Nothing"),
                ("Timeline", "Nothing"),
            ],
            Some(0),
            quiet(),
        )
    }));
    all.push(cell("Collapsible", |a| {
        data::collapsible(top(a, 260.0, 60.0), "Advanced", true, quiet(), |r| {
            text(
                r,
                "Hidden until opened",
                theme::sans(theme::c().text_dim, 11.0),
            )
            .into()
        })
    }));
    all.push(cell("Tabs", |a| {
        data::tabs(
            top(a, 280.0, 30.0),
            &["Changes", "History", "Stash"],
            0,
            quiet(),
        )
    }));
    all.push(cell("Breadcrumb", |a| {
        data::breadcrumb(top(a, 280.0, 24.0), &["src", "ui", "toast.rs"], quiet())
    }));
    all.push(cell("Badge", |a| {
        let c = theme::c();
        group(a)
            .child(display::chip(
                top(a, 40.0, 16.0),
                "new",
                c.on_accent,
                c.accent,
            ))
            .child(display::chip(
                UiRect::new(a.left + 48.0, a.top, a.left + 110.0, a.top + 16.0),
                "draft",
                c.text_soft,
                c.active_line,
            ))
    }));
    all.push(cell("Kbd", |a| {
        group(a)
            .child(display::key_cap(top(a, 40.0, 20.0), "Ctrl"))
            .child(display::key_cap(
                UiRect::new(a.left + 46.0, a.top, a.left + 68.0, a.top + 20.0),
                "P",
            ))
    }));
    all.push(cell("Avatar", |a| {
        display::avatar(
            top(a, 24.0, 24.0),
            "L",
            theme::c().on_accent,
            theme::c().accent,
        )
    }));
    all.push(cell("Card", |a| {
        data::card(top(a, 260.0, 100.0), "Workspace", "Three folders", |r| {
            text(r, "~/projects", theme::mono(theme::c().text_soft, 11.0)).into()
        })
    }));
    all.push(cell("Code Block", |a| {
        data::code_block(
            top(a, 280.0, 100.0),
            "rust",
            "fn main() {\n    println!(\"hi\");\n}",
            quiet(),
        )
    }));
    all.push(cell("Chart", |a| {
        data::chart(
            top(a, 260.0, 140.0),
            "Commits",
            &[("Mon", 4.0), ("Tue", 9.0), ("Wed", 2.0), ("Thu", 6.0)],
        )
    }));
    all.push(cell("Typography", |a| {
        let mut root = group(a);
        for (n, (kind, value)) in [
            (Type::Heading, "Heading"),
            (Type::Subheading, "Subheading"),
            (Type::Body, "Body text"),
            (Type::Muted, "Muted note"),
            (Type::Code, "let code = 1;"),
        ]
        .into_iter()
        .enumerate()
        {
            let at = a.top + 28.0 * n as f32;
            root = root.child(data::typography(
                UiRect::new(a.left, at, a.right, at + 28.0),
                kind,
                value,
            ));
        }
        root
    }));
    all.push(cell("Carousel", |a| {
        data::carousel(top(a, 260.0, 120.0), "Screens", 4, 1, quiet(), |r, at| {
            data::card(r, &format!("Screen {}", at + 1), "Welcome", |_| group(r))
        })
    }));
    all.push(cell("Aspect Ratio", |a| {
        data::aspect_ratio(top(a, 280.0, 120.0), 16.0 / 9.0, |r| {
            panel(r, VisualStyle::filled(theme::c().active_line))
                .child(data::picture(
                    r.inflate(-40.0, -20.0),
                    UiId::new("gallery-picture"),
                    UiImageSource::Static("missing"),
                ))
                .child(text(
                    r.inflate(-8.0, -8.0),
                    "16:9",
                    theme::mono(theme::c().text_dim, 11.0),
                ))
        })
    }));
    all.push(cell("Attachment", |a| {
        data::attachment(top(a, 220.0, 40.0), "error.log", 48_213, quiet())
    }));

    // Feedback.
    all.push(cell("Spinner", |a| {
        loading_indicator::render(
            top(a, 16.0, 16.0),
            theme::c().accent,
            "gallery-spinner".into(),
        )
    }));
    all.push(cell("Progress", |a| {
        display::progress(top(a, 220.0, 6.0), 0.4, "Cloning")
    }));
    all.push(cell("Skeleton", |a| {
        group(a)
            .child(feedback::skeleton(
                top(a, 240.0, 14.0),
                "gallery-skeleton-1",
            ))
            .child(feedback::skeleton(
                UiRect::new(a.left, a.top + 22.0, a.left + 180.0, a.top + 36.0),
                "gallery-skeleton-2",
            ))
    }));
    all.push(cell("Empty", |a| {
        display::empty(top(a, 200.0, 20.0), "Nothing to show")
    }));
    all.push(cell("Alert", |a| {
        group(a)
            .child(feedback::alert(
                top(a, 280.0, 52.0),
                Tone::Warning,
                "Unsaved changes",
                "Two files were not written.",
            ))
            .child(feedback::alert(
                UiRect::new(a.left, a.top + 60.0, a.left + 280.0, a.top + 112.0),
                Tone::Error,
                "Build failed",
                "See the output panel.",
            ))
            .child(feedback::alert(
                UiRect::new(a.left, a.top + 120.0, a.left + 280.0, a.top + 172.0),
                Tone::Info,
                "Update ready",
                "Restart to apply it.",
            ))
    }));

    // Layout.
    all.push(cell("Separator", |a| divider::bottom(top(a, 260.0, 20.0))));
    all.push(cell("Scroll Area", |a| {
        navigation::scroll_area(top(a, 240.0, 100.0), 240.0, 40.0, quiet(), |r| {
            let mut root = group(r);
            for n in 0..10 {
                let at = r.top + 24.0 * n as f32;
                root = root.child(text(
                    UiRect::new(r.left, at, r.right, at + 24.0),
                    format!("Line {}", n + 1),
                    theme::sans(theme::c().text_soft, 12.0),
                ));
            }
            root
        })
    }));
    all.push(cell("Resizable", |a| {
        let pane = |label: &'static str| {
            move |r: UiRect| {
                text(
                    r.inflate(-8.0, -8.0),
                    label,
                    theme::sans(theme::c().text_soft, 12.0),
                )
                .into()
            }
        };
        navigation::resizable(
            top(a, 260.0, 100.0),
            0.4,
            quiet(),
            pane("Tree"),
            pane("Editor"),
        )
    }));
    all.push(cell("Sidebar", |a| {
        navigation::sidebar(
            top(a, 150.0, 150.0),
            &[
                ("open-file", "Files"),
                ("search", "Search"),
                ("info", "About"),
            ],
            0,
            true,
            quiet(),
            quiet(),
        )
    }));
    all.push(cell("Navigation Menu", |a| {
        navigation::navigation_menu(top(a, 260.0, 150.0), &MENUS, Some(0), quiet(), quiet())
    }));
    all.push(cell("Menubar", |a| {
        navigation::menubar(top(a, 260.0, 150.0), &MENUS, Some(1), quiet(), quiet())
    }));
    all.push(cell("Pagination", |a| {
        navigation::pagination(top(a, 280.0, 24.0), 4, 10, quiet())
    }));
    all.push(cell("Direction", |a| {
        let area = top(a, 260.0, 60.0);
        let first = UiRect::new(area.left, area.top, area.left + 70.0, area.top + 26.0);
        let mut root = group(area);
        for (n, direction) in [Direction::LeftToRight, Direction::RightToLeft]
            .into_iter()
            .enumerate()
        {
            let slot = direction.place(area, first);
            let slot = UiRect::new(
                slot.left,
                slot.top + 32.0 * n as f32,
                slot.right,
                slot.bottom + 32.0 * n as f32,
            );
            root = root.child(
                button::text(slot, "Start", button::Kind::Secondary)
                    .key(format!("direction-{n}"))
                    .on_click(|_| {}),
            );
        }
        root
    }));
    all
}

fn render_sheet(first: usize, count: usize, write: Option<&std::path::Path>) -> usize {
    let size = (
        CELL.0 * COLUMNS as f32,
        CELL.1 * PER_SHEET.div_ceil(COLUMNS) as f32,
    );
    let viewport = UiRect::new(0.0, 0.0, size.0, size.1);
    let context = ApplicationContext::empty(Default::default());
    let _text = crate::ui::test_support::install_text_environment(&context);
    context
        .resources()
        .provide(IconRegistration(Arc::new(crate::app::svg_icons())));
    let all = Arc::new(entries());
    let view: AppView = Arc::new(move |cx| {
        let fields = cx.state_with(|| Fields {
            one: InputState::new("loog"),
            many: InputState::new("First line\nSecond line"),
        });
        let base = cx.use_stable_id();
        let c = theme::c();
        let mut root = panel(viewport, VisualStyle::filled(c.bg));
        for (at, (name, draw)) in all.iter().enumerate().skip(first).take(count) {
            let slot = at - first;
            let left = CELL.0 * (slot % COLUMNS) as f32;
            let top = CELL.1 * (slot / COLUMNS) as f32;
            let cell = UiRect::new(left, top, left + CELL.0, top + CELL.1);
            let area = UiRect::new(
                cell.left + 16.0,
                cell.top + 30.0,
                cell.right - 16.0,
                cell.bottom - 8.0,
            );
            let id = UiId::owned(format!("{base:?}-{at}"));
            let focus = cx.focus_handle(id.clone());
            root = root
                .child(text(
                    UiRect::new(
                        cell.left + 16.0,
                        cell.top + 8.0,
                        cell.right,
                        cell.top + 24.0,
                    ),
                    *name,
                    theme::mono(c.text_dim, theme::SMALL),
                ))
                .child(divider::bottom(cell))
                .child(divider::right(cell))
                .child(draw(area, &fields, id, focus));
        }
        root
    });
    let scale = UiScale::new(SCALE);
    let (width, height) = ((size.0 * SCALE) as usize, (size.1 * SCALE) as usize);
    let mut session = UiSession::new();
    session.render_view(&view, viewport, scale);
    let announced = session
        .tree()
        .nodes()
        .iter()
        .filter(|node| {
            node.semantics
                .as_ref()
                .is_some_and(|s| s.role != SemanticRole::Generic)
        })
        .count();
    if let Some(path) = write {
        let frame = FrameInfo::new(
            PhysicalRect::new(0, 0, width as i32, height as i32),
            &[],
            scale,
            FrameReason::SceneChange,
            true,
        );
        let mut surface = crate::ui::test_support::TestSurface::new(usize::MAX);
        lgui::assets::backend::with_render_resources(
            &context,
            lgui::RenderResources::new(),
            || surface.draw(&session.tree().scene().project_to_physical(scale), &frame),
        )
        .unwrap();
        let mut pixels = surface.pixels().to_vec();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        image::save_buffer(
            path,
            &pixels,
            width as u32,
            height as u32,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    announced
}

#[test]
fn every_checklist_component_renders() {
    assert_eq!(entries().len(), 60);
    let out = std::env::var_os("LOOG_GALLERY_OUT").map(std::path::PathBuf::from);
    for sheet in 0..3 {
        let path = out
            .as_ref()
            .map(|dir| dir.join(format!("components-{}.png", sheet + 1)));
        assert!(render_sheet(sheet * PER_SHEET, PER_SHEET, path.as_deref()) > PER_SHEET);
    }
}
