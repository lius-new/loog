//! A debug-build driver that measures window resizing without anyone dragging anything.
//!
//! `LOOG_BENCH_COMMIT=<sha>` starts it: it opens that commit of the repository in the
//! current directory (history panel, the commit's changes, the changes drawer), then
//! resizes the window, changes the width of the drawers and shows and hides them, and
//! prints how long each frame took before it exits. Nothing runs without the variable.
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::context::AppContext;

static FRAMES: AtomicU64 = AtomicU64::new(0);
static RECORDING: AtomicBool = AtomicBool::new(false);
static STARTS: Mutex<Vec<Instant>> = Mutex::new(Vec::new());
static LAPS: Mutex<Vec<(&'static str, f64)>> = Mutex::new(Vec::new());

thread_local! {
    static LAST_LAP: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

/// Marks a point in the view's render. The time since the previous mark is kept under
/// `name`; the mark called `start` begins a frame.
pub(crate) fn lap(name: &'static str) {
    let now = Instant::now();
    let previous = LAST_LAP.with(|last| last.replace(Some(now)));
    if name == "start" {
        FRAMES.fetch_add(1, Ordering::AcqRel);
        if RECORDING.load(Ordering::Acquire) {
            STARTS.lock().unwrap().push(now);
        }
        return;
    }
    if RECORDING.load(Ordering::Acquire)
        && let Some(previous) = previous
    {
        LAPS.lock()
            .unwrap()
            .push((name, (now - previous).as_secs_f64() * 1000.0));
    }
}

/// Starts the driver when `LOOG_BENCH_COMMIT` is set.
pub(crate) fn start(state: AppContext, application: lgui::ApplicationHandle) {
    let Ok(sha) = std::env::var("LOOG_BENCH_COMMIT") else {
        return;
    };
    let Ok(repo) = std::env::current_dir() else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("loog-bench".into())
        .spawn(move || run(state, application, repo, sha));
}

fn on_ui(application: &lgui::ApplicationHandle, work: impl FnOnce() + Send + 'static) {
    application.post(work);
}

fn wait_frame(after: u64) {
    let deadline = Instant::now() + Duration::from_millis(1500);
    while FRAMES.load(Ordering::Acquire) <= after && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn settle(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

#[cfg(windows)]
fn window() -> Option<windows_sys::Win32::Foundation::HWND> {
    crate::infrastructure::window_geometry::bench_window()
}

#[cfg(windows)]
fn place(width: i32, height: i32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos};
    if let Some(hwnd) = window() {
        unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                200,
                80,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(not(windows))]
fn place(_width: i32, _height: i32) {}

static SIZE: Mutex<(i32, i32)> = Mutex::new((0, 0));

/// Sets the window size and waits for the frame it causes. The same size causes none.
fn resize_to(width: i32, height: i32) {
    if std::mem::replace(&mut *SIZE.lock().unwrap(), (width, height)) == (width, height) {
        return;
    }
    let before = FRAMES.load(Ordering::Acquire);
    place(width, height);
    wait_frame(before);
}

/// Opens the commit in the history panel and its changes, then waits for the UI.
fn prepare(
    state: &AppContext,
    application: &lgui::ApplicationHandle,
    repo: std::path::PathBuf,
    sha: String,
) {
    use crate::ui::terminal::state::PanelTab;
    settle(4000);
    place(1900, 1100);
    *SIZE.lock().unwrap() = (1900, 1100);
    settle(1500);
    // The history panel, the commit in it, and the changes of the commit in one tab.
    let link = format!(
        "loog://git/commit?repo={}&sha={}",
        repo.display()
            .to_string()
            .replace('\\', "/")
            .replace(':', "%3A")
            .replace('/', "%2F"),
        sha
    );
    crate::infrastructure::single_instance::deliver(crate::infrastructure::launch::batch_from_url(
        &link,
    ));
    settle(3000);
    {
        let state = state.clone();
        on_ui(application, move || {
            crate::app::git::open_commit_changes(&state, repo, sha, None);
        });
    }
    settle(3000);
    {
        let state = state.clone();
        on_ui(application, move || {
            state.update(|app| {
                app.terminal.ui.panel_tab = PanelTab::Commits;
                app.terminal_chrome.show_terminal = true;
                app.source_control.visible = true;
                app.drawer.visible = true;
            });
        });
    }
    settle(2500);
}

/// Resizes to very small windows and exits; a stress run, not a measurement.
fn small_windows() -> ! {
    // Down to a very small window and back up, one step at a time.
    for width in (200..=1900)
        .rev()
        .step_by(40)
        .chain((200..=1900).step_by(40))
    {
        resize_to(width, 1100 * width / 1900 + 100);
    }
    // Then sizes all over the place, as a hand dragging an edge back and forth gives.
    let mut seed: u32 = 12345;
    let mut next = move |low: i32, high: i32| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        low + ((seed >> 8) as i32).rem_euclid(high - low + 1)
    };
    for _ in 0..600 {
        resize_to(next(120, 1900), next(100, 1100));
    }
    // And without waiting for frames: events pile up faster than they are drawn.
    for round in 0..3000 {
        place(next(120, 1900), next(100, 1100));
        settle(if round % 7 == 0 { 12 } else { 2 });
    }
    settle(1500);
    eprintln!("[bench] small ok");
    std::process::exit(0);
}

/// The pointer moves this many pixels between two frames: a slow, a steady and a fast drag.
fn window_sweeps(measure: &mut impl FnMut(&str, &mut dyn FnMut())) {
    for (speed, pixels) in [
        ("slow, 2 px per frame", 2),
        ("steady, 8 px per frame", 8),
        ("fast, 24 px per frame", 24),
    ] {
        let name = format!("window width 1900 -> 1300 -> 1900, {speed}");
        measure(&name, &mut || {
            for width in (1300..=1900)
                .rev()
                .step_by(pixels)
                .chain((1300..=1900).step_by(pixels))
            {
                resize_to(width, 1100);
            }
        });
        let name = format!("window height 1100 -> 700 -> 1100, {speed}");
        measure(&name, &mut || {
            for height in (700..=1100)
                .rev()
                .step_by(pixels)
                .chain((700..=1100).step_by(pixels))
            {
                resize_to(1900, height);
            }
        });
        let name = format!("window width and height together, {speed}");
        measure(&name, &mut || {
            for step in (0..=600)
                .step_by(pixels)
                .chain((0..600).rev().step_by(pixels))
            {
                resize_to(1900 - step, 1100 - step * 2 / 3);
            }
            resize_to(1900, 1100);
        });
    }
}

fn run(
    state: AppContext,
    application: lgui::ApplicationHandle,
    repo: std::path::PathBuf,
    sha: String,
) {
    prepare(&state, &application, repo, sha);
    let mut report = String::new();
    let mut measure = |name: &str, work: &mut dyn FnMut()| {
        STARTS.lock().unwrap().clear();
        LAPS.lock().unwrap().clear();
        RECORDING.store(true, Ordering::Release);
        work();
        RECORDING.store(false, Ordering::Release);
        report.push_str(&summarize(name));
        settle(500);
    };

    if std::env::var_os("LOOG_BENCH_SMALL").is_some() {
        small_windows();
    }
    window_sweeps(&mut measure);
    settle(800);
    measure("drawer widths", &mut || {
        for step in (0..=40).chain((0..40).rev()) {
            let before = FRAMES.load(Ordering::Acquire);
            let (state, width) = (state.clone(), 220.0 + step as f32 * 4.0);
            on_ui(&application, move || {
                state.update(|app| {
                    app.drawer.width = width;
                    app.source_control.width = width;
                });
            });
            wait_frame(before);
        }
    });
    measure("showing and hiding the drawers", &mut || {
        for round in 0..30 {
            let before = FRAMES.load(Ordering::Acquire);
            let state = state.clone();
            on_ui(&application, move || {
                state.update(|app| {
                    if round % 2 == 0 {
                        app.drawer.visible = !app.drawer.visible;
                    } else {
                        app.source_control.visible = !app.source_control.visible;
                    }
                });
            });
            wait_frame(before);
        }
    });
    eprintln!("[bench] results\n{report}");
    std::process::exit(0);
}

fn summarize(name: &str) -> String {
    let starts = STARTS.lock().unwrap().clone();
    let mut gaps: Vec<f64> = starts
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).as_secs_f64() * 1000.0)
        .collect();
    if gaps.is_empty() {
        return format!("{name}: no frames\n");
    }
    gaps.sort_by(f64::total_cmp);
    let average = gaps.iter().sum::<f64>() / gaps.len() as f64;
    let p95 = gaps[(gaps.len() * 95 / 100).min(gaps.len() - 1)];
    let mut text = format!(
        "{name}: {} frames, period avg {average:.1} ms ({:.0} fps), p95 {p95:.1}, max {:.1}\n",
        gaps.len() + 1,
        1000.0 / average,
        gaps.last().unwrap()
    );
    let mut totals: HashMap<&'static str, f64> = HashMap::new();
    for (name, ms) in LAPS.lock().unwrap().iter() {
        *totals.entry(name).or_default() += ms;
    }
    let frames = starts.len().max(1) as f64;
    let mut totals: Vec<_> = totals.into_iter().collect();
    totals.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (lap, total) in totals.into_iter().take(14) {
        text.push_str(&format!("    {lap}: {:.2} ms per frame\n", total / frames));
    }
    text
}
