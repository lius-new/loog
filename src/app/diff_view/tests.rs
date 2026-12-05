use super::*;
use crate::features::git::GitStoreSnapshot;
use crate::features::git::{DiffTarget, diff_document::DiffDocument};
use crate::ui::editor::view::SCROLLBAR_SIZE;
use crate::ui::{
    diff_editor::{current_change_number, render_inline, render_split, split_middle},
    theme,
};
use lgui::prelude::State;
use std::path::PathBuf;

mod overview;
mod scrollbars;
mod selection;
mod split;
mod tabs_and_commit;

#[test]
fn diff_views_zoom_with_the_editor_font_shortcuts() {
    use crate::features::git::diff::parse_unified;
    let document = DiffDocument::from_unified(
        "repo".into(),
        "a.txt".into(),
        DiffTarget::IndexToWorktree,
        parse_unified(
            "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n start\n-old\n+new\n",
        )
        .unwrap(),
    );
    let mut app = AppState::new();
    app.workspace.open_diff(document);
    app.editor.focused = true;
    assert_eq!(app.main_surface(), crate::app::state::MainSurface::Diff);
    let before = app.preferences.values().editor_font.size;
    app.apply(Action::IncreaseFontSize);
    assert_eq!(app.preferences.values().editor_font.size, before + 1);
}
fn render(
    pane: PaneId,
    rect: UiRect,
    state: AppContext,
    store: State<GitStoreSnapshot>,
    focus: UiFocusHandle,
) -> Element {
    let binding = crate::app::editor_view::binding(state.clone(), store.clone(), pane, rect);
    super::render(
        pane,
        rect,
        state.clone(),
        crate::app::git_view::binding(&state, &store),
        lgui::core::UiId::new("diff-test-surface"),
        focus,
        binding,
    )
}

fn sample_overview(extra_files: usize) -> DiffDocument {
    use crate::features::git::{
        ChangeDiff, ChangeGroup, DiffContent, DiffRequest, diff::parse_unified,
    };
    let file = |path: &str, group, target, patch: &str| ChangeDiff {
        path: path.into(),
        group,
        target,
        content: Ok(DiffContent::Unified(parse_unified(patch).unwrap())),
    };
    let mut files = vec![
        file(
            "src/app.rs",
            ChangeGroup::Staged,
            DiffTarget::HeadToIndex,
            "diff --git a/src/app.rs b/src/app.rs\n--- a/src/app.rs\n+++ b/src/app.rs\n@@ -1,3 +1,3 @@\n pub fn render() {\n-    open_diff(file);\n+    open_changes(repository, file);\n }\n",
        ),
        file(
            "src/ui/git_panel.rs",
            ChangeGroup::Unstaged,
            DiffTarget::IndexToWorktree,
            "diff --git a/src/ui/git_panel.rs b/src/ui/git_panel.rs\n--- a/src/ui/git_panel.rs\n+++ b/src/ui/git_panel.rs\n@@ -1,3 +1,3 @@\n fn on_click() {\n-    show_file_diff();\n+    show_all_changes();\n }\n",
        ),
        ChangeDiff {
            path: "notes/review.md".into(),
            group: ChangeGroup::Untracked,
            target: DiffTarget::IndexToWorktree,
            content: Ok(DiffContent::Untracked(
                "# Review notes\n\nOne Changes tab for the whole repository.\n".into(),
            )),
        },
    ];
    files.extend((0..extra_files).map(|index| ChangeDiff {
        path: format!("generated/file-{index:04}.txt").into(),
        group: ChangeGroup::Untracked,
        target: DiffTarget::IndexToWorktree,
        content: Ok(DiffContent::Untracked("first\nsecond\nthird\n".into())),
    }));
    DiffDocument::from_content(
        DiffRequest {
            repository_root: "loog".into(),
            path: PathBuf::new(),
            target: DiffTarget::Changes,
        },
        DiffContent::Changes(files),
    )
}

/// The text a view shows for `document`.
fn texts_of(document: DiffDocument) -> Vec<String> {
    use lgui::application::AppView;
    use lgui::core::UiScale;
    use lgui::session::UiSession;
    use std::sync::Arc;
    let viewport = UiRect::new(0.0, 0.0, 600.0, 300.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            app.workspace.open_diff(document.clone());
            app
        }));
        let store = cx.state_with(GitStoreSnapshot::default);
        let id = cx.use_stable_id();
        render(
            state.get().workspace.active_pane(),
            viewport,
            state,
            store,
            cx.focus_handle(id),
        )
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    session
        .tree()
        .nodes()
        .iter()
        .filter_map(|node| node.text.as_ref().map(|text| text.to_string()))
        .collect()
}

#[derive(Default)]
struct TestClipboard(std::sync::Mutex<Option<String>>);

impl lgui::services::Clipboard for TestClipboard {
    fn read_text(&self) -> Result<Option<String>, lgui::services::ClipboardError> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn write_text(&self, text: &str) -> Result<(), lgui::services::ClipboardError> {
        *self.0.lock().unwrap() = Some(text.to_owned());
        Ok(())
    }
}
