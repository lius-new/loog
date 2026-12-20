//! Opt-in benchmark: scrolling the Keymap page with a very large keymap.
//!
//! The bindings are generated; nothing is read from or written to the user's
//! keymap file. Run with
//! `cargo test --lib keymap_scroll_benchmark -- --ignored --nocapture`.
use super::{context::AppContext, state::AppState};
use crate::{
    app::test_support::UiTasks,
    features::keys::{
        actions::{ACTIONS, Action},
        active,
        chord::Keystroke,
        rules::{Layer, ScopeSpec},
    },
    ui::keymap_binding::Command,
};
use lgui::{
    application::{AppView, ApplicationContext},
    core::{UiId, UiScale},
    prelude::UiRect,
    session::UiSession,
};
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

/// Row height of the page, which `keymap_page` keeps private.
const ROW_H: f32 = 28.0;

/// A user layer of `count` bindings, each with a distinct two-chord sequence.
fn generated_layer(count: usize) -> Layer {
    let mut chords = Vec::new();
    for modifiers in [
        "ctrl",
        "alt",
        "shift",
        "ctrl+alt",
        "ctrl+shift",
        "alt+shift",
        "ctrl+alt+shift",
    ] {
        for key in "abcdefghijklmnopqrstuvwxyz0123456789".chars() {
            chords.extend(Keystroke::parse(&format!("{modifiers}+{key}")).ok());
        }
        for n in 1..=12 {
            chords.push(Keystroke::parse(&format!("{modifiers}+f{n}")).unwrap());
        }
    }
    let actions: Vec<Action> = ACTIONS
        .iter()
        .filter(|meta| !meta.takes_argument)
        .filter_map(|meta| Action::from_name(meta.name).ok())
        .collect();
    let mut layer = Layer::new("user", "User", None);
    let rule = layer.add_rule(ScopeSpec::Any, None);
    for i in 0..count {
        let keys = vec![
            chords[i % chords.len()].clone(),
            chords[i / chords.len() % chords.len()].clone(),
        ];
        layer.bind(rule, keys, actions[i % actions.len()]);
    }
    layer
}

fn percentile(sorted: &[f64], part: usize) -> f64 {
    sorted[(sorted.len() * part / 100).min(sorted.len() - 1)]
}

fn report(name: &str, rows: usize, frames: &[f64]) {
    let mut sorted = frames.to_vec();
    sorted.sort_by(f64::total_cmp);
    println!(
        "KEYMAP_SCROLL {}",
        serde_json::json!({
            "case": name,
            "bindings": rows,
            "frames": frames.len(),
            "median_ms": percentile(&sorted, 50),
            "p90_ms": percentile(&sorted, 90),
            "max_ms": sorted[sorted.len() - 1],
            "over_16ms": sorted.iter().filter(|ms| **ms > 16.7).count(),
            "over_100ms": sorted.iter().filter(|ms| **ms > 100.0).count(),
        })
    );
}

/// Scrolls the Keymap page by wheel steps and by dragging the scrollbar thumb,
/// one frame per move, for several keymap sizes.
#[test]
#[ignore = "real text layout benchmark: Keymap page scrolling with many bindings"]
fn keymap_scroll_benchmark() {
    let sizes: Vec<usize> = match std::env::var("LOOG_KEYMAP_BENCH_SIZES") {
        Ok(list) => list
            .split(',')
            .filter_map(|n| n.trim().parse().ok())
            .collect(),
        Err(_) => vec![1_000, 10_000, 50_000],
    };
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let rect = UiRect::new(0.0, 0.0, 1200.0, 700.0);
    for size in sizes {
        active::install(vec![generated_layer(size)]);
        let mut app = AppState::new();
        app.workspace.open_keymap();
        let initial = Arc::new(Mutex::new(Some(app)));
        let exposed = Arc::new(Mutex::new(None));
        let output = exposed.clone();
        let queue = UiTasks::default();
        let ui: AppView = Arc::new(move |cx| {
            let state =
                AppContext::detached(cx.state_with(|| initial.lock().unwrap().take().unwrap()));
            *output.lock().unwrap() = Some(state.clone());
            let id = UiId::new("keymap-scroll-bench");
            let focus = cx.focus_handle(id.clone());
            let pane = state.get().workspace.active_pane();
            super::keymap_view::render(pane, rect, state, UiId::new("keymap-surface"), id, focus)
        });
        let mut session = UiSession::new();
        let started = Instant::now();
        session.render_view(&ui, rect, UiScale::ONE);
        let first = started.elapsed().as_secs_f64() * 1000.0;
        let state: AppContext = exposed.lock().unwrap().clone().unwrap();
        println!("KEYMAP_SCROLL first_frame_ms={first:.1} bindings={size}");

        // Large keymaps take seconds per frame, so they get fewer frames.
        let (wheel_frames, drag_steps) = if size >= 100_000 { (10, 10) } else { (200, 60) };
        // Wheel: steps of 72 px (three lines), as a mouse wheel notch.
        let mut frames = Vec::new();
        for _ in 0..wheel_frames {
            let started = Instant::now();
            super::keymap_view::run(
                &state,
                Command::Scroll {
                    delta: -72.0,
                    max: f32::MAX,
                },
            );
            session.render_view(&ui, rect, UiScale::ONE);
            queue.run_all();
            frames.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        report("wheel", size, &frames);

        // Thumb drag: moves down the whole page and back up.
        let total = (size as f32 + 10.0) * ROW_H;
        let mut frames = Vec::new();
        let steps = drag_steps;
        let path = (0..=steps)
            .map(|i| total * i as f32 / steps as f32)
            .chain((0..=steps).rev().map(|i| total * i as f32 / steps as f32));
        for offset in path {
            let started = Instant::now();
            super::keymap_view::run(&state, Command::ScrollTo { offset });
            session.render_view(&ui, rect, UiScale::ONE);
            queue.run_all();
            frames.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        report("thumb_drag", size, &frames);
    }
    active::install(Vec::new());
}
