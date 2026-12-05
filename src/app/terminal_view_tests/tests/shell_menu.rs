//! The shell menu and the plus button.

use super::*;

#[test]
fn shell_menu_only_selects_available_profiles_and_plus_creates_selected_shell() {
    use crate::domain::application_layout::ApplicationLayout;
    use crate::features::terminal::profiles::ShellProfile;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::Mutex;
    let viewport = UiRect::new(0.0, 0.0, 400.0, 400.0);
    let exposed = Arc::new(Mutex::new(
        None::<(AppContext, crate::app::terminal_binding::TerminalStore)>,
    ));
    let output = exposed.clone();
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            app.preferences.values_mut().terminal_profiles = (1..=10)
                .map(|id| ShellProfile {
                    id,
                    name: format!("Custom {id}"),
                    program: std::env::current_exe().unwrap(),
                    args: vec![format!("--profile={id}")],
                })
                .collect();
            app.preferences.values_mut().shell_options = app
                .preferences
                .values_mut()
                .terminal_profiles
                .iter()
                .map(crate::infrastructure::terminal::profiles::custom)
                .collect();
            app.preferences.values_mut().shell_options[0].program = None;
            let mut layout = ApplicationLayout::initial(viewport.into(), 40.0, 40.0, 200.0);
            layout.attach(1);
            app.layout.application_layout = Some(layout);
            app.terminal.ui.terminal_shell_menu = true;
            app.explorer
                .model
                .restore(vec!["workspace-root".into()], vec![]);
            app
        }));
        let tabs = crate::app::terminal_binding::test_store(cx, Some(state.clone()), || {
            let mut tabs = TerminalTabs::new();
            tabs.set_profiles(&state.get().preferences.values().terminal_profiles);
            tabs.restore_directories(&[Some("remembered-cwd".into())]);
            tabs
        });
        *output.lock().unwrap() = Some((state.clone(), tabs.clone()));
        let id = cx.use_stable_id();
        let focus = cx.focus_handle(id.clone());
        let editor_id = cx.use_stable_id();
        let editor_focus = cx.focus_handle(editor_id);
        let controller = tabs.get().active().unwrap().controller.clone();
        group(viewport).child(render(
            viewport,
            state,
            Seat {
                editor_focus,
                terminal_focus: focus,
                terminal_id: id,
                terminal_tabs: tabs,
                application: Arc::new(ApplicationHandle::new(|task| task(), || {})),
                cursor_blink_visible: true,
            },
            controller,
            viewport.height(),
        ))
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let (state, tabs) = exposed.lock().unwrap().clone().unwrap();
    let context = ApplicationContext::empty(Default::default());
    fn click(
        session: &mut UiSession,
        context: &ApplicationContext,
        view: &AppView,
        viewport: UiRect,
        point: Point,
    ) {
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
            let events = session.handle_input(event);
            session.dispatch_output(
                events,
                context,
                &lgui::window::WindowId::new("shell-menu-test"),
            );
            session.render_view(view, viewport, UiScale::ONE);
        }
    }
    fn label_point(session: &UiSession, label: &str) -> Point {
        let node = session
            .tree()
            .nodes()
            .iter()
            .find(|n| {
                n.text
                    .as_deref()
                    .is_some_and(|text| text.starts_with(label))
            })
            .unwrap_or_else(|| panic!("missing menu label {label}"));
        Point::new(
            (node.layout_rect.left + node.layout_rect.right) * 0.5,
            (node.layout_rect.top + node.layout_rect.bottom) * 0.5,
        )
    }
    let original = tabs.get().active().unwrap().clone();
    let point = label_point(&session, "Custom 1");
    click(&mut session, &context, &view, viewport, point);
    assert_eq!(tabs.get().tabs().len(), 1);
    assert!(state.get().terminal.ui.terminal_shell_selection.is_none());
    assert!(state.get().terminal.ui.terminal_shell_menu);
    // Hovering an available row highlights it; an unavailable row stays plain.
    let row_fill = |session: &UiSession, kind: &str| {
        let id = UiId::owned(format!("terminal-shell-{kind}"));
        session
            .tree()
            .nodes()
            .iter()
            .find(|n| n.id == id)
            .unwrap_or_else(|| panic!("missing row {kind}"))
            .style
            .fill
    };
    let hover = |session: &mut UiSession, point: Point| {
        let events = session.handle_input(InputEvent::PointerMove(PointerData::mouse(point)));
        session.dispatch_output(
            events,
            &context,
            &lgui::window::WindowId::new("shell-menu-test"),
        );
        // One render is enough: the highlight must not wait for a second frame.
        session.render_view(&view, viewport, UiScale::ONE);
    };
    assert_eq!(row_fill(&session, "Custom(2)"), None);
    // Every terminal popup draws its rows in the same size.
    let label_height = |session: &UiSession, label: &str| {
        session
            .tree()
            .nodes()
            .iter()
            .find(|n| n.text.as_deref().is_some_and(|t| t.starts_with(label)))
            .and_then(|n| n.text_style.as_ref())
            .map(|style| style.height)
    };
    assert_eq!(label_height(&session, "Custom 2"), Some(theme::UI_SIZE));
    let unavailable = label_point(&session, "Custom 1");
    hover(&mut session, unavailable);
    assert_eq!(row_fill(&session, "Custom(1)"), None);
    let available = label_point(&session, "Custom 2");
    hover(&mut session, available);
    assert_eq!(row_fill(&session, "Custom(2)"), Some(theme::c().selection));
    assert_eq!(
        state.get().terminal.ui.terminal_menu_hover.as_deref(),
        Some("terminal-shell-Custom(2)")
    );
    // Moving within the same row changes no state, so nothing is re-rendered for it.
    let before = state.get().terminal.ui.terminal_menu_hover.clone();
    hover(&mut session, Point::new(available.x + 1.0, available.y));
    assert_eq!(state.get().terminal.ui.terminal_menu_hover, before);
    // Moving onto a row that cannot be chosen drops the highlight.
    hover(&mut session, unavailable);
    assert_eq!(row_fill(&session, "Custom(2)"), None);
    assert!(state.get().terminal.ui.terminal_menu_hover.is_none());
    hover(&mut session, available);
    assert_eq!(row_fill(&session, "Custom(2)"), Some(theme::c().selection));
    // A press outside the menu closes it, and the chevron button toggles it
    // shut instead of closing and reopening it.
    click(
        &mut session,
        &context,
        &view,
        viewport,
        Point::new(2.0, 2.0),
    );
    assert!(!state.get().terminal.ui.terminal_shell_menu);
    let chevron = named_point(&session, "Choose shell");
    click(&mut session, &context, &view, viewport, chevron);
    assert!(state.get().terminal.ui.terminal_shell_menu);
    click(&mut session, &context, &view, viewport, chevron);
    assert!(!state.get().terminal.ui.terminal_shell_menu);
    state.update(|app| {
        app.terminal.ui.terminal_shell_menu = true;
        app.terminal.ui.terminal_shell_scroll = 9;
    });
    session.render_view(&view, viewport, UiScale::ONE);
    let point = label_point(&session, "Custom 10");
    click(&mut session, &context, &view, viewport, point);
    assert_eq!(tabs.get().tabs().len(), 1);
    assert_eq!(tabs.get().active_id(), Some(original.id));
    assert_eq!(
        tabs.get().active().unwrap().controller.shell(),
        original.controller.shell()
    );
    assert_eq!(
        state.get().terminal.ui.terminal_shell_selection,
        Some(ShellKind::Custom(10))
    );
    assert!(!state.get().terminal.ui.terminal_shell_menu);
    // The header keeps no shell label; the + button names the chosen shell.
    let plus = named_point(&session, "New terminal: Custom 10");
    click(&mut session, &context, &view, viewport, plus);
    assert_eq!(tabs.get().tabs().len(), 2);
    let tab = tabs.get().active().unwrap().clone();
    assert_eq!(tab.controller.shell(), ShellKind::Custom(10));
    assert_eq!(tab.controller.short_label(), "Custom 10");
    assert_eq!(tab.cwd, Some("workspace-root".into()));
    assert_eq!(original.cwd, Some("remembered-cwd".into()));
    assert_eq!(
        state
            .get()
            .layout
            .application_layout
            .as_ref()
            .unwrap()
            .default_terminal_active(),
        Some(tab.id)
    );
    assert!(!state.get().terminal.ui.terminal_shell_menu);
}
