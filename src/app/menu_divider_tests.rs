use std::path::Path;
use std::sync::Arc;

use lgui::application::{AppView, ApplicationContext};
use lgui::core::{ScenePrimitive, UiScale};
use lgui::icons::IconRegistration;
use lgui::prelude::{Color, UiRect};
use lgui::renderer::{FrameInfo, FrameReason};
use lgui::session::UiSession;

use super::{action_menu, editing, state::AppState};
use crate::ui::{
    action_menu as menu, components::state_access::StateAccess, highlight_menu, theme,
};

fn syntax_frame() -> highlight_menu::Frame {
    let bash = highlight_menu::Row {
        extension: "loog.lang.bash".into(),
        name: "Bash".into(),
        text: "SH".into(),
        key: "bash".into(),
        note: "1 open file".into(),
        installing: false,
    };
    highlight_menu::Frame {
        recommended: vec![bash],
        more: [
            "C",
            "C#",
            "C++",
            "CMake",
            "Crystal",
            "CSS",
            "Dart",
            "Diff",
            "Dockerfile",
        ]
        .into_iter()
        .map(|name| highlight_menu::Row {
            extension: name.into(),
            name: name.into(),
            text: name.chars().take(2).collect(),
            key: name.into(),
            note: String::new(),
            installing: false,
        })
        .collect(),
        more_total: 44,
        more_open: true,
        registry_ready: true,
        ..Default::default()
    }
}

fn shadow_layer(commands: &[ScenePrimitive]) -> (UiRect, &[ScenePrimitive]) {
    commands
        .iter()
        .find_map(|command| match command {
            ScenePrimitive::CompositingLayer { rect, commands, .. } => {
                Some((*rect, commands.as_slice()))
            }
            _ => None,
        })
        .expect("the popup card must render into a compositing layer")
}

fn bgra(color: Color) -> [u8; 4] {
    let [_, red, green, blue] = color.0.to_be_bytes();
    [blue, green, red, 255]
}

fn check_rules(
    name: &str,
    view: AppView,
    viewport: UiRect,
    factor: f32,
    expected: usize,
    context: &ApplicationContext,
    preview: Option<&Path>,
) -> f32 {
    let scale = UiScale::new(factor);
    let mut session = UiSession::new();
    session.render_view(&view, viewport, scale);
    let scene = session.tree().scene();
    let (logical_layer, _) = shadow_layer(scene.commands());
    let phase = (logical_layer.top * factor).rem_euclid(1.0);
    let scene = scene.project_to_physical(scale);
    let (layer, commands) = shadow_layer(scene.commands());
    let palette = theme::c();
    let rules: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            ScenePrimitive::Rect { rect, style, .. }
                if style.fill == Some(palette.border)
                    && style.stroke.is_none()
                    && style.radius == 0.0 =>
            {
                Some(rect.translate(layer.left, layer.top))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        rules.len(),
        expected,
        "{name}, scale {factor}, phase {phase}"
    );

    let physical = scale.physical_rect(viewport);
    let frame = FrameInfo::new(physical, &[], scale, FrameReason::SceneChange, true);
    let mut surface = crate::ui::test_support::TestSurface::new(16 << 20);
    lgui::assets::backend::with_render_resources(context, lgui::RenderResources::new(), || {
        surface.draw(&scene, &frame)
    })
    .unwrap();

    let pixels = surface.pixels();
    let width = physical.width() as usize;
    let pixel = |x: usize, y: usize| -> [u8; 4] {
        let at = (y * width + x) * 4;
        pixels[at..at + 4].try_into().unwrap()
    };
    for (index, rule) in rules.iter().enumerate() {
        assert_eq!(
            [rule.height(), rule.top.fract()],
            [1.0, 0.0],
            "{name}, scale {factor}, layer phase {phase}, rule {index} {rule:?}"
        );
        let y = rule.top.round() as usize;
        // The ends of the syntax rules reach the card's side borders.
        let left = rule.left.ceil() as usize + 4;
        let right = rule.right.floor() as usize - 4;
        assert!(right > left, "{name}, rule {index} is too short");
        for x in left..right {
            assert_eq!(
                pixel(x, y),
                bgra(palette.border),
                "{name}, scale {factor}, layer phase {phase}, rule {index} {rule:?}, x {x}"
            );
        }
        // The middle is clear of the labels above and below the rule.
        let inset = (right - left) / 3;
        for x in left + inset..right - inset {
            assert_eq!(
                [pixel(x, y - 1), pixel(x, y + 1)],
                [bgra(palette.surface); 2],
                "{name}, scale {factor}, layer phase {phase}, rule {index} {rule:?}, x {x}"
            );
        }
    }

    if let Some(directory) = preview
        && factor == 0.8
        && (phase - 0.6).abs() < 0.001
    {
        let mut rgba = pixels.to_vec();
        for bgra in rgba.chunks_exact_mut(4) {
            bgra.swap(0, 2);
        }
        let image = image::RgbaImage::from_raw(width as u32, physical.height() as u32, rgba)
            .expect("surface pixel dimensions");
        image::imageops::crop_imm(
            &image,
            layer.left as u32,
            layer.top as u32,
            layer.width() as u32,
            layer.height() as u32,
        )
        .to_image()
        .save(directory.join(format!("{name}-80.png")))
        .unwrap();
    }
    phase
}

#[test]
fn the_four_shadowed_menus_draw_one_physical_pixel_per_divider() {
    let mut app = AppState::new();
    let folders: Vec<_> = ["loog", "todos", "RN-app", "gnsites"]
        .map(|name| Path::new("workspaces").join(name))
        .into();
    app.explorer.model.restore(folders[..3].to_vec(), folders);
    app.workspace
        .open_path("main.go".into(), "package main\n".into());
    let state = super::test_support::live(app);
    let app = state.get();
    let cases = [
        (
            "workspace",
            menu::Placement::Below,
            action_menu::items(&state, &app, action_menu::Kind::Project),
            1,
        ),
        (
            "manage",
            menu::Placement::Above,
            action_menu::items(&state, &app, action_menu::Kind::Manage),
            1,
        ),
        (
            "indentation",
            menu::Placement::AboveEnd,
            editing::items(&app, app.workspace.active().unwrap(), editing::Menu::Indent),
            2,
        ),
    ];
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    context
        .resources()
        .provide(IconRegistration(Arc::new(super::svg_icons())));
    let preview = std::env::var_os("LOOG_DIVIDER_PREVIEW_DIR").map(std::path::PathBuf::from);
    if let Some(directory) = &preview {
        std::fs::create_dir_all(directory).unwrap();
    }

    for factor in [0.8, 1.0, 1.25, 1.5, 1.75, 2.0] {
        let mut phases = [[0.0; 5]; 4];
        // `position` indexes the second axis of several rows, not one slice.
        #[allow(clippy::needless_range_loop)]
        for position in 0..5 {
            let n = position as f32;
            let viewport = UiRect::new(0.0, 0.0, 640.0, 700.0 + n * 8.0);
            for (index, (name, placement, items, count)) in cases.iter().enumerate() {
                let placement = *placement;
                let y = if placement == menu::Placement::Below {
                    30.0 + n
                } else {
                    viewport.bottom - 32.0 + n
                };
                let anchor = UiRect::new(272.0 + n, y, 308.0 + n, y + 24.0);
                let items = items.clone();
                let view: AppView = Arc::new(move |_| {
                    menu::render(
                        viewport,
                        anchor,
                        placement,
                        items.clone(),
                        None,
                        Arc::new(|_| {}),
                    )
                });
                phases[index][position] = check_rules(
                    name,
                    view,
                    viewport,
                    factor,
                    *count,
                    &context,
                    preview.as_deref(),
                );
            }
            let frame = syntax_frame();
            let view: AppView = Arc::new(move |cx| {
                let input = cx.state_with(Default::default);
                let id = cx.use_stable_id();
                let focus = cx.focus_handle(id.clone());
                let frame = frame.clone();
                let binding = highlight_menu::Binding::new(
                    StateAccess::from(input),
                    move || frame.clone(),
                    |_| {},
                );
                highlight_menu::render(viewport, binding, focus, id)
            });
            phases[3][position] = check_rules(
                "syntax",
                view,
                viewport,
                factor,
                4,
                &context,
                preview.as_deref(),
            );
        }
        // Changing position must really move the shadow's origin across device pixels.
        if factor.fract() != 0.0 {
            let names = cases.iter().map(|(name, ..)| *name).chain(["syntax"]);
            for (name, offsets) in names.zip(phases) {
                assert!(
                    offsets
                        .iter()
                        .any(|&phase| (phase - offsets[0]).abs() > 0.1),
                    "{name}, scale {factor}, layer phases {offsets:?}"
                );
                if factor == 0.8 {
                    assert!(
                        offsets.iter().any(|&phase| (phase - 0.6).abs() < 0.001),
                        "{name}, scale {factor}, layer phases {offsets:?}"
                    );
                }
            }
        }
    }
}
