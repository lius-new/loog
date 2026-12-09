use super::*;

/// Draws a hover card holding a typical Rust documentation reply to a PNG:
/// `LOOG_HOVER_PREVIEW_DIR=<dir> cargo test -p loog hover_card_preview -- --ignored`.
#[test]
#[ignore = "writes a PNG for looking at the card; needs LOOG_HOVER_PREVIEW_DIR"]
fn hover_card_preview() {
    let dir = std::env::var_os("LOOG_HOVER_PREVIEW_DIR").expect("LOOG_HOVER_PREVIEW_DIR");
    let mut h = LanguageHarness::new(
        "fn alpha() {}\n\n\n\nlast line\n",
        &["--features", "hover", "--diagnostics"],
    );
    h.until_ready();
    let (x, y) = h.point_at(0, 1);
    h.move_to(x, y);
    h.until("the hover card", |h| h.has_text("0:1"));
    h.state.update(|app| {
        if let Some(card) = app.editor.language.hover.card.as_mut() {
            card.documentation = crate::features::markdown::content::Markup::markdown(
                "```rust\ncore::option::Option\n```\n\n```rust\nimpl<T> Option<T>\npub const fn filter<P>(self, predicate: P) -> Self\n  where P: FnOnce(&T) -> bool\n```\n\n---\n\n\
                 Returns `None` if the option is `None`; otherwise calls `predicate` with the wrapped value and returns:\n\n\
                 **Some(t)** — if predicate returns `true`;  \n**None** — if predicate returns `false`.\n\n\
                 Similar to `Iterator::filter`.\n\n\
                 # Examples\n\n```rust\nfn is_even(n: &i32) -> bool { n % 2 == 0 }\nassert_eq!(Some(4).filter(is_even), Some(4));\n```\n",
            );
            card.kind = crate::app::language_ui::hover::signature(&card.documentation.text)
                .and_then(|signature| crate::app::language_ui::hover::kind_of(&signature));
        }
    });
    // The Markdown is laid out off the UI thread: render until the card is drawn.
    for _ in 0..80 {
        h.render();
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    h.save_png(&dir, "hover-card");
    // The same card on a 125% display, where the edges fall between pixels.
    let scale = lgui::core::UiScale::new(1.25);
    h.session.render_view(&h.view, h.rect, scale);
    h.save_png_scaled(&dir, "hover-card-125", scale);
}

#[test]
fn the_filter_draws_its_selection_and_a_caret_at_the_left_edge() {
    use crate::app::language_ui::field::{Edit, Motion};
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new(NAV_SOURCE, &["--features", "references"]);
    h.until_ready();
    h.act(Action::FindAllReferences);
    h.until_popup("the references");
    let edit = |h: &mut LanguageHarness, edit: Edit| {
        h.state.update(|app| {
            app.editor.language.popup.as_mut().unwrap().edit(edit);
        });
        h.render();
    };
    h.state.update(|app| {
        app.editor.language.popup.as_mut().unwrap().type_text("ab");
    });
    h.render();
    let text = |h: &LanguageHarness| {
        h.session
            .tree()
            .nodes()
            .iter()
            .find(|n| n.text.as_deref() == Some("ab"))
            .map(|n| n.layout_rect)
            .expect("the typed text is drawn")
    };
    // Panels as wide as the text and as tall as a line of the field.
    let panels = |h: &LanguageHarness, wanted: UiRect| {
        h.session
            .tree()
            .nodes()
            .iter()
            .filter(|n| format!("{:?}", n.kind) == "Panel")
            .filter(|n| {
                let r = n.layout_rect;
                (r.left - wanted.left).abs() < 0.5 && r.top > wanted.top && r.bottom < wanted.bottom
            })
            .map(|n| n.layout_rect)
            .collect::<Vec<_>>()
    };
    let at = text(&h);
    edit(&mut h, Edit::SelectAll);
    let selected = panels(&h, at);
    assert!(
        selected.iter().any(|r| r.width() > 10.0),
        "the selection is drawn behind the text: {selected:?}"
    );
    edit(
        &mut h,
        Edit::Move {
            motion: Motion::Home,
            extend: false,
        },
    );
    let caret = panels(&h, at);
    assert!(
        caret.iter().any(|r| (r.width() - 1.5).abs() < 0.01),
        "the caret shows at the left edge: {caret:?}"
    );
}

/// What typing costs the application thread while a real language server runs.
///
/// Opt in with `LOOG_TYPING_PROBE=1`. It loads the language server extension and
/// its runtime that are installed for the person (`LOOG_TS_EXTENSIONS` names another
/// folder), opens a TypeScript file in a project of its own, types a line one
/// character at a time at a human pace and reports how long each update and each
/// frame took. `LOOG_PERF_LOG` is switched on, so the stages of every slow update are
/// printed. With `LOOG_TYPING_PROBE=baseline` no server is started, for comparison.
#[test]
#[ignore = "opt-in latency probe; needs an installed TypeScript language server extension"]
fn typing_latency_with_the_real_typescript_server() {
    use std::time::{Duration, Instant};
    let mode = std::env::var("LOOG_TYPING_PROBE").unwrap_or_default();
    let baseline = mode == "baseline";
    let extensions = std::env::var_os("LOOG_TS_EXTENSIONS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("APPDATA").expect("APPDATA"))
                .join("Loog/extensions")
        });
    // The person's own project: `LOOG_TYPING_FILE` is a file in it and `LOOG_TYPING_ROOT`
    // its folder. Without them a small generated TypeScript project is used.
    let (project, path, source, own) = match (
        std::env::var_os("LOOG_TYPING_ROOT"),
        std::env::var_os("LOOG_TYPING_FILE"),
    ) {
        (Some(root), Some(file)) => {
            let path = std::path::PathBuf::from(file);
            let source = std::fs::read_to_string(&path).unwrap();
            (std::path::PathBuf::from(root), path, source, true)
        }
        _ => {
            let project =
                std::env::temp_dir().join(format!("loog-typing-probe-{}", std::process::id()));
            std::fs::create_dir_all(&project).unwrap();
            std::fs::write(
                project.join("tsconfig.json"),
                r#"{"compilerOptions":{"strict":true,"target":"ES2022","module":"ESNext"}}"#,
            )
            .unwrap();
            let mut source = String::from(
                "export interface Item { id: number; name: string; tags: string[] }

",
            );
            for i in 0..60 {
                source.push_str(&format!(
                    "export function make{i}(id: number, name: string): Item {{
  const tags = [name, String(id)];
  return {{ id, name, tags }};
}}

export class Box{i} {{
  items: Item[] = [];
  add(item: Item): void {{ this.items.push(make{i}(item.id, item.name)); }}
}}

"
                ));
            }
            let path = project.join("main.ts");
            std::fs::write(&path, &source).unwrap();
            (project, path, source, false)
        }
    };
    let packages: Vec<std::path::PathBuf> = if baseline {
        Vec::new()
    } else {
        let installed = crate::infrastructure::extensions::state::read(&extensions);
        ["loog.runtime.node", "loog.lsp.typescript-language-server"]
            .into_iter()
            .map(|id| {
                let entry = installed
                    .extensions
                    .get(id)
                    .unwrap_or_else(|| panic!("{id} is not installed in {extensions:?}"));
                crate::infrastructure::extensions::state::version_dir(
                    &extensions,
                    id,
                    &entry.version,
                )
            })
            .collect()
    };
    crate::app::perf::enable(Duration::from_millis(4));
    crate::app::test_support::trace_slow_tasks(Duration::from_millis(8));
    let root = project.clone();
    let mut h = LanguageHarness::built(
        &source,
        Some(path.clone()),
        &[],
        |_| {},
        Some(Box::new(move |state, runtime| {
            if !packages.is_empty() {
                crate::app::test_support::language::install_packages(
                    state, runtime, &packages, root,
                );
            }
        })),
    );
    if !baseline {
        h.until_for("the TypeScript server", Duration::from_secs(180), |h| {
            h.runtime.extensions().is_some_and(|host| {
                host.language_services(None).iter().any(|service| {
                    service.extension == "loog.lsp.typescript-language-server"
                        && service.state == crate::features::language_services_menu::State::Ready
                })
            })
        });
        // Let the first diagnostics and semantic tokens arrive and settle.
        let settle_ms: u64 = std::env::var("LOOG_TYPING_SETTLE_MS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(5000);
        let settle = Instant::now() + Duration::from_millis(settle_ms);
        while Instant::now() < settle {
            h.render();
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    // Put the caret at the end and type a line at about 14 characters a second.
    let at = match std::env::var("LOOG_TYPING_LINE")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
    {
        Some(line) => h
            .state
            .get()
            .workspace
            .active_editor()
            .unwrap()
            .line_start(line),
        None => h.state.get().workspace.active_editor().unwrap().len(),
    };
    h.set_cursor(at);
    let line = "const result = make3(1, \"x\").tags.map((t) => t.length);\n";
    let rect = h.rect;
    let gap_ms: u64 = std::env::var("LOOG_TYPING_GAP_MS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(70);
    let lines: usize = std::env::var("LOOG_TYPING_LINES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1);
    let line = match std::env::var("LOOG_TYPING_TEXT") {
        Ok(text) => text,
        Err(_) => line.repeat(lines),
    };
    let mut updates = Vec::new();
    let mut frames = Vec::new();
    let mut slow = Vec::new();
    let started = Instant::now();
    for ch in line.chars() {
        let t = Instant::now();
        h.state.update(|app| {
            crate::app::editor::insert_text(app, &ch.to_string(), rect);
        });
        updates.push(t.elapsed().as_secs_f64() * 1000.0);
        // The next 70 ms: frames whenever something is ready, as the real loop does.
        let until = Instant::now() + Duration::from_millis(gap_ms);
        while Instant::now() < until {
            let t = Instant::now();
            h.tasks.run_all();
            let callbacks = t.elapsed().as_secs_f64() * 1000.0;
            let t = Instant::now();
            h.session
                .render_view(&h.view, h.rect, lgui::core::UiScale::ONE);
            let render = t.elapsed().as_secs_f64() * 1000.0;
            let ms = callbacks + render;
            // The stages recorded while drawing, shown when the frame was slow.
            crate::app::perf::finish("frame", Duration::from_secs_f64(render / 1000.0));
            frames.push(ms);
            if ms > 16.0 {
                slow.push((
                    started.elapsed().as_millis(),
                    format!("{ms:.0} = callbacks {callbacks:.0} + render {render:.0}"),
                ));
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }
    let stats = |mut values: Vec<f64>| {
        values.sort_by(f64::total_cmp);
        let at = |q: f64| values[((values.len() - 1) as f64 * q) as usize];
        serde_json::json!({"n": values.len(), "p50": at(0.5), "p95": at(0.95), "max": at(1.0)})
    };
    let over = |values: &[f64], limit: f64| values.iter().filter(|v| **v > limit).count();
    println!(
        "TYPING_LATENCY {}",
        serde_json::json!({
            "mode": if baseline { "baseline" } else { "typescript-server" },
            "keystrokes": updates.len(),
            "update_ms": stats(updates.clone()),
            "frame_ms": stats(frames.clone()),
            "updates_over_16ms": over(&updates, 16.0),
            "frames_over_16ms": over(&frames, 16.0),
            "frames_over_50ms": over(&frames, 50.0),
            "slow_frames_at_ms": format!("{slow:?}"),
        })
    );
    if !own {
        let _ = std::fs::remove_dir_all(project);
    }
}

/// Draws the card of a diagnostic under the pointer to a PNG:
/// `LOOG_HOVER_PREVIEW_DIR=<dir> cargo test -p loog diagnostic_card_preview -- --ignored`.
#[test]
#[ignore = "writes a PNG for looking at the card; needs LOOG_HOVER_PREVIEW_DIR"]
fn diagnostic_card_preview() {
    let dir = std::env::var_os("LOOG_HOVER_PREVIEW_DIR").expect("LOOG_HOVER_PREVIEW_DIR");
    let mut h = LanguageHarness::new(
        "fn alpha() {}\n\n\n\nlast line\n",
        &["--features", "hover", "--diagnostics"],
    );
    h.until_ready();
    let (x, y) = h.point_at(0, 1);
    h.move_to(x, y);
    h.state.update(|app| {
        let pane = app.workspace.active_pane();
        app.editor.editor_diagnostic_hover = Some((pane, 0..2));
    });
    for _ in 0..80 {
        h.render();
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    eprintln!("hover = {:?}", h.state.get().editor.editor_diagnostic_hover);
    h.save_png(&dir, "diagnostic-card");
}
