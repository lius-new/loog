use super::*;
use crate::ui::chrome::{FileStatus, NoteLevel, StatusNote};
use lgui::{
    application::{AppView, ApplicationContext},
    core::{InputEvent, Point, PointerButton, PointerData, UiScale},
    session::UiSession,
};
use std::sync::{Arc, Mutex};

fn click(session: &mut UiSession, context: &ApplicationContext, x: f32, y: f32) {
    let pointer = PointerData::mouse(Point::new(x, y));
    for input in [
        InputEvent::PointerDown {
            pointer,
            button: PointerButton::Left,
        },
        InputEvent::PointerUp {
            pointer,
            button: PointerButton::Left,
        },
    ] {
        let output = session.handle_input(input);
        session.dispatch_output(
            output,
            context,
            &lgui::window::WindowId::new("statusbar-hit-test"),
        );
    }
}

/// An extension's entry of a mark and a name, placed before the language, takes the room its
/// parts need and stays clear of the language.
#[test]
fn an_extension_entry_with_a_mark_and_a_name_sits_clear_of_the_language() {
    use crate::features::extensions::ui::{Attachment, Kind, Node, Origin, Properties, Relation};
    let part = |node: u64, id: &str, kind: Kind, text: &str, width: Option<f32>| {
        Arc::new(Node {
            origin: Origin {
                owner: "acme.remote".into(),
                session: 1,
                generation: 1,
                node,
                id: id.into(),
            },
            attachment: Attachment::Detached,
            properties: Properties {
                id: id.into(),
                kind,
                text: Some(text.into()),
                icon: (kind == Kind::Icon).then(|| "svg-path:24x24:M12,2L2,22H22Z".into()),
                foreground: Some(0xfff4f4f5),
                background: None,
                width,
                height: Some(22.0),
                padding: 0.0,
                gap: 4.0,
                visible: true,
                label: None,
                cursor: None,
                style: Default::default(),
                control: None,
                list: Default::default(),
            },
            motion: Default::default(),
            children: vec![],
        })
    };
    let mut entry = (*part(1, "entry", Kind::Block, "", None)).clone();
    entry.attachment = Attachment::Relative {
        target: "statusbar.start".into(),
        relation: Relation::Before,
        order: 0,
    };
    entry.properties.background = Some(0xff6366f1);
    entry.children = vec![
        part(2, "lead", Kind::Block, "", Some(6.0)),
        part(3, "icon", Kind::Icon, "", Some(14.0)),
        part(4, "host", Kind::Text, "root@141.11.91.114", None),
        part(5, "trail", Kind::Block, "", Some(6.0)),
    ];
    let widgets = vec![Arc::new(entry)];
    let rect = UiRect::new(0.0, 0.0, 1000.0, 22.0);
    let lang = crate::domain::language::builtin("rust");
    // The entry leads the right side: before the language services item when there is one,
    // before the cursor otherwise, and still shown when no file is open.
    for (service, file, first) in [
        (
            Some(ServiceState::Ready),
            true,
            "statusbar.language-services",
        ),
        (None, true, "statusbar.cursor-position"),
        (None, false, ""),
    ] {
        let frame = StatusFrame {
            extension_widgets: Vec::new(),
            pending: Vec::new(),
            vim: None,
            file: file.then(|| FileStatus {
                indent: "Spaces: 2".into(),
                line_ending: "LF".into(),
                encoding: "UTF-8".into(),
                lang: lang.clone(),
                missing: false,
                read_only: false,
                cursor: Some((0, 0)),
                is_diff: false,
                show_language_badge: true,
            }),
            language: Vec::new(),
            language_services: service,
            problems: None,
            notification_bell: true,
        };
        let binding = StatusBinding::new(move || frame.clone(), |_| {});
        let roots = widgets.clone();
        let view: AppView = Arc::new(move |_| {
            lgui::core::group(rect)
                .child(render(rect, binding.clone()))
                .child(crate::ui::extension_widgets::layer(
                    rect,
                    roots.clone(),
                    Arc::new(|_, _| {}),
                ))
        });
        let context = ApplicationContext::empty(Default::default());
        let _fonts = crate::ui::test_support::install_text_environment(&context);
        let mut session = UiSession::new();
        session.render_view(&view, rect, UiScale::ONE);
        let bounds = |id: &str| session.tree().public_node(id).map(|node| node.bounds);
        let entry = bounds(&widgets[0].origin.public_id())
            .unwrap_or_else(|| panic!("the entry is missing ({first})"));
        assert!(entry.width() > 100.0, "{first}: entry {entry:?}");
        assert!(
            entry.right <= rect.right,
            "{first}: entry {entry:?} leaves the bar"
        );
        if !first.is_empty() {
            let next = bounds(first).unwrap();
            assert!(
                entry.right <= next.left,
                "{first}: entry {entry:?} next {next:?}"
            );
        }
    }
}

#[test]
fn preview_statusbar_right_mount_lays_out_and_dispatches_native_clicks() {
    use crate::features::extensions::ui::{
        Attachment, Kind, Node, Origin, Payload, Properties, Relation,
    };
    use std::sync::atomic::{AtomicBool, Ordering};

    let rect = UiRect::new(0.0, 0.0, 800.0, 24.0);
    let frame = StatusFrame {
        extension_widgets: Vec::new(),
        pending: Vec::new(),
        vim: None,
        file: Some(FileStatus {
            line_ending: String::new(),
            indent: String::new(),
            encoding: String::new(),
            lang: crate::domain::language::builtin(crate::domain::language::PLAIN_TEXT),
            missing: false,
            read_only: false,
            cursor: None,
            is_diff: false,
            show_language_badge: false,
        }),
        language: Vec::new(),
        language_services: None,
        problems: None,
        notification_bell: true,
    };
    let binding = StatusBinding::new(move || frame.clone(), |_| {});
    let origin = Origin {
        owner: "sample".into(),
        session: 1,
        generation: 1,
        node: 1,
        id: "action".into(),
    };
    let public_id = origin.public_id();
    let button = Arc::new(Node {
        origin: origin.clone(),
        attachment: Attachment::Relative {
            target: "statusbar.right".into(),
            relation: Relation::Append,
            order: 0,
        },
        properties: Properties {
            id: "action".into(),
            kind: Kind::Button,
            text: Some("Action".into()),
            icon: None,
            foreground: None,
            background: None,
            width: Some(64.0),
            height: Some(rect.height()),
            padding: 0.0,
            gap: 0.0,
            visible: true,
            label: None,
            cursor: None,
            style: Default::default(),
            control: None,
            list: Default::default(),
        },
        motion: Default::default(),
        children: Vec::new(),
    });
    let clicked = Arc::new(AtomicBool::new(false));
    let received = clicked.clone();
    let view: AppView = Arc::new(move |_| {
        let (received, origin) = (received.clone(), origin.clone());
        lgui::core::group(rect)
            .child(render(rect, binding.clone()))
            .child(crate::ui::extension_widgets::layer(
                rect,
                vec![button.clone()],
                Arc::new(move |source, event| {
                    if source == origin && event == Payload::Click {
                        received.store(true, Ordering::Relaxed);
                    }
                }),
            ))
    });
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = UiSession::new();
    session.render_view(&view, rect, UiScale::ONE);
    let bounds = session.tree().public_node(&public_id).unwrap().bounds;
    assert!(
        session
            .tree()
            .public_node("statusbar.highlighting")
            .is_none()
    );
    assert!(
        bounds.width() >= 63.0
            && bounds.left > 650.0
            && bounds.right <= rect.right - crate::ui::notifications::BELL_W,
        "button bounds {bounds:?}, status bar right region {:?}",
        session
            .tree()
            .public_node("statusbar.right")
            .map(|node| node.bounds)
    );
    click(
        &mut session,
        &context,
        (bounds.left + bounds.right) / 2.0,
        12.0,
    );
    assert!(clicked.load(Ordering::Relaxed));
}

#[test]
fn native_file_controls_keep_their_click_targets() {
    for width in [500.0, 1000.0] {
        let rect = UiRect::new(0.0, 0.0, width, 28.0);
        let lang = crate::domain::language::builtin("rust");
        use crate::features::extensions::ui::{
            Attachment, Kind, Node, Origin, Properties, Relation,
        };
        let widgets: Vec<_> = ["go", "rust", "typescript"]
            .into_iter()
            .map(|owner| {
                Arc::new(Node {
                    origin: Origin {
                        owner: owner.into(),
                        session: 1,
                        generation: 1,
                        node: 1,
                        id: "status".into(),
                    },
                    attachment: Attachment::Relative {
                        target: "statusbar.cursor-position".into(),
                        relation: Relation::Before,
                        order: 100,
                    },
                    properties: Properties {
                        id: "status".into(),
                        kind: Kind::Block,
                        text: None,
                        icon: None,
                        foreground: None,
                        background: Some(0x246842),
                        width: Some(220.0),
                        height: Some(28.0),
                        padding: 0.0,
                        gap: 0.0,
                        visible: true,
                        label: Some(owner.into()),
                        cursor: None,
                        style: Default::default(),
                        control: None,
                        list: Default::default(),
                    },
                    motion: Default::default(),
                    children: vec![],
                })
            })
            .collect();
        let frame = StatusFrame {
            extension_widgets: widgets.clone(),
            pending: Vec::new(),
            vim: None,
            file: Some(FileStatus {
                indent: "Spaces: 2".into(),
                line_ending: "LF".into(),
                encoding: "UTF-8".into(),
                lang: lang.clone(),
                missing: false,
                read_only: false,
                cursor: Some((0, 0)),
                is_diff: false,
                show_language_badge: true,
            }),
            language: vec![StatusNote {
                text: "2 diagnostics".into(),
                level: NoteLevel::Warning,
            }],
            language_services: None,
            problems: None,
            notification_bell: true,
        };
        let commands = Arc::new(Mutex::new(Vec::new()));
        let seen = commands.clone();
        let snapshot = frame.clone();
        let binding = StatusBinding::new(
            move || snapshot.clone(),
            move |command| {
                seen.lock().unwrap().push(match command {
                    StatusCommand::ExtensionWidget { .. } => "extension",
                    StatusCommand::HighlightMenu => "highlighting",
                    StatusCommand::LanguageServices => "language services",
                    StatusCommand::Problems => "problems",
                    StatusCommand::Encoding => "encoding",
                    StatusCommand::LineEnding => "ending",
                    StatusCommand::Indent => "indent",
                });
            },
        );
        let roots = widgets.clone();
        let view: AppView = Arc::new(move |_| {
            lgui::core::group(rect)
                .child(render(rect, binding.clone()))
                .child(crate::ui::extension_widgets::layer(
                    rect,
                    roots.clone(),
                    Arc::new(|_, _| {}),
                ))
        });
        let context = ApplicationContext::empty(Default::default());
        let _fonts = crate::ui::test_support::install_text_environment(&context);
        let mut session = UiSession::new();
        session.render_view(&view, rect, UiScale::ONE);
        let cursor = session
            .tree()
            .public_node("statusbar.cursor-position")
            .unwrap()
            .bounds;
        for widget in widgets {
            let bounds = session
                .tree()
                .public_node(&widget.origin.public_id())
                .unwrap()
                .bounds;
            assert!(
                bounds.right <= cursor.left,
                "extension overlapped cursor at window width {width}"
            );
            assert!(
                bounds.left >= 0.0,
                "extension escaped the status bar at window width {width}"
            );
        }
        for label in ["2 diagnostics", "Ln 1, Col 1"] {
            let bounds = session
                .tree()
                .nodes()
                .iter()
                .find(|node| node.text.as_deref() == Some(label))
                .unwrap()
                .paint_bounds;
            click(
                &mut session,
                &context,
                (bounds.left + bounds.right) / 2.0,
                14.0,
            );
            assert!(
                commands.lock().unwrap().is_empty(),
                "{label} opened a panel"
            );
        }
        // The language badge opens the highlight panel.
        let badge = session
            .tree()
            .nodes()
            .iter()
            .find(|node| node.text.as_deref() == Some(lang.badge()))
            .unwrap()
            .paint_bounds;
        let badge_point = Point::new((badge.left + badge.right) / 2.0, 14.0);
        assert_eq!(
            session.tree().hit_test(badge_point).map(|hit| hit.id),
            session
                .tree()
                .nodes()
                .iter()
                .find(|node| node.public_id.as_deref() == Some("statusbar.highlighting"))
                .map(|node| node.id.clone()),
            "badge bounds: {badge:?}; public node: {:?}",
            session.tree().public_node("statusbar.highlighting")
        );
        click(
            &mut session,
            &context,
            (badge.left + badge.right) / 2.0,
            14.0,
        );
        assert_eq!(
            commands.lock().unwrap().drain(..).collect::<Vec<_>>(),
            ["highlighting"]
        );
        for (ending, expected) in [(true, "ending"), (false, "indent")] {
            let bounds = editing_anchor(rect, &frame, ending).unwrap();
            click(
                &mut session,
                &context,
                (bounds.left + bounds.right) / 2.0,
                14.0,
            );
            assert_eq!(*commands.lock().unwrap(), [expected]);
            commands.lock().unwrap().clear();
        }
        let bounds = session
            .tree()
            .nodes()
            .iter()
            .find(|node| node.text.as_deref() == Some("UTF-8"))
            .unwrap()
            .paint_bounds;
        click(
            &mut session,
            &context,
            (bounds.left + bounds.right) / 2.0,
            14.0,
        );
        assert_eq!(*commands.lock().unwrap(), ["encoding"]);
        commands.lock().unwrap().clear();
        click(&mut session, &context, 2.0, 14.0);
        assert!(commands.lock().unwrap().is_empty());
    }
}

/// The block a language client draws: a white mark with an icon, then a solid
/// state block holding spacers and the text. It must be as wide as its text.
#[test]
fn an_extension_block_is_as_wide_as_its_text() {
    use crate::features::extensions::ui::{Attachment, Kind, Node, Origin, Properties, Relation};
    let build = |id: &'static str,
                 kind: Kind,
                 edit: &dyn Fn(&mut Properties),
                 children: Vec<Arc<Node>>,
                 attachment: Attachment| {
        let mut properties = Properties {
            id: id.into(),
            kind,
            text: None,
            icon: None,
            foreground: None,
            background: None,
            width: None,
            height: Some(24.0),
            padding: 0.0,
            gap: 0.0,
            visible: true,
            label: None,
            cursor: None,
            style: Default::default(),
            control: None,
            list: Default::default(),
        };
        edit(&mut properties);
        Arc::new(Node {
            origin: Origin {
                owner: "probe".into(),
                session: 1,
                generation: 1,
                node: 1,
                id: id.into(),
            },
            attachment,
            properties,
            motion: Default::default(),
            children,
        })
    };
    let spacer = |id: &'static str, width: f32| {
        build(
            id,
            Kind::Text,
            &|p| {
                p.text = Some(String::new());
                p.width = Some(width);
            },
            vec![],
            Attachment::Legacy,
        )
    };
    let icon = build(
        "icon",
        Kind::Icon,
        &|p| {
            p.icon = Some("sync".into());
            p.foreground = Some(0x818cf8);
            p.width = Some(14.0);
            p.height = Some(14.0);
        },
        vec![],
        Attachment::Legacy,
    );
    let mark = build(
        "mark",
        Kind::Row,
        &|p| {
            p.background = Some(0xffffff);
            p.padding = 5.0;
        },
        vec![icon],
        Attachment::Legacy,
    );
    let labeled = |words: &str| {
        build(
            "text",
            Kind::Text,
            &|p| {
                p.text = Some(words.into());
                p.foreground = Some(0xffffff);
            },
            vec![],
            Attachment::Legacy,
        )
    };
    let make_root = |children: Vec<Arc<Node>>| {
        let state = build(
            "state",
            Kind::Row,
            &|p| p.background = Some(0x818cf8),
            children,
            Attachment::Legacy,
        );
        build(
            "root",
            Kind::Row,
            &|_| {},
            vec![mark.clone(), state],
            Attachment::Relative {
                target: "statusbar.cursor-position".into(),
                relation: Relation::Before,
                order: 100,
            },
        )
    };
    let with = |words: &str| {
        make_root(vec![
            spacer("lead", 10.0),
            labeled(words),
            spacer("trail", 10.0),
        ])
    };
    let frame = StatusFrame {
        extension_widgets: Vec::new(),
        pending: Vec::new(),
        vim: None,
        file: Some(FileStatus {
            indent: "Spaces: 2".into(),
            line_ending: "LF".into(),
            encoding: "UTF-8".into(),
            lang: crate::domain::language::builtin("rust"),
            missing: false,
            read_only: false,
            cursor: Some((0, 0)),
            is_diff: false,
            show_language_badge: true,
        }),
        // A long note on the left leaves the right side little room.
        language: vec![StatusNote {
            text: "Rust syntax is available".into(),
            level: NoteLevel::Quiet,
        }],
        language_services: None,
        problems: None,
        notification_bell: true,
    };
    let binding = StatusBinding::new(move || frame.clone(), |_| {});
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    // The widths of the text and of the whole block in a bar `width` wide.
    let widths = |width: f32, words: &str| {
        let rect = UiRect::new(0.0, 0.0, width, 28.0);
        let roots = vec![with(words)];
        let binding = binding.clone();
        let view: AppView = Arc::new(move |_| {
            lgui::core::group(rect)
                .child(render(rect, binding.clone()))
                .child(crate::ui::extension_widgets::layer(
                    rect,
                    roots.clone(),
                    Arc::new(|_, _| {}),
                ))
        });
        let mut session = UiSession::new();
        session.render_view(&view, rect, UiScale::ONE);
        let width_of = |id: &str| {
            let bounds = session
                .tree()
                .public_node(&format!("ext.5:probe.1.1.{id}"))
                .unwrap()
                .bounds;
            bounds.right - bounds.left
        };
        (width_of("text"), width_of("root"))
    };
    for words in [
        "Language: Ready",
        "Language: Working",
        "Language: Stopped",
        "Language: Error",
    ] {
        let (natural_text, natural_block) = widths(1000.0, words);
        // Only the shaped advance belongs to layout; paragraph paint slack
        // must not inflate the text slot or the gap to its neighbour.
        assert!(
            (natural_text - measure(words, 400)).abs() < 0.5,
            "{words}: the layout box is {natural_text} wide, the shaped text needs {}",
            measure(words, 400)
        );
        // Short of room, the block keeps the width its text needs.
        let (text, block) = widths(440.0, words);
        assert!(
            (text - natural_text).abs() < 0.5 && (block - natural_block).abs() < 0.5,
            "{words}: text {text} of {natural_text}, block {block} of {natural_block}"
        );
    }
}

/// The icon of the language block turns inside the real bar, among its native items.
#[test]
fn a_turning_icon_in_the_bar_is_drawn_whole_in_every_frame() {
    use crate::features::extensions::motion::{Animation, Ease, Motion, Prop, Track};
    use crate::features::extensions::ui::{Attachment, Kind, Node, Origin, Properties, Relation};
    use crate::ui::test_support::TestSurface;
    use lgui::assets::RenderResources;
    use lgui::core::PhysicalRect;
    use lgui::renderer::{FrameInfo, FrameReason};
    use std::sync::Mutex;
    let build = |id: &'static str,
                 kind: Kind,
                 edit: &dyn Fn(&mut Properties),
                 motion: Motion,
                 children: Vec<Arc<Node>>,
                 attachment: Attachment| {
        let mut properties = Properties {
            id: id.into(),
            kind,
            text: None,
            icon: None,
            foreground: None,
            background: None,
            width: None,
            height: Some(24.0),
            padding: 0.0,
            gap: 0.0,
            visible: true,
            label: None,
            cursor: None,
            style: Default::default(),
            control: None,
            list: Default::default(),
        };
        edit(&mut properties);
        Arc::new(Node {
            origin: Origin {
                owner: "probe".into(),
                session: 1,
                generation: 1,
                node: 1,
                id: id.into(),
            },
            attachment,
            properties,
            motion,
            children,
        })
    };
    let turning = Motion {
        revision: 1,
        animation: Some((
            1,
            Arc::new(Animation {
                tracks: vec![Track {
                    prop: Prop::Rotation,
                    keys: vec![(0.0, 0.0), (1.0, 360.0)],
                    ease: Ease::Linear,
                }],
                duration_ms: 900,
                delay_ms: 0,
                iterations: None,
                alternate: false,
                hold: false,
            }),
        )),
        ..Default::default()
    };
    let icon = build(
        "icon",
        Kind::Icon,
        &|p| {
            p.icon = Some("sync".into());
            p.foreground = Some(0x818cf8);
            p.width = Some(14.0);
            p.height = Some(14.0);
        },
        turning,
        vec![],
        Attachment::Legacy,
    );
    let label = build(
        "text",
        Kind::Text,
        &|p| {
            p.text = Some("Language: Working".into());
            p.foreground = Some(0xffffff);
        },
        Motion::default(),
        vec![],
        Attachment::Legacy,
    );
    let space = |id, width| {
        build(
            id,
            Kind::Text,
            &|p| {
                p.width = Some(width);
                p.text = Some(String::new());
            },
            Motion::default(),
            vec![],
            Attachment::Legacy,
        )
    };
    let root = build(
        "root",
        Kind::Row,
        &|p| p.background = Some(0xffffff),
        Motion::default(),
        // Match the actual clients' flat 24px status row.
        vec![
            space("leading", 10.0),
            icon,
            space("gap", 6.0),
            label,
            space("trailing", 0.0),
        ],
        Attachment::Shared {
            key: "example.state.v1".into(),
            contexts: None,
            priority: 10,
            placement: Box::new(Attachment::Relative {
                target: "statusbar.cursor-position".into(),
                relation: Relation::Before,
                order: 100,
            }),
        },
    );
    let (width, height) = (700_u32, 28_u32);
    let rect = UiRect::new(0.0, 0.0, width as f32, height as f32);
    let frame = StatusFrame {
        extension_widgets: Vec::new(),
        pending: Vec::new(),
        vim: None,
        file: Some(FileStatus {
            indent: "Spaces: 2".into(),
            line_ending: "LF".into(),
            encoding: "UTF-8".into(),
            lang: crate::domain::language::builtin("rust"),
            missing: false,
            read_only: false,
            cursor: Some((39, 24)),
            is_diff: false,
            show_language_badge: true,
        }),
        language: Vec::new(),
        language_services: None,
        problems: None,
        notification_bell: true,
    };
    let binding = StatusBinding::new(move || frame.clone(), |_| {});
    let roots = Arc::new(Mutex::new(vec![root]));
    let read = roots.clone();
    let view: AppView = Arc::new(move |_| {
        let binding = binding.clone();
        lgui::core::component(read.lock().unwrap().clone(), move |_, roots| {
            lgui::core::group(rect).child(render(rect, binding)).child(
                crate::ui::extension_widgets::layer(rect, roots.clone(), Arc::new(|_, _| {})),
            )
        })
    });
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    context
        .resources()
        .provide(lgui::icons::IconRegistration(Arc::new(
            lgui::icons::SvgIconRegistry::new().with_icon("sync", icondata::VsSync),
        )));
    // Displays are scaled, and frames are not all as long as the nominal one.
    for factor in [1.0_f32, 1.25, 1.5, 2.0] {
        let scale = UiScale::new(factor);
        let (pw, ph) = (
            (width as f32 * factor).ceil() as u32,
            (height as f32 * factor).ceil() as u32,
        );
        let mut session = UiSession::new();
        let mut commit = session.render_view(&view, rect, scale);
        let viewport = PhysicalRect::new(0, 0, pw as i32, ph as i32);
        let mut incremental = TestSurface::new_opaque(64 << 20);
        let mut whole = TestSurface::new_opaque(64 << 20);
        let mut damage = vec![viewport];
        let (mut differing, mut shown) = (Vec::new(), Vec::new());
        let mut angles = Vec::new();
        for index in 0..130_u32 {
            if index > 0 {
                let elapsed = [16.0, 17.0, 36.0, 16.0, 45.0][index as usize % 5];
                let output = session.advance(elapsed);
                if let Some(bounds) = output.dirty_bounds {
                    session.invalidations_mut().invalidate_rect(bounds);
                }
                // Idle animation first, then progress, then pointer activity, then idle again.
                if (30..60).contains(&index) {
                    let mut next = (*roots.lock().unwrap()[0]).clone();
                    let mut text = (*next.children[3]).clone();
                    text.properties.text = Some(format!("Language: Indexing {} files", index * 37));
                    next.children[3] = Arc::new(text);
                    *roots.lock().unwrap() = vec![Arc::new(next)];
                }
                if (60..90).contains(&index) {
                    let icon = session
                        .tree()
                        .public_node("ext.5:probe.1.1.icon")
                        .unwrap()
                        .bounds;
                    let point = if index % 2 == 0 {
                        lgui::core::Point::new(icon.left + 7.0, icon.top + 7.0)
                    } else {
                        lgui::core::Point::new(1.0, 1.0)
                    };
                    let pointer = session.handle_input(lgui::core::InputEvent::PointerMove(
                        lgui::core::PointerData::mouse(point),
                    ));
                    if let Some(bounds) = pointer.dirty_bounds {
                        session.invalidations_mut().invalidate_rect(bounds);
                    }
                }
                commit = session.render_view(&view, rect, scale);
                let mut rects: Vec<UiRect> = commit.damage.dirty.rects().to_vec();
                rects.extend(output.dirty_bounds);
                damage = if commit.damage.dirty.is_full() {
                    vec![viewport]
                } else {
                    rects
                        .iter()
                        .map(|r| {
                            PhysicalRect::new(
                                (r.left * factor).floor() as i32,
                                (r.top * factor).floor() as i32,
                                (r.right * factor).ceil() as i32,
                                (r.bottom * factor).ceil() as i32,
                            )
                        })
                        .collect()
                };
            }
            angles.push(
                // The icon is the only composited layer in this view.
                session
                    .tree()
                    .nodes()
                    .iter()
                    .find_map(|node| node.compositing_layer)
                    .map(|layer| layer.transform.rotation_degrees_f32()),
            );
            let label = session
                .tree()
                .public_node("ext.5:probe.1.1.text")
                .unwrap()
                .bounds;
            let cursor = session
                .tree()
                .public_node("statusbar.cursor-position")
                .unwrap()
                .bounds;
            assert!(
                (cursor.left - label.right - GAP).abs() < 0.1,
                "scale {factor}, frame {index}: shared entry must use only the native gap"
            );
            let scene = commit.scene.project_to_physical(scale);
            let reference = session.tree().scene().project_to_physical(scale);
            let part = FrameInfo::new(
                viewport,
                &damage,
                scale,
                FrameReason::SceneChange,
                index == 0,
            );
            let all = [viewport];
            let full = FrameInfo::new(viewport, &all, scale, FrameReason::SceneChange, true);
            lgui::assets::backend::with_render_resources(&context, RenderResources::new(), || {
                incremental.draw(&scene, &part).expect("draw");
                whole.draw(&reference, &full).expect("draw");
            });
            differing.push(
                incremental
                    .pixels()
                    .iter()
                    .zip(whole.pixels())
                    .filter(|(a, b)| a != b)
                    .count(),
            );
            let mark = session
                .tree()
                .public_node("ext.5:probe.1.1.icon")
                .expect("the block is placed")
                .bounds
                .inflate(3.0, 3.0);
            let pixels = incremental.pixels();
            let (left, right) = ((mark.left * factor) as u32, (mark.right * factor) as u32);
            let (top, bottom) = ((mark.top * factor) as u32, (mark.bottom * factor) as u32);
            // How much ink the icon puts on the white mark, partial pixels included: it
            // is the same at every angle when the turned icon is resampled well.
            shown.push(
                (top..bottom)
                    .flat_map(|y| (left..right).map(move |x| (x, y)))
                    .map(|(x, y)| 255 - pixels[((y * pw + x) * 4 + 1) as usize] as usize)
                    .sum::<usize>(),
            );
        }
        assert!(
            differing.iter().all(|count| *count == 0),
            "scale {factor}: bytes differing from a full repaint, per frame: {differing:?}"
        );
        assert!(
            angles
                .windows(2)
                .all(|pair| pair[0].is_some() && pair[0] != pair[1]),
            "scale {factor}: the icon stopped turning; angle per frame: {angles:?}"
        );
        let (least, most) = (shown.iter().min().unwrap(), shown.iter().max().unwrap());
        assert!(
            *least * 10 >= *most * 6,
            "scale {factor}: the icon is not whole in every frame; pixels per frame: {shown:?}"
        );
    }
}

/// The three severities sit at the left end of the bar, and pressing any of them
/// asks for the Problems panel.
#[test]
fn the_problem_counts_show_at_the_left_and_open_the_problems_panel() {
    use crate::ui::chrome::ProblemCounts;
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let rect = UiRect::new(0.0, 0.0, 700.0, 28.0);
    let frame = StatusFrame {
        extension_widgets: Vec::new(),
        pending: Vec::new(),
        vim: None,
        file: None,
        language: Vec::new(),
        language_services: None,
        problems: Some(ProblemCounts {
            errors: 3,
            warnings: 12,
            infos: 0,
        }),
        notification_bell: true,
    };
    let commands = Arc::new(Mutex::new(Vec::new()));
    let seen = commands.clone();
    let binding = StatusBinding::new(
        move || frame.clone(),
        move |command| {
            if matches!(command, StatusCommand::Problems) {
                seen.lock().unwrap().push("problems");
            }
        },
    );
    let view: AppView = Arc::new(move |_| render(rect, binding.clone()));
    let mut session = UiSession::new();
    session.render_view(&view, rect, UiScale::ONE);
    let mut left = 0.0_f32;
    for (id, value) in [
        ("statusbar-problems-errors", "3"),
        ("statusbar-problems-warnings", "12"),
        ("statusbar-problems-infos", "0"),
    ] {
        let bounds = session
            .tree()
            .public_node(id)
            .unwrap_or_else(|| panic!("`{id}` is not drawn"))
            .bounds;
        assert!(bounds.left >= left, "{id} is out of order");
        assert!(bounds.left < 100.0, "{id} is not at the left end");
        left = bounds.right;
        assert!(
            session
                .tree()
                .nodes()
                .iter()
                .any(|node| node.text.as_deref() == Some(value)),
            "{id} shows no `{value}`"
        );
        commands.lock().unwrap().clear();
        click(
            &mut session,
            &context,
            (bounds.left + bounds.right) / 2.0,
            14.0,
        );
        assert_eq!(*commands.lock().unwrap(), ["problems"], "{id}");
    }
}

/// The language services item is the first of the bar's right side, says one phrase
/// for every service, and opens the panel when pressed.
#[test]
fn the_language_services_item_shows_the_shared_state_and_opens_the_panel() {
    use crate::features::language_services_menu::State;
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let rect = UiRect::new(0.0, 0.0, 700.0, 28.0);
    for (state, label) in [
        (State::Ready, "Language Services: Ready"),
        (State::Working, "Language Services: Working"),
        (State::Failed, "Language Services: Error"),
        (State::Idle, "Language Services: Idle"),
    ] {
        let frame = StatusFrame {
            extension_widgets: Vec::new(),
            pending: Vec::new(),
            vim: None,
            file: Some(FileStatus {
                indent: "Spaces: 2".into(),
                line_ending: "LF".into(),
                encoding: "UTF-8".into(),
                lang: crate::domain::language::builtin("rust"),
                missing: false,
                read_only: false,
                cursor: Some((0, 0)),
                is_diff: false,
                show_language_badge: true,
            }),
            language: Vec::new(),
            language_services: Some(state),
            problems: None,
            notification_bell: true,
        };
        let commands = Arc::new(Mutex::new(Vec::new()));
        let seen = commands.clone();
        let binding = StatusBinding::new(
            move || frame.clone(),
            move |command| {
                if matches!(command, StatusCommand::LanguageServices) {
                    seen.lock().unwrap().push("language services");
                }
            },
        );
        let view: AppView = Arc::new(move |_| render(rect, binding.clone()));
        let mut session = UiSession::new();
        session.render_view(&view, rect, UiScale::ONE);
        let text = session
            .tree()
            .nodes()
            .iter()
            .find(|node| node.text.as_deref() == Some(label))
            .unwrap_or_else(|| panic!("`{label}` is not drawn"))
            .paint_bounds;
        let cursor = session
            .tree()
            .nodes()
            .iter()
            .find(|node| node.text.as_deref() == Some("Ln 1, Col 1"))
            .unwrap()
            .paint_bounds;
        assert!(
            text.right <= cursor.left,
            "it comes before the cursor position"
        );
        click(&mut session, &context, (text.left + text.right) / 2.0, 14.0);
        assert_eq!(*commands.lock().unwrap(), ["language services"], "{label}");
    }
    // No service answers for the file: no item.
    let frame = StatusFrame {
        extension_widgets: Vec::new(),
        pending: Vec::new(),
        vim: None,
        file: None,
        language: Vec::new(),
        language_services: None,
        problems: None,
        notification_bell: true,
    };
    let binding = StatusBinding::new(move || frame.clone(), |_| {});
    let view: AppView = Arc::new(move |_| render(rect, binding.clone()));
    let mut session = UiSession::new();
    session.render_view(&view, rect, UiScale::ONE);
    assert!(session.tree().nodes().iter().all(|node| {
        !node
            .text
            .as_deref()
            .is_some_and(|text| text.starts_with("Language Services"))
    }));
}
