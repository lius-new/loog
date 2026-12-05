use super::*;
use crate::app::state::AppState;
use crate::ui::git::confirm::render;
use crate::ui::git::confirm::*;
use lgui::application::{AppView, ApplicationContext};
use lgui::core::{InputEvent, Point, PointerButton, PointerData, UiScale};
use lgui::prelude::State;
use lgui::session::UiSession;
use std::sync::{Arc, Mutex};

#[test]
fn worktree_form_shows_destination_and_cancels_at_normal_and_narrow_widths() {
    for width in [640.0, 360.0] {
        let exposed = Arc::new(Mutex::new(None::<AppContext>));
        let output = exposed.clone();
        let viewport = UiRect::new(0.0, 0.0, width, 420.0);
        let destination = PathBuf::from(r"D:\Documents\cprojects\loog-feature-login");
        let expected_path = crate::ui::display_path(&destination);
        let view: AppView = Arc::new(move |cx| {
            let state = AppContext::detached(cx.state_with(|| {
                let mut app = AppState::new();
                app.git.ui.confirm = Some(GitConfirm {
                    title: "New Worktree".into(),
                    message: String::new(),
                    confirm_label: "Create",
                    destructive: false,
                    action: GitConfirmAction::CreateWorktree {
                        repository: PathBuf::from(r"D:\Documents\cprojects\loog"),
                        path: destination.clone(),
                        checkout: Checkout::Switch("feature/login".into()),
                    },
                    restore_terminal: false,
                });
                app
            }));
            let store = cx.state_with(GitStoreSnapshot::default);
            let dialog_id = cx.use_stable_id();
            *output.lock().unwrap() = Some(state.clone());
            let root = panel(viewport, VisualStyle::filled(theme::c().bg));
            if let Some(confirm) = state.get().git.ui.confirm {
                root.child(render(
                    viewport,
                    &confirm,
                    crate::app::git_view::binding(&state, &store),
                    store.clone().into(),
                    dialog_id,
                    cx.focus_handle(UiId::new(crate::ui::git::confirm::TAG_INPUT_ID)),
                ))
            } else {
                root
            }
        });
        let context = ApplicationContext::empty(Default::default());
        let _text = crate::ui::test_support::install_text_environment(&context);
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let find = |name: &str| {
            session
                .tree()
                .nodes()
                .iter()
                .find(|node| node.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some(name))
                .unwrap_or_else(|| panic!("Missing dialog control: {name}"))
        };
        let location = find("Worktree location");
        assert_eq!(
            location.semantics.as_ref().unwrap().value.as_deref(),
            Some(expected_path.as_str())
        );
        assert!(location.layout_rect.left >= viewport.left);
        assert!(location.layout_rect.right <= find("Choose worktree location").layout_rect.left);
        let cancel = find("Cancel").layout_rect;
        assert!(find("Create").layout_rect.right <= viewport.right);

        if width == 640.0
            && let Some(path) = std::env::var_os("LOOG_WORKTREE_DIALOG_PREVIEW")
        {
            use lgui::core::PhysicalRect;
            use lgui::icons::IconRegistration;
            use lgui::renderer::{FrameInfo, FrameReason};
            context
                .resources()
                .provide(IconRegistration(Arc::new(crate::app::svg_icons())));
            let scale = UiScale::new(2.0);
            let mut surface = crate::ui::test_support::TestSurface::new(8 * 1024 * 1024);
            let frame = FrameInfo::new(
                PhysicalRect::new(0, 0, 1280, 840),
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
            image::save_buffer(path, &pixels, 1280, 840, image::ColorType::Rgba8).unwrap();
        }

        let point = Point::new(
            (cancel.left + cancel.right) / 2.0,
            (cancel.top + cancel.bottom) / 2.0,
        );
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
                &lgui::window::WindowId::new("worktree-dialog-test"),
            );
            session.render_view(&view, viewport, UiScale::ONE);
        }
        assert!(
            exposed
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .get()
                .git
                .ui
                .confirm
                .is_none()
        );
    }
}
