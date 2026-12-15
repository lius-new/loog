use super::*;
use crate::app::state::AppState;
use crate::ui::git::panel::*;
use lgui::prelude::State;
/// A repository with 10,000 unstaged files, a stash, a tag, two
/// worktrees and forty commits.
fn drawer_fixture() -> (
    crate::features::git::RepositoryId,
    GitStoreSnapshot,
    impl Fn(&mut AppState) + Send + Sync + 'static,
) {
    use crate::features::git::RepositoryId;
    use crate::features::git::snapshot::{GitPresentation, RepositoryPresentation};
    let id = RepositoryId(1);
    let paths = (0..10_000)
        .map(|index| PathBuf::from(format!("src/file{index:05}.rs")))
        .collect::<Vec<_>>();
    let repository = RepositorySnapshot {
        id,
        worktree_root: PathBuf::from("loog"),
        git_dir: PathBuf::from("loog/.git"),
        common_dir: PathBuf::from("loog/.git"),
        head: crate::features::git::HeadState::Branch("main".into()),
        upstream: None,
        ahead: 0,
        behind: 0,
        files: Arc::new(
            paths
                .iter()
                .cloned()
                .map(|path| {
                    (
                        path,
                        FileState {
                            worktree: ChangeKind::Modified,
                            ..Default::default()
                        },
                    )
                })
                .collect(),
        ),
        ignored: Default::default(),
        repository_state: RepositoryState::Normal,
        operation_step: None,
        head_oid: None,
        tags: Arc::new(vec![TagInfo {
            name: "v1.0.0".into(),
            commit: Some("abc00004".into()),
        }]),
        stashes: Arc::new(vec![StashInfo {
            index: 0,
            oid: "stash".into(),
            message: "WIP: search panel".into(),
        }]),
        worktrees: Arc::new(
            [("loog", "main"), ("loog-search", "feature/search")]
                .into_iter()
                .map(|(path, branch)| WorktreeInfo {
                    path: path.into(),
                    oid: "abc".into(),
                    branch: Some(branch.into()),
                    bare: false,
                    detached: false,
                    locked: None,
                })
                .collect(),
        ),
        features: Default::default(),
        generation: 0,
    };
    let mut prepared = RepositoryPresentation {
        dirty_count: paths.len(),
        ..Default::default()
    };
    prepared.sections[UNSTAGED as usize] = paths;
    let snapshot = GitStoreSnapshot {
        repositories: Arc::new([(id, repository)].into_iter().collect()),
        active_repository: Some(id),
        presentation: Arc::new(GitPresentation {
            repositories: [(id, prepared)].into_iter().collect(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let history = move |app: &mut AppState| {
        app.git.model.set_history(GitHistory {
            repository: "loog".into(),
            head: None,
            commits: Ok((0..40)
                .map(|index| CommitSummary {
                    oid: format!("abc{index:05}"),
                    parents: match index {
                        0 => vec!["abc00001".into(), "abc00002".into()],
                        1 => vec!["abc00003".into()],
                        2 => vec!["abc00004".into()],
                        3 | 4 => vec!["abc00005".into()],
                        6 => vec!["abc00007".into(), "abc00008".into()],
                        7 | 8 => vec!["abc00009".into()],
                        39 => Vec::new(),
                        _ => vec![format!("abc{:05}", index + 1)],
                    },
                    author: "lius-new".into(),
                    author_email: "dev@example.com".into(),
                    timestamp: 0,
                    subject: format!("Improve editor behavior {index}"),
                    decorations: match index {
                        0 => vec!["HEAD -> refs/heads/main".into()],
                        2 => vec![
                            "refs/remotes/origin/main".into(),
                            "refs/remotes/origin/HEAD".into(),
                        ],
                        4 => vec!["tag: refs/tags/v1.0.0".into()],
                        6 => vec!["refs/heads/feature/editor-incremental-highlighting".into()],
                        8 => vec![
                            "refs/heads/feature/ui".into(),
                            "refs/remotes/origin/feature/ui".into(),
                        ],
                        _ => Vec::new(),
                    },
                })
                .collect()),
        });
    };
    (id, snapshot, history)
}

/// The state and store a test view exposes to the test.
type Exposed = Arc<std::sync::Mutex<Option<(AppContext, State<GitStoreSnapshot>)>>>;

fn render_view(
    viewport: UiRect,
    panel_rect: Option<UiRect>,
    snapshot: GitStoreSnapshot,
    history: impl Fn(&mut AppState) + Send + Sync + 'static,
    prepare: impl Fn(&mut AppState) + Send + Sync + 'static,
    output: Exposed,
) -> lgui::application::AppView {
    Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            app.git.ui.hovered = true;
            app.git.ui.scroll_hover = Some(ScrollRegion::Details);
            history(&mut app);
            prepare(&mut app);
            app
        }));
        let fixture = snapshot.clone();
        let store = cx.state_with(move || fixture);
        *output.lock().unwrap() = Some((state.clone(), store.clone()));
        let drawer = UiRect::new(
            viewport.left,
            viewport.top,
            viewport.right.min(340.0),
            panel_rect.map_or(viewport.bottom, |panel| panel.top),
        );
        let mut root = lgui::prelude::group(viewport).child(render(
            drawer,
            crate::app::git_view::binding(&state, &store),
            store.clone().into(),
            cx.focus_handle(UiId::new("git-test-editor")),
            cx.focus_handle(UiId::new("git-test-commit")),
            UiId::new("git-test-commit"),
        ));
        if let Some(panel) = panel_rect {
            root = root.child(crate::ui::git::workbench::render(
                panel,
                crate::app::git_view::binding(&state, &store),
                store.clone().into(),
                cx.focus_handle(UiId::new("git-test-editor")),
            ));
        }
        root
    })
}

fn text_nodes(session: &lgui::session::UiSession) -> Vec<String> {
    session
        .tree()
        .nodes()
        .iter()
        .filter_map(|node| node.text.as_ref().map(|value| value.to_string()))
        .collect()
}

fn named(session: &lgui::session::UiSession, name: &str) -> Option<UiRect> {
    let node = session.tree().nodes().iter().find(|node| {
        node.semantics
            .as_ref()
            .and_then(|semantics| semantics.name.as_deref())
            == Some(name)
    })?;
    Some(session.tree().hit_for_id(&node.id).unwrap().rect)
}

fn click(
    session: &mut lgui::session::UiSession,
    view: &lgui::application::AppView,
    viewport: UiRect,
    point: Point,
) {
    use lgui::application::ApplicationContext;
    let context = ApplicationContext::empty(Default::default());
    for input in [
        InputEvent::PointerDown {
            pointer: PointerData::mouse(point),
            button: PointerButton::Left,
        },
        InputEvent::PointerUp {
            pointer: PointerData::mouse(point),
            button: PointerButton::Left,
        },
    ] {
        session.dispatch_input(
            input,
            &context,
            &lgui::window::WindowId::new("git-panel-test"),
        );
        session.render_view(view, viewport, UiScale::ONE);
    }
}

fn center(rect: UiRect) -> Point {
    Point::new(
        (rect.left + rect.right) / 2.0,
        (rect.top + rect.bottom) / 2.0,
    )
}

fn check_history_header_bottom(expanded: bool) {
    use lgui::application::{AppView, ApplicationContext};
    use lgui::renderer::{FrameInfo, FrameReason};
    use lgui::session::UiSession;

    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    for factor in [0.75_f32, 1.0, 1.25, 1.5, 2.0] {
        let scale = UiScale::new(factor);
        for fraction in [0.0, 0.25, 0.5, 0.75] {
            let top = (80.0 + fraction) / factor;
            let header_bottom = top + crate::ui::git::workbench::HEADER_H;
            let bottom = if expanded {
                header_bottom + 140.0
            } else {
                header_bottom
            };
            let viewport = UiRect::new(0.0, 0.0, 640.0 / factor, bottom + theme::STATUS_H);
            let history = UiRect::new(0.0, top, viewport.right, bottom);
            let status = UiRect::new(0.0, bottom, viewport.right, viewport.bottom);
            let view: AppView = Arc::new(move |cx| {
                let state = AppContext::detached(cx.state_with(|| {
                    let mut app = AppState::new();
                    app.git.ui.panel_open = expanded;
                    app
                }));
                let store = cx.state_with(GitStoreSnapshot::default);
                panel(viewport, VisualStyle::filled(theme::c().bg))
                    .child(crate::ui::git::workbench::render(
                        history,
                        crate::app::git_view::binding(&state, &store),
                        store.into(),
                        cx.focus_handle(UiId::new("header-rule-editor")),
                    ))
                    .child(crate::app::chrome::status(status, state))
            });
            let mut session = UiSession::new();
            session.render_view(&view, viewport, scale);
            if factor == 1.0 && fraction == 0.0 {
                save_drawer_preview(
                    &session,
                    &context,
                    viewport,
                    if expanded {
                        "history-header-expanded"
                    } else {
                        "history-header-collapsed"
                    },
                );
            }
            // At higher zoom the tabs overflow; sample inside the clipped underline.
            let underline_x = if expanded {
                let underline = session
                    .tree()
                    .node(&UiId::owned(format!("git-panel-tab-underline-{}", HISTORY)))
                    .unwrap();
                scale.physical_value(underline.layout_rect.left) as usize + 4
            } else {
                4
            };
            if expanded {
                let point = Point::new(
                    scale.logical_value(underline_x as i32),
                    header_bottom - 0.25 / factor,
                );
                let tab = session
                    .tree()
                    .nodes()
                    .iter()
                    .find(|node| {
                        node.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some("History")
                    })
                    .unwrap();
                assert_eq!(session.tree().hit_test(point).unwrap().id, tab.id);
                assert_eq!(session.tree().cursor_at(point), Some(CursorIcon::Pointer));
            }
            let physical = scale.physical_rect(viewport);
            let edge = scale.physical_value(header_bottom);
            let rule_width = scale.physical_length(1.0);
            let underline_width = scale.physical_length(2.0);
            let dirty = [PhysicalRect::new(0, edge - 5, physical.right, edge + 5)];
            let mut surface = crate::ui::test_support::TestSurface::new(4 * 1024 * 1024);
            for full in [true, false] {
                let frame = FrameInfo::new(physical, &dirty, scale, FrameReason::SceneChange, full);
                lgui::assets::backend::with_render_resources(
                    &context,
                    lgui::RenderResources::new(),
                    || surface.draw(&session.tree().scene().project_to_physical(scale), &frame),
                )
                .unwrap();
                let check = |x: usize, y: i32, color: Color| {
                    let offset = (y as usize * physical.width() as usize + x) * 4;
                    let expected = [
                        color.0 as u8,
                        (color.0 >> 8) as u8,
                        (color.0 >> 16) as u8,
                        255,
                    ];
                    let actual = &surface.pixels()[offset..offset + 4];
                    // Blending adjacent identical fills can round an RGB channel by one.
                    let tolerance = u8::from(color == theme::c().sidebar);
                    assert!(
                        actual[3] == 255
                            && actual[..3]
                                .iter()
                                .zip(&expected[..3])
                                .all(|(&a, &b)| a.abs_diff(b) <= tolerance),
                        "expanded={expanded}, scale={factor}, fraction={fraction}, full={full}, x={x}, y={y}, actual={actual:?}, expected={expected:?}"
                    );
                };
                if expanded {
                    for y in edge - rule_width..edge {
                        check(400, y, theme::c().border);
                    }
                    for y in edge - underline_width..edge {
                        check(underline_x, y, theme::c().accent);
                    }
                    check(underline_x, edge - underline_width - 1, theme::c().sidebar);
                    check(underline_x, edge, theme::c().sidebar);
                } else {
                    // The next region owns this edge. A collapsed header has no body to divide.
                    check(400, edge - 1, theme::c().sidebar);
                    for y in edge..edge + rule_width {
                        check(400, y, theme::c().border);
                    }
                    check(400, edge + rule_width, theme::c().sidebar);
                }
            }
        }
    }
}
fn save_drawer_preview(
    session: &lgui::session::UiSession,
    context: &lgui::application::ApplicationContext,
    rect: UiRect,
    name: &str,
) {
    let Some(directory) = std::env::var_os("LOOG_GIT_PREVIEW_DIR") else {
        return;
    };
    use lgui::core::{PhysicalRect, UiScale};
    use lgui::renderer::{FrameInfo, FrameReason};
    let physical = PhysicalRect::new(0, 0, rect.width() as i32, rect.height() as i32);
    let dirty = [physical];
    let frame = FrameInfo::new(
        physical,
        &dirty,
        UiScale::ONE,
        FrameReason::SceneChange,
        true,
    );
    let mut surface = crate::ui::test_support::TestSurface::new(16 * 1024 * 1024);
    lgui::assets::backend::with_render_resources(
        context,
        lgui::assets::backend::render_resources(),
        || {
            surface.draw(
                &session.tree().scene().project_to_physical(UiScale::ONE),
                &frame,
            )
        },
    )
    .unwrap();
    let mut rgba = surface.pixels().to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    image::save_buffer(
        std::path::Path::new(&directory).join(format!("{name}.png")),
        &rgba,
        rect.width() as u32,
        rect.height() as u32,
        image::ColorType::Rgba8,
    )
    .unwrap();
}

#[path = "panel_virtualization_tests/commit_form.rs"]
mod commit_form;
#[path = "panel_virtualization_tests/drawer_labels.rs"]
mod drawer_labels;
#[path = "panel_virtualization_tests/navigator_repaint.rs"]
mod navigator_repaint;
#[path = "panel_virtualization_tests/panel_tabs.rs"]
mod panel_tabs;
#[path = "panel_virtualization_tests/tags.rs"]
mod tags;
#[path = "panel_virtualization_tests/worktrees_scroll.rs"]
mod worktrees_scroll;
