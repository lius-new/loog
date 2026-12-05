use super::*;
use crate::app::state::AppState;
use crate::ui::git::branch_picker::*;
use lgui::prelude::State;
use std::sync::Arc;

#[test]
fn inline_worktree_action_targets_its_branch_without_switching() {
    use crate::ui::git::confirm::GitConfirmAction;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, Point, PointerButton, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::Mutex;

    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let viewport = UiRect::new(0.0, 0.0, 460.0, 420.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            let mut branches = sample();
            let mut occupied = branch("fix/login", false, false, None);
            occupied.worktree_path = Some(PathBuf::from("projects/loog-fix-login"));
            branches.insert(2, occupied);
            open_picker(&mut app, branches);
            let picker = app.git.ui.branch_picker.as_mut().unwrap();
            picker.repository = PathBuf::from("projects/loog");
            picker.repository_name = "loog".into();
            picker.anchor_x = 8.0;
            picker.selected = 2;
            if let BranchListing::Ready { worktrees, .. } = &mut picker.listing {
                *worktrees = vec![
                    worktree("projects/loog", "main"),
                    worktree("projects/loog-fix-login", "fix/login"),
                    worktree("projects/loog-fix-login-review", "fix/login"),
                ]
                .into();
            }
            app
        }));
        let store = cx.state_with(GitStoreSnapshot::default);
        *output.lock().unwrap() = Some(state.clone());
        let app = state.get();
        let input_id = cx.use_stable_id();
        let input_focus = cx.focus_handle(input_id.clone());
        let root = panel(viewport, VisualStyle::filled(theme::c().bg));
        if let Some(picker) = app.git.ui.branch_picker.as_ref() {
            root.child(render(
                viewport,
                crate::ui::git::branch_picker::Placement {
                    edge: 24.0,
                    above: false,
                },
                picker,
                app.git.ui.branch_picker_input.text(),
                crate::app::git_view::binding(&state, &store),
                store.clone().into(),
                crate::ui::git::branch_picker::PickerField {
                    focus: input_focus,
                    id: input_id,
                },
            ))
        } else {
            root
        }
    });
    let context = ApplicationContext::empty(Default::default());
    let _text = crate::ui::test_support::install_text_environment(&context);
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let node = session
        .tree()
        .nodes()
        .iter()
        .find(|node| {
            node.semantics
                .as_ref()
                .and_then(|semantics| semantics.name.as_deref())
                == Some("Check out feature in a new worktree")
        })
        .expect("Selected branch has an inline worktree action");
    let rect = node.layout_rect;
    let point = Point::new(
        (rect.left + rect.right) / 2.0,
        (rect.top + rect.bottom) / 2.0,
    );
    assert!(rect.height() < ROW_H);

    if let Some(path) = std::env::var_os("LOOG_BRANCH_PICKER_PREVIEW") {
        use lgui::core::PhysicalRect;
        use lgui::icons::IconRegistration;
        use lgui::renderer::{FrameInfo, FrameReason};
        let icons = crate::app::svg_icons();
        context
            .resources()
            .provide(IconRegistration(Arc::new(icons)));
        let scale = UiScale::new(2.0);
        let mut surface = crate::ui::test_support::TestSurface::new(4 * 1024 * 1024);
        let frame = FrameInfo::new(
            PhysicalRect::new(0, 0, 920, 840),
            &[],
            scale,
            FrameReason::SceneChange,
            true,
        );
        lgui::assets::backend::with_render_resources(
            &context,
            lgui::RenderResources::new(),
            || {
                surface
                    .draw(&session.tree().scene().project_to_physical(scale), &frame)
                    .unwrap();
            },
        );
        let mut pixels = surface.pixels().to_vec();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        image::save_buffer(path, &pixels, 920, 840, image::ColorType::Rgba8).unwrap();
        state.update(|app| app.git.ui.branch_picker.as_mut().unwrap().selected = 2);
        session.render_view(&view, viewport, UiScale::ONE);
    }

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
        let events = session.handle_input(input);
        session.dispatch_output(
            events,
            &context,
            &lgui::window::WindowId::new("branch-worktree-action-test"),
        );
        session.render_view(&view, viewport, UiScale::ONE);
    }
    let app = state.get();
    assert!(app.git.ui.branch_picker.is_none());
    assert_eq!(
        app.git.ui.confirm.unwrap().action,
        GitConfirmAction::CreateWorktree {
            repository: PathBuf::from("projects/loog"),
            path: PathBuf::from("projects/loog-feature"),
            checkout: Checkout::Switch("feature".into()),
        }
    );
}

fn worktree(path: &str, branch: &str) -> WorktreeInfo {
    WorktreeInfo {
        path: path.into(),
        oid: "abc".into(),
        branch: Some(branch.into()),
        bare: false,
        detached: false,
        locked: None,
    }
}

#[test]
fn every_worktree_of_a_branch_gets_its_own_child_row() {
    let mut app = AppState::new();
    open_picker(&mut app, sample());
    let picker = app.git.ui.branch_picker.as_mut().unwrap();
    if let BranchListing::Ready { worktrees, .. } = &mut picker.listing {
        *worktrees = vec![
            worktree("/repo-feature", "feature"),
            worktree("/repo-feature-review", "feature"),
        ]
        .into();
    }
    let expanded = picker_rows(picker, "feature");
    assert_eq!(
        names(&expanded),
        [
            "[LOCAL]",
            "feature",
            "@/repo-feature",
            "@/repo-feature-review"
        ]
    );
    assert_eq!(selectable(&expanded).len(), 3);
    picker.collapsed_worktrees.insert("feature".into());
    assert_eq!(
        names(&picker_rows(picker, "feature")),
        ["[LOCAL]", "feature"]
    );
}

fn branch(name: &str, remote: bool, current: bool, upstream: Option<&str>) -> BranchInfo {
    BranchInfo {
        name: name.into(),
        remote,
        current,
        oid: "0".into(),
        upstream: upstream.map(Into::into),
        worktree_path: None,
    }
}

fn sample() -> Vec<BranchInfo> {
    vec![
        branch("feature", false, false, None),
        branch("main", false, true, Some("origin/main")),
        branch("origin/main", true, false, None),
        branch("origin/release/1.0", true, false, None),
    ]
}

fn names(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .map(|row| match row {
            Row::Header(label) => format!("[{label}]"),
            Row::Create(name) => format!("+{name}"),
            Row::Branch(branch) => branch.name.clone(),
            Row::Worktree(worktree) => format!("@{}", worktree.path.display()),
        })
        .collect()
}

#[test]
fn lists_current_branch_first_then_remotes() {
    assert_eq!(
        names(&rows(&sample(), "")),
        [
            "[LOCAL]",
            "main",
            "feature",
            "[REMOTE]",
            "origin/main",
            "origin/release/1.0"
        ]
    );
}

#[test]
fn filters_case_insensitively_and_offers_to_create() {
    assert_eq!(
        names(&rows(&sample(), "REL")),
        ["+REL", "[REMOTE]", "origin/release/1.0"]
    );
    // An existing name, local or remote, is not offered for creation.
    assert_eq!(names(&rows(&sample(), "feature")), ["[LOCAL]", "feature"]);
    assert_eq!(
        names(&rows(&sample(), "origin/main")),
        ["[REMOTE]", "origin/main"]
    );
    assert_eq!(names(&rows(&sample(), "no such")), Vec::<String>::new());
}

#[test]
fn rejects_invalid_branch_names() {
    for name in [
        "", "-x", "a..b", "a b", "a~1", "x.lock", "a/", "/a", "@", "a@{1",
    ] {
        assert!(!valid_branch_name(name), "{name:?}");
    }
    for name in ["topic", "feature/login", "fix-1.2"] {
        assert!(valid_branch_name(name), "{name:?}");
    }
}

#[test]
fn remote_rows_reuse_matching_local_branches() {
    let branches = sample();
    let remote = |name: &str| Row::Branch(branch(name, true, false, None));
    // Tracked by the current branch: nothing to do.
    assert_eq!(checkout_for(&remote("origin/main"), &branches), None);
    assert_eq!(
        checkout_for(&remote("origin/release/1.0"), &branches),
        Some(Checkout::Track("origin/release/1.0".into()))
    );
    assert_eq!(
        checkout_for(&remote("origin/feature"), &branches),
        Some(Checkout::Switch("feature".into()))
    );
    assert_eq!(
        checkout_for(&Row::Branch(branches[0].clone()), &branches),
        Some(Checkout::Switch("feature".into()))
    );
    assert_eq!(
        checkout_for(&Row::Branch(branches[1].clone()), &branches),
        None
    );
    assert_eq!(
        checkout_for(&Row::Create("topic".into()), &branches),
        Some(Checkout::Create("topic".into()))
    );
}

#[test]
fn occupied_local_and_tracking_branches_open_their_worktree() {
    let mut branches = sample();
    let path = PathBuf::from("../repo-feature");
    branches[0].worktree_path = Some(path.clone());
    branches[0].upstream = Some("origin/feature".into());
    let expected = Some(Checkout::OpenWorktree {
        branch: "feature".into(),
        path,
    });
    assert_eq!(
        checkout_for(&Row::Branch(branches[0].clone()), &branches),
        expected
    );
    let remote = Row::Branch(branch("origin/feature", true, false, None));
    assert_eq!(checkout_for(&remote, &branches), expected);
    assert_eq!(worktree_checkout_for(&remote, &branches), None);
    assert_eq!(
        worktree_checkout_for(&Row::Branch(branches[1].clone()), &branches),
        None
    );
    // A remote with no local branch is available for a new tracking worktree.
    let remote = Row::Branch(branch("origin/release/1.0", true, false, None));
    assert_eq!(
        worktree_checkout_for(&remote, &branches),
        Some(Checkout::Track("origin/release/1.0".into()))
    );
}

fn open_picker(app: &mut AppState, branches: Vec<BranchInfo>) {
    app.git.ui.branch_picker = Some(BranchPicker {
        repository: PathBuf::from("repo"),
        repository_name: "repo".into(),
        anchor_x: 0.0,
        listing: BranchListing::Ready {
            branches: branches.into(),
            worktrees: Arc::from([]),
        },
        collapsed_worktrees: BTreeSet::new(),
        selected: 0,
        scroll: 0.0,
        query: String::new(),
        sequence: 1,
        restore_terminal: false,
        non_primary_press: false,
    });
}

#[test]
fn selection_wraps_and_resets_when_the_filter_changes() {
    let mut app = AppState::new();
    open_picker(&mut app, sample());
    move_selection(&mut app.git, -1);
    assert_eq!(app.git.ui.branch_picker.as_ref().unwrap().selected, 3);
    move_selection(&mut app.git, 1);
    assert_eq!(app.git.ui.branch_picker.as_ref().unwrap().selected, 0);
    move_selection(&mut app.git, 1);
    app.git.ui.branch_picker_input.set_text("rel");
    let picker = app.git.ui.branch_picker.as_ref().unwrap();
    assert_eq!(picker.view("rel"), (0, 0.0));
}

#[test]
fn keyboard_selection_scrolls_into_view() {
    let mut app = AppState::new();
    let branches = (0..30)
        .map(|index| branch(&format!("b{index:02}"), false, index == 0, None))
        .collect();
    open_picker(&mut app, branches);
    move_selection(&mut app.git, -1);
    let picker = app.git.ui.branch_picker.as_ref().unwrap();
    assert_eq!(picker.selected, 29);
    // Header plus 30 rows, scrolled so the last row ends at the bottom.
    assert_eq!(picker.scroll, HEADER_H + 30.0 * ROW_H - MAX_LIST_H);
    move_selection(&mut app.git, 1);
    assert_eq!(app.git.ui.branch_picker.as_ref().unwrap().scroll, 0.0);
}
