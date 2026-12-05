//! Tab expansion and the commit checkbox in both views.

use super::*;

#[test]
fn inline_diff_expands_tabs_before_rendering() {
    diff_expands_tabs_before_rendering(false);
}

#[test]
fn split_diff_expands_tabs_before_rendering() {
    diff_expands_tabs_before_rendering(true);
}

pub(super) fn diff_expands_tabs_before_rendering(split: bool) {
    use crate::features::git::diff_document::DiffDocument;
    use crate::features::git::{DiffTarget, diff::parse_unified};
    use lgui::application::AppView;
    use lgui::core::UiScale;
    use lgui::session::UiSession;
    use std::sync::Arc;

    let diff = parse_unified(
        "diff --git a/a.vue b/a.vue\n--- a/a.vue\n+++ b/a.vue\n@@ -1,2 +1,2 @@\n \tend\n-\t\t<div>\n+a\t中\tb\n",
    )
    .unwrap();
    let document = DiffDocument::from_unified(
        "repo".into(),
        "a.vue".into(),
        DiffTarget::IndexToWorktree,
        diff,
    );
    let viewport = UiRect::new(0.0, 0.0, 600.0, 100.0);
    let view: AppView = Arc::new(move |_| {
        if split {
            render_split(viewport, &document, 0.0, 0.0, 0.5)
        } else {
            render_inline(viewport, &document.rows, 0.0, 0.0)
        }
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let rendered = session
        .tree()
        .nodes()
        .iter()
        .filter_map(|node| node.text.as_deref())
        .collect::<Vec<_>>();
    for expected in ["    end", "        <div>", "a   中  b"] {
        assert!(rendered.contains(&expected), "rendered text: {rendered:?}");
    }
    assert!(rendered.iter().all(|text| !text.contains('\t')));
}

#[test]
fn a_change_against_head_offers_a_commit_checkbox_in_both_views() {
    use crate::features::git::commit_selection::CommitChoice;
    use crate::features::git::diff::parse_unified;
    use crate::features::git::{ChangeDiff, DiffContent};
    use crate::features::git::{ChangeGroup, DiffRequest, DiffTarget};
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, Point, PointerButton, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::{Arc, Mutex};

    for split in [false, true] {
        let exposed = Arc::new(Mutex::new(None::<AppContext>));
        let output = exposed.clone();
        let viewport = UiRect::new(0.0, 0.0, 700.0, 600.0);
        let view: AppView = Arc::new(move |cx| {
            let state = AppContext::detached(cx.state_with(|| {
                let mut app = AppState::new();
                app.git.ui.split_diff = split;
                app.workspace.open_diff(DiffDocument::from_content(
                    DiffRequest {
                        repository_root: "repo".into(),
                        path: PathBuf::new(),
                        target: DiffTarget::Changes,
                    },
                    DiffContent::Changes(["a.txt", "b.txt"].into_iter().map(|path| ChangeDiff {
                        path: path.into(),
                        target: DiffTarget::HeadToWorktree,
                        group: ChangeGroup::Unstaged,
                        content: Ok(DiffContent::Unified(
                            parse_unified(
                                "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n one\n-two\n+three\n",
                            )
                            .unwrap(),
                        )),
                    }).collect()),
                ));
                app
            }));
            *output.lock().unwrap() = Some(state.clone());
            let id = cx.use_stable_id();
            let focus = cx.focus_handle(id);
            render(
                PaneId::new(1),
                viewport,
                state,
                cx.state(crate::features::git::GitStoreSnapshot::default()),
                focus,
            )
        });
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let assert_checks = |session: &UiSession, expected: usize| {
            let checks = session
                .tree()
                .nodes()
                .iter()
                .filter(|node| {
                    node.semantics.as_ref().is_some_and(|s| {
                        s.name.as_deref() == Some("Include this change in the commit")
                            && s.state.checked == Some(true)
                    })
                })
                .collect::<Vec<_>>();
            assert_eq!(checks.len(), expected, "split={split}");
            for checkbox in checks {
                let icons = checkbox
                    .children
                    .iter()
                    .filter_map(|id| session.tree().node(id))
                    .filter(|node| node.icon_key.as_deref() == Some("check"))
                    .collect::<Vec<_>>();
                assert_eq!(
                    icons.len(),
                    1,
                    "each selected box needs its tick, split={split}"
                );
                let icon = icons[0];
                assert_eq!(
                    icon.parent.as_ref(),
                    Some(&checkbox.id),
                    "ticks must belong to their own checkbox, split={split}"
                );
                assert!(
                    icon.layout_rect.left >= checkbox.layout_rect.left
                        && icon.layout_rect.right <= checkbox.layout_rect.right
                        && icon.layout_rect.top >= checkbox.layout_rect.top
                        && icon.layout_rect.bottom <= checkbox.layout_rect.bottom,
                    "ticks must stay inside their own checkbox, split={split}"
                );
            }
            assert_eq!(
                session
                    .tree()
                    .nodes()
                    .iter()
                    .filter(|node| node.icon_key.as_deref() == Some("check"))
                    .count(),
                expected,
                "each checked block needs a separate icon, split={split}"
            );
        };
        assert_checks(&session, 2);
        let find = |session: &UiSession| {
            session
                .tree()
                .nodes()
                .iter()
                .find(|node| {
                    node.semantics.as_ref().and_then(|s| s.name.as_deref())
                        == Some("Include this change in the commit")
                })
                .map(|node| node.hit_rect)
        };
        let rect = find(&session).unwrap_or_else(|| panic!("no checkbox, split={split}"));
        let point = Point::new(
            (rect.left + rect.right) / 2.0,
            (rect.top + rect.bottom) / 2.0,
        );
        let context = ApplicationContext::empty(Default::default());
        for event in [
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
                event,
                &context,
                &lgui::window::WindowId::new("diff-choose-test"),
            );
        }
        // One block, so unticking it leaves the file out of the commit.
        let state = exposed.lock().unwrap().clone().unwrap();
        assert_eq!(
            state
                .get()
                .git
                .ui
                .commit_selection
                .choice(std::path::Path::new("a.txt"), false),
            CommitChoice::Excluded,
            "split={split}"
        );
        session.render_view(&view, viewport, UiScale::ONE);
        assert_checks(&session, 1);
        assert_eq!(
            state
                .get()
                .git
                .ui
                .commit_selection
                .choice(std::path::Path::new("b.txt"), false),
            CommitChoice::Included,
            "the other file must remain selected, split={split}"
        );
        for event in [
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
                event,
                &context,
                &lgui::window::WindowId::new("diff-choose-test"),
            );
        }
        session.render_view(&view, viewport, UiScale::ONE);
        assert_checks(&session, 2);
    }
}
