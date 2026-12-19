//! A repeatable workload delivered through the live window's normal input dispatcher.

use std::thread;
use std::time::{Duration, Instant};

use lgui::core::{
    InputEvent, KeyState, KeyboardEvent, LogicalKey, NamedKey, PhysicalKey, Point, PointerButton,
    PointerData, UiRect,
};

use super::Driver;
use crate::app::editor_view;
use crate::domain::identity::PaneId;
use crate::ui::editor_binding::Event;

const DRAG_STEPS: usize = 60;
const EDIT_PAIRS: usize = 60;
const CURSOR_STEPS: usize = 60;

struct Setup {
    pane: PaneId,
    middle: usize,
    long: usize,
}

#[derive(Debug)]
struct Position {
    version: u64,
    bytes: usize,
    cursor: usize,
    line: usize,
    scroll_y: f32,
    dragging: bool,
}

pub(super) fn run(driver: &Driver) -> Result<(), String> {
    let fixture = driver
        .fixture()
        .canonicalize()
        .map_err(|error| error.to_string())?;
    // The environment says which highlighting the file must get before it is measured.
    let environment = driver.bench.environment();
    let setup = wait_until(Duration::from_secs(20), "opening the fixture", || {
        let app = driver.app.get();
        let document = app.workspace.active_meta()?;
        if document.lang.name() != environment.language
            || document.lang.grammar().is_some() != environment.grammar
            || app.workspace.active_path()?.canonicalize().ok()? != fixture
        {
            return None;
        }
        let editor = app.workspace.active_editor()?;
        let lines = editor.line_count();
        if document.read_only || editor.options().soft_wrap || lines < 45_000 {
            return None;
        }
        let middle = lines / 2;
        let mut local = middle.saturating_sub(1_000)..(middle + 1_000).min(lines);
        let regular = local
            .clone()
            .find(|&line| (24..=160).contains(&editor.line_range(line).len()))?;
        let long = local
            .clone()
            .find(|&line| (1_000..=4_096).contains(&editor.line_range(line).len()))
            .or_else(|| local.find(|&line| editor.line_range(line).len() >= 1_000))?;
        Some(Setup {
            pane: app.workspace.active_pane(),
            middle: regular,
            long,
        })
    })?;

    // Reveal the overlay before reading the track and thumb rendered by the window.
    let app = driver.app.clone();
    let pane = setup.pane;
    driver.ui(move || {
        app.update(|app| {
            app.editor.editor_hovered = Some(pane);
            app.workspace.set_active_scroll(0.0, 0.0);
        });
    })?;
    drag(driver, pane, "scroll_first_down", "scroll_first_up")?;
    drag(driver, pane, "scroll_repeat_down", "scroll_repeat_up")?;

    // A press inside the code gives its real keyboard handler focus without
    // focusing the native window or moving the system pointer.
    let track = geometry(driver, pane, "track")?;
    let code = PointerData::mouse(Point::new(track.left - 100.0, track.top + 60.0));
    driver.send(InputEvent::PointerMove(code))?;
    driver.send(pointer_down(code))?;
    driver.send(pointer_up(code))?;

    place_caret(driver, setup.middle, 20)?;
    let before = position(driver)?;
    for _ in 0..EDIT_PAIRS {
        driver.step("edit", "insert", InputEvent::TextInput("x".into()))?;
        driver.step(
            "edit",
            "backspace",
            key(NamedKey::Backspace, PhysicalKey::Backspace),
        )?;
    }
    let after = position(driver)?;
    if after.version < before.version.saturating_add((EDIT_PAIRS * 2) as u64)
        || after.bytes != before.bytes
        || after.cursor != before.cursor
    {
        return Err(format!(
            "insert/backspace did not round-trip: {before:?} to {after:?}"
        ));
    }

    place_caret(driver, setup.long, 85)?;
    move_caret(driver, false)?;
    place_caret(driver, setup.middle, 20)?;
    move_caret(driver, true)
}

fn drag(driver: &Driver, pane: PaneId, down: &'static str, up: &'static str) -> Result<(), String> {
    let track = geometry(driver, pane, "track")?;
    let thumb = geometry(driver, pane, "thumb")?;
    let start = (thumb.top + thumb.bottom) / 2.0;
    let end = track.bottom - thumb.height() / 2.0;
    if end <= start {
        return Err("vertical scrollbar thumb has no downward travel".into());
    }
    let travel = track.height() - thumb.height();
    // This benchmark uses the unwrapped, unfolded Go document. The track height
    // already excludes any corner reserved for the horizontal scrollbar.
    let row_height = crate::ui::fonts::editor().line_h;
    let app = driver.app.get();
    let editor = app
        .workspace
        .active_editor()
        .ok_or("the benchmark editor closed")?;
    let max = editor.line_count() as f32 * row_height - track.height();
    drop(app);

    // Use the same intents as the scrollbar widget. Keeping the gesture inside
    // the editor lets a real pointer leave or cross the window during the run.
    let app = driver.app.clone();
    driver.ui(move || {
        app.try_update(|app| {
            editor_view::dispatch(
                app,
                pane,
                track,
                Event::ScrollbarDown {
                    vertical: true,
                    offset: start - thumb.top,
                    position: None,
                },
            )
        })
    })?;
    for (scenario, label, from, to) in [(down, "down", start, end), (up, "up", end, start)] {
        let initial = position(driver)?;
        for step in 1..=DRAG_STEPS {
            let pointer = from + (to - from) * step as f32 / DRAG_STEPS as f32;
            driver.step_dispatch(scenario, label, move |app, _| {
                app.try_update(|app| {
                    editor_view::dispatch(
                        app,
                        pane,
                        track,
                        Event::ScrollbarDrag {
                            vertical: true,
                            pointer,
                            start: track.top,
                            travel,
                            max,
                        },
                    )
                })
            })?;
        }
        let final_position = position(driver)?;
        // Check that the thumb traversed most of the document, not just a few rows.
        let distance = if to > from {
            final_position.scroll_y - initial.scroll_y
        } else {
            initial.scroll_y - final_position.scroll_y
        };
        let minimum = row_height * 30_000.0;
        if !final_position.dragging || distance < minimum {
            return Err(format!(
                "{scenario} did not traverse the Go fixture: {initial:?} to {final_position:?}"
            ));
        }
    }
    let app = driver.app.clone();
    driver.ui(move || {
        app.try_update(|app| {
            editor_view::dispatch(app, pane, track, Event::ScrollbarUp { vertical: true })
        })
    })?;
    if position(driver)?.dragging {
        return Err("the vertical scrollbar did not release".into());
    }
    Ok(())
}

fn place_caret(driver: &Driver, line: usize, column: usize) -> Result<(), String> {
    let app = driver.app.clone();
    driver.ui(move || {
        app.update(|app| {
            if let Some(mut editor) = app.workspace.active_editor_mut() {
                let cursor = editor.offset_at_char_column(line, column);
                editor.set_cursor(cursor);
            }
            let row_height = crate::ui::fonts::editor().line_h;
            app.workspace
                .set_active_scroll(0.0, line.saturating_sub(8) as f32 * row_height);
        });
    })?;
    // Keep the warm-up frame outside the first measured input.
    thread::sleep(Duration::from_millis(100));
    Ok(())
}

fn move_caret(driver: &Driver, vertical: bool) -> Result<(), String> {
    let (scenario, directions) = if vertical {
        (
            "cursor_vertical",
            [
                ("down", NamedKey::ArrowDown, PhysicalKey::ArrowDown),
                ("up", NamedKey::ArrowUp, PhysicalKey::ArrowUp),
            ],
        )
    } else {
        (
            "cursor_horizontal",
            [
                ("right", NamedKey::ArrowRight, PhysicalKey::ArrowRight),
                ("left", NamedKey::ArrowLeft, PhysicalKey::ArrowLeft),
            ],
        )
    };
    let before = position(driver)?;
    for (label, logical, physical) in directions {
        let start = position(driver)?;
        for _ in 0..CURSOR_STEPS {
            driver.step(scenario, label, key(logical, physical))?;
        }
        let end = position(driver)?;
        let distance = if vertical {
            start.line.abs_diff(end.line)
        } else {
            start.cursor.abs_diff(end.cursor)
        };
        if distance < CURSOR_STEPS / 2 || before.version != end.version {
            return Err(format!(
                "{scenario} {label} did not move the cursor: {start:?} to {end:?}"
            ));
        }
    }
    Ok(())
}

fn position(driver: &Driver) -> Result<Position, String> {
    let app = driver.app.get();
    let editor = app
        .workspace
        .active_editor()
        .ok_or("the benchmark editor closed")?;
    Ok(Position {
        version: editor.version(),
        bytes: editor.len(),
        cursor: editor.cursor(),
        line: editor.line_of(editor.cursor()),
        scroll_y: app.workspace.active_scroll().1,
        dragging: app.editor.editor_vertical_scrollbar_dragging,
    })
}

fn geometry(driver: &Driver, pane: PaneId, part: &str) -> Result<UiRect, String> {
    let id = format!("editor-vertical-scrollbar-{part}-{}", pane.get());
    if let Ok(rect) = driver.rect(&id) {
        return Ok(rect);
    }
    // The overlay can hide between gestures if the system pointer leaves this
    // background window. Restore its hover state before measuring a new gesture.
    let app = driver.app.clone();
    driver.ui(move || app.update(|app| app.editor.editor_hovered = Some(pane)))?;
    wait_until(Duration::from_secs(3), &id, || driver.rect(&id).ok())
}

fn wait_until<T>(
    timeout: Duration,
    action: &str,
    mut poll: impl FnMut() -> Option<T>,
) -> Result<T, String> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(value) = poll() {
            return Ok(value);
        }
        if Instant::now() >= deadline {
            return Err(format!("timed out while {action}"));
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn key(logical: NamedKey, physical: PhysicalKey) -> InputEvent {
    InputEvent::Keyboard(KeyboardEvent {
        state: KeyState::Down,
        key: LogicalKey::Named(logical),
        code: physical,
        ..KeyboardEvent::default()
    })
}

fn pointer_down(pointer: PointerData) -> InputEvent {
    InputEvent::PointerDown {
        pointer,
        button: PointerButton::Left,
    }
}

fn pointer_up(pointer: PointerData) -> InputEvent {
    InputEvent::PointerUp {
        pointer,
        button: PointerButton::Left,
    }
}
