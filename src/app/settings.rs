//! Application settings commands, font coordination and view composition.
use crate::app::context::AppContext;
use crate::app::state::AppState;
use crate::domain::identity::PaneId;
use crate::ui::components::state_access::StateAccess;
use crate::ui::fonts::{FontSettings, join_stack, parse_stack};
use crate::ui::settings::{self, FontTarget};
use crate::ui::settings_binding::{Binding, Command, FontView, Frame};
use lgui::prelude::{Element, UiRect};
pub fn frame(app: &AppState) -> Frame {
    frame_in(app, app.workspace.active_pane())
}
/// The frame of the Settings page shown in `pane`; its scroll belongs to that pane's tab,
/// not to whichever pane has focus.
pub fn frame_in(app: &AppState, pane: PaneId) -> Frame {
    Frame {
        fonts: FontView {
            picker: app.settings_ui.font_picker,
            filter: app.settings_ui.font_filter.text().to_owned(),
            scroll: if app.settings_ui.font_scroll.1 == app.settings_ui.font_filter.text() {
                app.settings_ui.font_scroll.0
            } else {
                0
            },
            terminal_custom: app.settings_ui.terminal_custom,
        },
        prefs: app.settings(),
        scroll: app.workspace.scroll(pane),
        profile: crate::app::terminal_profiles::settings_frame(app),
        terminal_ui: app.terminal.ui.clone(),
        about: app
            .update
            .about(&crate::features::update::Version::current()),
        query: app.settings_ui.query.text().to_owned(),
        area: app.settings_ui.area,
        more: app.settings_ui.more.clone(),
        recent: app.settings_ui.recent.clone(),
        select: app.settings_ui.select,
        assoc_error: app.settings_ui.assoc_error.clone(),
    }
}
pub fn binding(state: &AppContext, pane: PaneId) -> Binding {
    let reader = state.clone();
    let writer = state.clone();
    let updater = state.clone();
    Binding::new(
        StateAccess::project(
            state.model(),
            |app| &app.settings_ui,
            |app| &mut app.settings_ui,
        ),
        crate::app::terminal_profiles::binding(state),
        move || frame_in(&reader.get(), pane),
        move |command| run_in(&writer, pane, command),
        move || crate::app::update::activate(&updater),
    )
}
pub fn render(pane: PaneId, rect: UiRect, state: AppContext, id: lgui::core::UiId) -> Element {
    settings::render(rect, binding(&state, pane), id)
}
pub fn run(state: &AppContext, command: Command) {
    let pane = state.get().workspace.active_pane();
    run_in(state, pane, command);
}
fn run_in(state: &AppContext, pane: PaneId, command: Command) {
    state.update(|app| {
        // Only commands that can change a setting are worth comparing before and after.
        let changes_settings = !matches!(
            command,
            Command::OpenArea(_)
                | Command::ToggleMore(_)
                | Command::SetQuery(_)
                | Command::ClearQuery
                | Command::ToggleSelect(_)
                | Command::CloseSelect
                | Command::FontPicker(_)
                | Command::FontPickerScroll(_)
                | Command::FontPickerScrollTo(_)
                | Command::FontFocus
                | Command::Scroll { .. }
                | Command::ScrollTo { .. }
        );
        let before = changes_settings.then(|| app.settings());
        apply(app, pane, command);
        if let Some(before) = before {
            record_recent(app, &before);
        }
    });
}

/// Puts every setting whose value differs from `before` at the front of the recent list.
fn record_recent(
    app: &mut AppState,
    before: &crate::infrastructure::settings_filesystem::Settings,
) {
    let after = app.settings();
    let mut changed: Vec<&'static str> = crate::features::settings::registry::defs()
        .iter()
        .filter(|def| def.get(before) != def.get(&after))
        .map(|def| def.key)
        .collect();
    if changed.is_empty() {
        return;
    }
    let recent = &mut app.settings_ui.recent;
    recent.retain(|key| !changed.contains(key));
    changed.append(recent);
    changed.truncate(RECENT_KEPT);
    *recent = changed;
}

/// How many recently changed settings are remembered; the page shows a few of them.
const RECENT_KEPT: usize = 20;

fn apply(app: &mut AppState, pane: PaneId, command: Command) {
    match command {
        Command::Set(key, value) => {
            app.settings_ui.select = None;
            edit_registered(app, key, |def, settings| def.set(settings, value))
        }
        Command::Reset(key) => edit_registered(app, key, |def, settings| def.reset(settings)),
        Command::ToggleSelect(key) => {
            let ui = &mut app.settings_ui;
            ui.select = (ui.select != Some(key)).then_some(key);
        }
        Command::CloseSelect => app.settings_ui.select = None,
        Command::ListMove(key, index, up) => {
            edit_list(app, key, |list, settings| list.shift(settings, index, up));
        }
        Command::ListRemove(key, index) => {
            edit_list(app, key, |list, settings| list.remove(settings, index));
        }
        Command::AddEncoding(id) => {
            app.settings_ui.select = None;
            edit_list(app, "encoding.candidates", |_, settings| {
                crate::features::settings::registry::List::add_encoding(settings, &id);
            });
        }
        Command::AddAssociation => {
            use crate::features::settings::registry::List;
            let pattern = app.settings_ui.assoc_pattern.text().to_owned();
            let language = app.settings_ui.assoc_language.text().to_owned();
            let mut settings = app.settings();
            match List::add_association(&mut settings, &pattern, &language) {
                Ok(()) => {
                    app.apply_settings(settings);
                    app.settings_ui.assoc_pattern.clear();
                    app.settings_ui.assoc_language.clear();
                    app.settings_ui.assoc_error = None;
                }
                Err(error) => app.settings_ui.assoc_error = Some(error),
            }
        }
        Command::OpenArea(area) => {
            app.settings_ui.select = None;
            app.settings_ui.assoc_error = None;
            app.settings_ui.area = area;
            app.settings_ui.query.clear();
            app.settings_ui.font_picker = None;
            let (x, _) = app.workspace.scroll(pane);
            app.workspace.set_scroll(pane, x, 0.0);
        }
        Command::ToggleMore(area) => {
            let more = &mut app.settings_ui.more;
            if let Some(at) = more.iter().position(|open| *open == area) {
                more.remove(at);
            } else {
                more.push(area);
            }
        }
        Command::SetQuery(text) => {
            app.settings_ui.query.set_text(text);
            let (x, _) = app.workspace.scroll(pane);
            app.workspace.set_scroll(pane, x, 0.0);
        }
        Command::ClearQuery => app.settings_ui.query.clear(),
        Command::UiScaleStep(up) => {
            app.preferences.values_mut().ui_scale =
                crate::features::settings::scale::step(app.preferences.values().ui_scale, up);
        }
        Command::UiScaleReset => app.preferences.values_mut().ui_scale = None,
        Command::FontAdd(target, name) => target.add_family(app, &name),
        Command::FontAddTyped(target) => {
            let ui = &app.settings_ui;
            let typed = ui.font_filter.text().trim().to_owned();
            let stack = target.stack(app);
            let name = crate::ui::font_catalog::matches(&typed, &stack)
                .first()
                .map_or(typed, |name| (*name).to_owned());
            target.add_family(app, &name);
        }
        Command::FontRemove(target, index) => {
            let mut stack = target.stack(app);
            if index < stack.len() {
                stack.remove(index);
                target.set_stack(app, &stack);
            }
        }
        Command::FontMove(target, index, up) => {
            let mut stack = target.stack(app);
            let to = if up {
                index.checked_sub(1)
            } else {
                Some(index + 1)
            };
            if let Some(to) = to.filter(|to| *to < stack.len() && index < stack.len()) {
                stack.swap(index, to);
                target.set_stack(app, &stack);
            }
        }
        Command::FontReset(target) => target.set_stack(app, &[]),
        Command::FontPicker(target) => {
            let open = app.settings_ui.font_picker != Some(target);
            app.settings_ui.font_picker = open.then_some(target);
            app.settings_ui.font_scroll = (0, String::new());
            app.settings_ui.font_filter.set_text("");
        }
        Command::FontPickerScroll(rows) => {
            scroll_font_list(app, |current| current as i64 + i64::from(rows));
        }
        Command::FontPickerScrollTo(row) => scroll_font_list(app, |_| row as i64),
        Command::FontFollow(follow) => {
            app.settings_ui.terminal_custom = !follow;
            let stack = if follow {
                Vec::new()
            } else {
                FontTarget::Editor.stack(app)
            };
            FontTarget::Terminal.set_stack(app, &stack);
            app.settings_ui.font_picker = None;
        }
        Command::FontFocus => app.terminal.ui.terminal_focused = false,
        Command::Scroll { delta, max } => {
            let (x, y) = app.workspace.scroll(pane);
            app.workspace
                .set_scroll(pane, x, (y - delta).clamp(0.0, max));
        }
        Command::ScrollTo { offset } => {
            let (x, _) = app.workspace.scroll(pane);
            app.workspace.set_scroll(pane, x, offset.max(0.0));
        }
    }
}
/// Edits the list setting `key` through the same path as [`edit_registered`].
fn edit_list(
    app: &mut AppState,
    key: &str,
    edit: impl FnOnce(
        crate::features::settings::registry::List,
        &mut crate::infrastructure::settings_filesystem::Settings,
    ),
) {
    use crate::features::settings::registry::Kind;
    edit_registered(app, key, |def, settings| {
        if let Kind::List(list) = def.kind {
            edit(list, settings);
        }
    });
}

/// Applies an edit of one registered setting through the same path a `settings.json` reload
/// takes, so every side effect of a changed value happens once, in one place.
fn edit_registered(
    app: &mut AppState,
    key: &str,
    edit: impl FnOnce(
        &crate::features::settings::registry::Def,
        &mut crate::infrastructure::settings_filesystem::Settings,
    ),
) {
    let Some(def) = crate::features::settings::registry::find(key) else {
        return;
    };
    let mut settings = app.settings();
    edit(def, &mut settings);
    app.apply_settings(settings);
}

/// Moves the open "Add font" list to the row `target(current)`, kept within
/// the list; a different filter than the one the scroll was set for starts
/// from the top.
fn scroll_font_list(app: &mut AppState, target_row: impl FnOnce(usize) -> i64) {
    let ui = &app.settings_ui;
    let Some(target) = ui.font_picker else {
        return;
    };
    let filter = ui.font_filter.text().to_owned();
    let total = crate::ui::font_catalog::matches(&filter, &target.stack(app)).len();
    let last = total.saturating_sub(crate::ui::settings_font::VISIBLE_ROWS);
    let current = if ui.font_scroll.1 == filter {
        ui.font_scroll.0
    } else {
        0
    };
    let next = target_row(current).clamp(0, last as i64) as usize;
    app.settings_ui.font_scroll = (next, filter);
}
impl FontTarget {
    pub(crate) fn get(self, app: &AppState) -> &FontSettings {
        match self {
            Self::Editor => &app.preferences.values().editor_font,
            Self::Terminal => &app.preferences.values().terminal_font,
        }
    }

    pub(crate) fn set(self, app: &mut AppState, font: FontSettings) {
        match self {
            Self::Editor => app.set_editor_font(font),
            Self::Terminal => app.set_terminal_font(font),
        }
    }

    /// The font names this target prefers, in priority order.
    pub(crate) fn stack(self, app: &AppState) -> Vec<String> {
        parse_stack(&self.get(app).family)
    }

    pub(crate) fn set_stack(self, app: &mut AppState, names: &[String]) {
        let font = FontSettings {
            family: join_stack(names),
            ..self.get(app).clone()
        };
        self.set(app, font);
    }

    /// Appends `name` unless the stack already has it, and closes the list.
    pub(crate) fn add_family(self, app: &mut AppState, name: &str) {
        let name = name.trim();
        let mut stack = self.stack(app);
        if !name.is_empty() && !stack.iter().any(|f| f.eq_ignore_ascii_case(name)) {
            stack.extend(parse_stack(name));
            self.set_stack(app, &stack);
        }
        app.settings_ui.font_picker = None;
        app.settings_ui.font_filter.set_text("");
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::keys::actions::Action;
    use crate::ui::fonts;

    #[test]
    fn interface_scale_commands_clamp_and_reset_without_changing_fonts() {
        use crate::features::settings::scale;
        use lgui::platform::dpi::ScalePreference;
        let state = crate::app::test_support::live(AppState::new());
        assert_eq!(
            crate::app::window::scale_preference(None),
            ScalePreference::Auto
        );
        run(&state, Command::UiScaleStep(true));
        assert_eq!(state.get().settings().ui_scale, Some(110));
        assert_eq!(
            crate::app::window::scale_preference(Some(110)),
            ScalePreference::Multiplier(1.1)
        );
        for _ in 0..30 {
            run(&state, Command::UiScaleStep(true));
        }
        assert_eq!(state.get().settings().ui_scale, Some(scale::MAX));
        for _ in 0..30 {
            run(&state, Command::UiScaleStep(false));
        }
        assert_eq!(state.get().settings().ui_scale, Some(scale::MIN));
        run(&state, Command::UiScaleReset);
        assert_eq!(state.get().settings().ui_scale, None);
        run(&state, Command::UiScaleStep(false));
        assert_eq!(state.get().settings().ui_scale, Some(90));
        assert_eq!(state.get().settings().editor_font, FontSettings::EDITOR);
        assert_eq!(state.get().settings().terminal_font, FontSettings::TERMINAL);

        state.update(|app| {
            let mut settings = app.settings();
            settings.ui_scale = Some(u16::MAX);
            app.apply_settings(settings);
        });
        assert_eq!(state.get().settings().ui_scale, Some(scale::MAX));
    }

    #[test]
    fn the_front_page_an_area_and_search_results_show_what_they_promise() {
        use crate::features::settings::registry::{Area, Value};
        use lgui::application::AppView;
        use lgui::core::UiScale;
        use lgui::session::UiSession;
        use std::sync::{Arc, Mutex};
        let exposed = Arc::new(Mutex::new(None::<AppContext>));
        let output = exposed.clone();
        let view: AppView = Arc::new(move |cx| {
            let state = AppContext::detached(cx.state_with(AppState::new));
            *output.lock().unwrap() = Some(state.clone());
            let pane = state.get().workspace.active_pane();
            render(
                pane,
                cx.viewport(),
                state,
                lgui::core::UiId::new("settings-test"),
            )
        });
        let mut session = UiSession::new();
        let viewport = UiRect::new(0.0, 0.0, 1000.0, 3000.0);
        session.render_view(&view, viewport, UiScale::ONE);
        let state = exposed.lock().unwrap().clone().unwrap();
        let texts = |session: &mut UiSession| {
            session.render_view(&view, viewport, UiScale::ONE);
            session
                .tree()
                .nodes()
                .iter()
                .filter_map(|node| node.text.as_deref().map(str::to_owned))
                .collect::<Vec<_>>()
        };
        let has = |texts: &[String], wanted: &str| texts.iter().any(|text| text == wanted);

        let front = texts(&mut session);
        assert!(
            has(&front, "RECENT") && has(&front, "ALL SETTINGS"),
            "{front:?}"
        );
        assert!(has(&front, "Settings you change show up here."));
        for area in Area::ALL {
            assert!(has(&front, area.name()), "{} is listed", area.name());
        }
        assert!(!has(&front, "Soft wrap"));

        run(&state, Command::Set("editor.soft_wrap", Value::Bool(true)));
        let front = texts(&mut session);
        assert!(has(&front, "Soft wrap"), "a changed setting is recent");
        assert!(has(&front, "Reset"));

        run(&state, Command::OpenArea(Some(Area::Editor)));
        let editor = texts(&mut session);
        assert!(
            has(&editor, "Editor") && has(&editor, "Settings"),
            "title and back button"
        );
        assert!(has(&editor, "Indent size") && has(&editor, "Vim mode"));
        assert!(
            !has(&editor, "Sticky scroll lines"),
            "advanced settings start folded"
        );
        assert!(has(&editor, "Show more settings"));
        assert!(has(&editor, "OTHER SETTINGS") && has(&editor, "Terminal"));
        run(&state, Command::ToggleMore(Area::Editor));
        assert!(has(&texts(&mut session), "Sticky scroll lines"));

        let closed = texts(&mut session);
        assert!(
            has(&closed, "LF") && !has(&closed, "CRLF"),
            "only the current option shows"
        );
        run(&state, Command::ToggleSelect("editor.new_file_line_ending"));
        assert!(has(&texts(&mut session), "CRLF"), "the options are listed");
        run(
            &state,
            Command::Set("editor.new_file_line_ending", Value::Text("crlf".into())),
        );
        let after = texts(&mut session);
        assert_eq!(
            state.get().settings_ui.select,
            None,
            "choosing closes the list"
        );
        assert!(has(&after, "CRLF") && !has(&after, "LF"), "{after:?}");

        run(&state, Command::OpenArea(Some(Area::Files)));
        let files = texts(&mut session);
        assert!(has(&files, "File associations") && has(&files, "Nothing listed."));
        assert!(has(&files, "Pattern, such as *.conf or docs/**/*.txt") && has(&files, "Add"));
        assert!(!has(&files, "Encodings to try"), "advanced until shown");
        run(&state, Command::ToggleMore(Area::Files));
        let files = texts(&mut session);
        assert!(
            has(&files, "Encodings to try") && has(&files, "GBK") && has(&files, "Add encoding")
        );
        run(&state, Command::ToggleSelect("encoding.candidates"));
        assert!(
            has(&texts(&mut session), "UTF-8"),
            "encodings not yet listed are offered"
        );
        run(&state, Command::AddEncoding("utf8".into()));
        let files = texts(&mut session);
        assert!(has(&files, "UTF-8") && state.get().settings_ui.select.is_none());
        run(&state, Command::AddAssociation);
        assert!(state.get().settings_ui.assoc_error.is_some());
        assert!(
            texts(&mut session).len() > files.len() - 2,
            "the refusal is shown"
        );

        run(&state, Command::SetQuery("@".into()));
        let typing = texts(&mut session);
        assert!(has(&typing, "FILTERS") && has(&typing, "@recent") && has(&typing, "Tab"));
        assert!(
            !has(&typing, "ALL SETTINGS"),
            "suggestions replace the front page"
        );
        run(&state, Command::SetQuery("#te".into()));
        let typing = texts(&mut session);
        assert!(has(&typing, "#terminal") && has(&typing, "No settings match.") == false);
        run(&state, Command::SetQuery("@on wrap".into()));
        assert!(
            !has(&texts(&mut session), "FILTERS"),
            "a finished word needs none"
        );

        run(&state, Command::SetQuery("zzzz".into()));
        assert!(has(&texts(&mut session), "No settings match."));
        run(&state, Command::SetQuery("hover".into()));
        let found = texts(&mut session);
        assert!(has(&found, "Hover delay"), "{found:?}");
        assert!(!has(&found, "Indent size"));
    }

    #[test]
    fn interface_scale_controls_render_and_receive_clicks_at_different_scales() {
        use lgui::application::{AppView, ApplicationContext};
        use lgui::core::{InputEvent, Point, PointerButton, PointerData, UiScale};
        use lgui::session::UiSession;
        use std::sync::{Arc, Mutex};
        for factor in [0.8, 1.0, 1.5, 2.0] {
            let exposed = Arc::new(Mutex::new(None::<AppContext>));
            let output = exposed.clone();
            let view: AppView = Arc::new(move |cx| {
                let state = AppContext::detached(cx.state_with(AppState::new));
                *output.lock().unwrap() = Some(state.clone());
                let pane = state.get().workspace.active_pane();
                render(
                    pane,
                    cx.viewport(),
                    state,
                    lgui::core::UiId::new("settings-test"),
                )
            });
            let context = ApplicationContext::empty(Default::default());
            let mut session = UiSession::new();
            let scale = UiScale::new(factor);
            let viewport = UiRect::new(0.0, 0.0, 1000.0 / factor, 900.0 / factor);
            session.render_view(&view, viewport, scale);
            let state = exposed.lock().unwrap().clone().unwrap();
            run(
                &state,
                Command::OpenArea(Some(crate::features::settings::registry::Area::Appearance)),
            );
            session.render_view(&view, viewport, scale);
            for (label, expected) in [("+", Some(110)), ("\u{2212}", Some(100)), ("Reset", None)] {
                let button = session
                    .tree()
                    .nodes()
                    .iter()
                    .find(|node| node.text.as_deref() == Some(label))
                    .unwrap()
                    .layout_rect;
                // Native input arrives in physical pixels and is converted by lgui.
                let center = Point::new(
                    (button.left + button.right) / 2.0,
                    (button.top + button.bottom) / 2.0,
                );
                let point = scale.logical_point(scale.physical_point(center));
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
                        &context,
                        &lgui::window::WindowId::new("settings-test"),
                    );
                }
                assert_eq!(
                    state.get().settings().ui_scale,
                    expected,
                    "{label} at {factor}"
                );
                session.render_view(&view, viewport, scale);
                let value = expected.map_or_else(|| "Auto".to_owned(), |value| format!("{value}%"));
                assert!(
                    session
                        .tree()
                        .nodes()
                        .iter()
                        .any(|node| node.text.as_deref() == Some(value.as_str()))
                );
            }
        }
    }

    #[test]
    fn registered_settings_are_set_and_reset_through_the_apply_path() {
        use crate::features::settings::registry::Value;
        let state = crate::app::test_support::live(AppState::new());
        run(&state, Command::Set("editor.indent_size", Value::Int(8)));
        run(&state, Command::Set("vim.enabled", Value::Bool(true)));
        run(&state, Command::Set("editor_font.size", Value::Int(16)));
        run(&state, Command::Set("git_inline_blame", Value::Bool(true)));
        let app = state.get();
        assert_eq!(app.settings().editor.indent_size, 8);
        assert!(
            app.editor.vim.options.enabled,
            "enabling Vim reaches the editor"
        );
        assert_eq!(app.preferences.values().editor_font.size, 16);
        assert!(app.git.ui.inline_blame);
        drop(app);

        run(&state, Command::Reset("vim.enabled"));
        run(&state, Command::Reset("editor.indent_size"));
        run(&state, Command::Set("no.such.setting", Value::Bool(true)));
        let app = state.get();
        assert!(!app.editor.vim.options.enabled);
        assert_eq!(app.settings().editor.indent_size, 2);
        assert_eq!(
            app.preferences.values().editor_font.size,
            16,
            "other settings keep their value"
        );
    }

    #[test]
    fn number_settings_step_within_their_range_and_keep_the_editor_scroll() {
        use crate::features::settings::registry::{self, Kind, Value};
        let mut app = AppState::new();
        app.workspace
            .open_path("weight.rs".into(), "fn main() {}\n".repeat(100));
        app.workspace.set_active_scroll(17.0, 240.0);
        let state = crate::app::test_support::live(app);
        let step = |key: &'static str, up: bool| {
            let def = registry::find(key).unwrap();
            let Kind::Number { min, step, .. } = def.kind else {
                panic!("{key} is not a number");
            };
            let Value::Int(now) = def.get(&state.get().settings()) else {
                panic!("{key} has no number");
            };
            run(
                &state,
                Command::Set(key, Value::Int(registry::stepped(now, min, step, up))),
            );
        };
        for _ in 0..3 {
            step("editor_font.weight", true);
        }
        assert_eq!(state.get().settings().editor_font.weight, 700);
        assert_eq!(state.get().settings().terminal_font.weight, 400);
        assert_eq!(state.get().workspace.active_scroll(), (17.0, 240.0));
        step("terminal_font.weight", false);
        assert_eq!(state.get().settings().terminal_font.weight, 300);
        assert_eq!(state.get().settings().editor_font.weight, 700);
        for (up, limit) in [(true, fonts::MAX_WEIGHT), (false, fonts::MIN_WEIGHT)] {
            for _ in 0..12 {
                step("editor_font.weight", up);
            }
            assert_eq!(state.get().settings().editor_font.weight, limit);
        }
        step("editor_font.line_height", true);
        assert_eq!(state.get().settings().editor_font.line_height, 170);
    }

    #[test]
    fn the_page_remembers_what_changed_newest_first_and_each_setting_once() {
        use crate::features::settings::registry::Value;
        let state = crate::app::test_support::live(AppState::new());
        run(&state, Command::Set("editor.soft_wrap", Value::Bool(true)));
        run(&state, Command::Set("vim.enabled", Value::Bool(true)));
        run(&state, Command::Set("editor.indent_size", Value::Int(4)));
        run(&state, Command::Set("editor.soft_wrap", Value::Bool(false)));
        assert_eq!(
            state.get().settings_ui.recent,
            ["editor.soft_wrap", "editor.indent_size", "vim.enabled"]
        );
        // Writing the value a setting already has is not a change.
        run(&state, Command::Set("vim.enabled", Value::Bool(true)));
        // Neither is looking around.
        run(&state, Command::OpenArea(None));
        assert_eq!(state.get().settings_ui.recent[0], "editor.soft_wrap");
        // The interface scale and the font stack are settings too.
        run(&state, Command::UiScaleStep(true));
        run(
            &state,
            Command::FontAdd(FontTarget::Terminal, "Consolas".into()),
        );
        assert_eq!(
            state.get().settings_ui.recent[..2],
            ["terminal_font.family", "ui_scale"]
        );
    }

    #[test]
    fn list_settings_are_edited_entry_by_entry_and_join_the_recent_changes() {
        let state = crate::app::test_support::live(AppState::new());
        let encodings = || state.get().settings().encoding.candidates.len();
        assert_eq!(encodings(), 7);
        run(&state, Command::ListRemove("encoding.candidates", 0));
        run(&state, Command::AddEncoding("utf8".into()));
        assert_eq!(encodings(), 7);
        assert_eq!(
            state.get().settings().encoding.candidates[0].name(),
            "gb18030"
        );
        run(&state, Command::ListMove("encoding.candidates", 0, false));
        assert_eq!(
            state.get().settings().encoding.candidates[1].name(),
            "gb18030"
        );
        assert_eq!(state.get().settings_ui.recent[0], "encoding.candidates");
        run(&state, Command::Reset("encoding.candidates"));
        assert_eq!(encodings(), 7);
        assert_eq!(state.get().settings().encoding.candidates[0].name(), "GBK");

        // A rule needs a pattern and a language; a refusal says why and changes nothing.
        run(&state, Command::AddAssociation);
        assert!(state.get().settings_ui.assoc_error.is_some());
        assert!(state.get().settings().file_associations.is_empty());
        state.update(|app| {
            app.settings_ui.assoc_pattern.set_text("*.conf");
            app.settings_ui.assoc_language.set_text("ini");
        });
        run(&state, Command::AddAssociation);
        let app = state.get();
        assert_eq!(app.settings().file_associations.len(), 1);
        assert_eq!(app.settings_ui.assoc_error, None);
        assert_eq!(
            app.settings_ui.assoc_pattern.text(),
            "",
            "the fields empty after adding"
        );
        assert_eq!(app.settings_ui.recent[0], "file_associations");
        drop(app);
        run(&state, Command::ListRemove("file_associations", 0));
        assert!(state.get().settings().file_associations.is_empty());
    }

    #[test]
    fn page_navigation_resets_the_scroll_and_clears_the_search() {
        let state = crate::app::test_support::live(AppState::new());
        run(&state, Command::SetQuery("@changed ".into()));
        assert_eq!(state.get().settings_ui.query.text(), "@changed ");
        let pane = state.get().workspace.active_pane();
        state.update(|app| app.workspace.set_scroll(pane, 0.0, 300.0));
        run(
            &state,
            Command::OpenArea(Some(crate::features::settings::registry::Area::Terminal)),
        );
        let app = state.get();
        assert_eq!(app.settings_ui.query.text(), "");
        assert_eq!(app.workspace.scroll(pane).1, 0.0);
        assert_eq!(
            frame(&app).area,
            Some(crate::features::settings::registry::Area::Terminal)
        );
        drop(app);
        run(
            &state,
            Command::ToggleMore(crate::features::settings::registry::Area::Editor),
        );
        assert_eq!(state.get().settings_ui.more.len(), 1);
        run(
            &state,
            Command::ToggleMore(crate::features::settings::registry::Area::Editor),
        );
        assert!(state.get().settings_ui.more.is_empty());
    }

    #[test]
    fn font_stack_commands_edit_the_family_list_in_order() {
        let state = crate::app::test_support::live(AppState::new());
        let family = |target: FontTarget| target.get(&state.get()).family.clone();
        for name in ["  Fira Code ", "Consolas", "fira code", "   "] {
            run(&state, Command::FontAdd(FontTarget::Editor, name.into()));
        }
        assert_eq!(family(FontTarget::Editor), "Fira Code, Consolas");

        run(&state, Command::FontMove(FontTarget::Editor, 1, true));
        assert_eq!(family(FontTarget::Editor), "Consolas, Fira Code");
        // Moving past either end changes nothing.
        run(&state, Command::FontMove(FontTarget::Editor, 0, true));
        run(&state, Command::FontMove(FontTarget::Editor, 1, false));
        assert_eq!(family(FontTarget::Editor), "Consolas, Fira Code");

        run(&state, Command::FontRemove(FontTarget::Editor, 0));
        assert_eq!(family(FontTarget::Editor), "Fira Code");
        run(&state, Command::FontRemove(FontTarget::Editor, 5));
        assert_eq!(family(FontTarget::Editor), "Fira Code");
        run(&state, Command::FontReset(FontTarget::Editor));
        assert_eq!(family(FontTarget::Editor), "");
    }

    #[test]
    fn the_terminal_follows_the_editor_until_it_gets_its_own_stack() {
        let state = crate::app::test_support::live(AppState::new());
        run(
            &state,
            Command::FontAdd(FontTarget::Editor, "Fira Code".into()),
        );
        run(&state, Command::FontFollow(false));
        assert!(state.get().settings_ui.terminal_custom);
        assert_eq!(state.get().settings().terminal_font.family, "Fira Code");

        run(
            &state,
            Command::FontAdd(FontTarget::Terminal, "Consolas".into()),
        );
        assert_eq!(
            state.get().settings().terminal_font.family,
            "Fira Code, Consolas"
        );
        assert_eq!(state.get().settings().editor_font.family, "Fira Code");

        run(&state, Command::FontFollow(true));
        assert!(!state.get().settings_ui.terminal_custom);
        assert_eq!(state.get().settings().terminal_font.family, "");
    }

    #[test]
    fn the_settings_page_scrolls_in_its_own_pane_and_leaves_the_focused_pane_alone() {
        use crate::domain::pane_layout::Direction;
        let state = crate::app::test_support::live(AppState::new());
        let settings_pane = state.get().workspace.active_pane();
        let mut editor_pane = settings_pane;
        state.update(|app| {
            app.workspace.open_settings();
            editor_pane = app
                .workspace
                .split_empty(settings_pane, Direction::Right)
                .expect("split");
            app.workspace.activate_pane(editor_pane);
        });
        run_in(
            &state,
            settings_pane,
            Command::Scroll {
                delta: -40.0,
                max: 1000.0,
            },
        );
        let app = state.get();
        assert_eq!(app.workspace.scroll(settings_pane).1, 40.0);
        assert_eq!(frame_in(&app, settings_pane).scroll.1, 40.0);
        assert_eq!(app.workspace.scroll(editor_pane).1, 0.0);
    }

    #[test]
    fn the_add_font_list_scrolls_within_its_rows_and_starts_over_for_a_new_filter() {
        use crate::ui::settings_font::VISIBLE_ROWS;
        let state = crate::app::test_support::live(AppState::new());
        let total = crate::ui::font_catalog::matches("", &[]).len();
        let last = total.saturating_sub(VISIBLE_ROWS);
        run(&state, Command::FontPicker(FontTarget::Editor));
        run(&state, Command::FontPickerScroll(-5));
        assert_eq!(frame(&state.get()).fonts.scroll, 0);
        run(&state, Command::FontPickerScroll(1_000_000));
        assert_eq!(frame(&state.get()).fonts.scroll, last);
        run(&state, Command::FontPickerScroll(-1));
        assert_eq!(frame(&state.get()).fonts.scroll, last.saturating_sub(1));
        run(&state, Command::FontPickerScrollTo(2));
        assert_eq!(frame(&state.get()).fonts.scroll, 2.min(last));
        run(&state, Command::FontPickerScrollTo(usize::MAX / 2));
        assert_eq!(frame(&state.get()).fonts.scroll, last);

        // Typing a filter shows the top of its (shorter) list again.
        state.update(|app| app.settings_ui.font_filter.set_text("a"));
        assert_eq!(frame(&state.get()).fonts.scroll, 0);
        // Reopening the list also starts at the top.
        run(&state, Command::FontPicker(FontTarget::Editor));
        run(&state, Command::FontPicker(FontTarget::Editor));
        assert_eq!(frame(&state.get()).fonts.scroll, 0);
    }

    #[test]
    fn the_add_font_list_opens_per_stack_and_adds_the_first_match_or_the_typed_name() {
        let state = crate::app::test_support::live(AppState::new());
        run(&state, Command::FontPicker(FontTarget::Editor));
        assert_eq!(
            state.get().settings_ui.font_picker,
            Some(FontTarget::Editor)
        );
        run(&state, Command::FontPicker(FontTarget::Editor));
        assert_eq!(state.get().settings_ui.font_picker, None);

        run(&state, Command::FontPicker(FontTarget::Editor));
        state.update(|app| {
            app.settings_ui
                .font_filter
                .set_text("Surely Not A Font 9f3a");
        });
        run(&state, Command::FontAddTyped(FontTarget::Editor));
        assert_eq!(
            state.get().settings().editor_font.family,
            "Surely Not A Font 9f3a"
        );
        let app = state.get();
        assert_eq!(app.settings_ui.font_picker, None);
        assert_eq!(app.settings_ui.font_filter.text(), "");
    }

    #[test]
    fn terminal_font_size_actions_preserve_editor_scroll_and_other_font_fields() {
        let mut app = AppState::new();
        app.workspace
            .open_path("zoom.rs".into(), "fn main() {}\n".repeat(100));
        app.workspace.set_active_scroll(17.0, 240.0);
        app.set_terminal_font(FontSettings {
            family: "Consolas".into(),
            line_height: 180,
            ..FontSettings::TERMINAL
        });
        app.terminal.ui.terminal_focused = true;
        app.apply(Action::IncreaseFontSize);
        assert_eq!(app.preferences.values().terminal_font.size, 13);
        app.apply(Action::DecreaseFontSize);
        assert_eq!(app.preferences.values().terminal_font.size, 12);
        for _ in 0..40 {
            app.apply(Action::IncreaseFontSize);
        }
        assert_eq!(app.preferences.values().terminal_font.size, fonts::MAX_SIZE);
        for _ in 0..40 {
            app.apply(Action::DecreaseFontSize);
        }
        assert_eq!(app.preferences.values().terminal_font.size, fonts::MIN_SIZE);
        app.apply(Action::ResetFontSize);
        assert_eq!(
            app.preferences.values().terminal_font,
            FontSettings {
                family: "Consolas".into(),
                line_height: 180,
                ..FontSettings::TERMINAL
            }
        );
        assert_eq!(app.preferences.values().editor_font, FontSettings::EDITOR);
        assert_eq!(app.workspace.active_scroll(), (17.0, 240.0));
        app.terminal.ui.terminal_focused = false;
        app.apply(Action::IncreaseFontSize);
        assert_eq!(app.preferences.values().editor_font.size, 13);
        assert_eq!(app.preferences.values().terminal_font.size, 12);
    }

    #[test]
    fn font_size_actions_zoom_and_keep_the_top_line() {
        let mut app = AppState::new();
        app.workspace.open_path(
            "zoom.rs".into(),
            "fn main() {}
"
            .repeat(100),
        );
        app.workspace.set_active_scroll(0.0, 190.0);
        app.apply(Action::IncreaseFontSize);
        assert_eq!(app.preferences.values().editor_font.size, 13);
        // 13px at 160% rounds to 21px lines: line 10 stays at the top.
        assert!((app.workspace.active_scroll().1 - 210.0).abs() < 0.01);
        app.apply(Action::ResetFontSize);
        assert_eq!(app.preferences.values().editor_font, FontSettings::EDITOR);
        assert!((app.workspace.active_scroll().1 - 190.0).abs() < 0.01);
        for _ in 0..40 {
            app.apply(Action::DecreaseFontSize);
        }
        assert_eq!(app.preferences.values().editor_font.size, fonts::MIN_SIZE);
    }

    #[test]
    fn markdown_preview_zooms_its_own_size_and_resets() {
        let mut app = AppState::new();
        app.workspace.open_path("a.md".into(), "# Title\n".into());
        let view = app.workspace.active().unwrap();
        assert!(
            app.workspace
                .set_presentation(view, crate::domain::view::Presentation::Markdown)
        );
        assert_eq!(app.main_surface(), crate::app::state::MainSurface::Markdown);
        let editor = app.preferences.values().editor_font.clone();
        app.apply(Action::IncreaseFontSize);
        let markdown = app.preferences.values().markdown;
        assert_eq!(markdown.font_size, 17);
        assert!(markdown.line_height > 26);
        assert_eq!(app.preferences.values().editor_font, editor);
        app.apply(Action::ResetFontSize);
        let defaults = crate::features::settings::markdown::MarkdownSettings::default();
        assert_eq!(app.preferences.values().markdown, defaults);
        for _ in 0..40 {
            app.apply(Action::DecreaseFontSize);
        }
        let markdown = app.preferences.values().markdown;
        assert_eq!(markdown.font_size, 10);
        assert!(markdown.validate().is_ok());
        for _ in 0..40 {
            app.apply(Action::IncreaseFontSize);
        }
        let markdown = app.preferences.values().markdown;
        assert_eq!(markdown.font_size, 32);
        assert!(markdown.validate().is_ok());
    }

    #[test]
    fn markdown_zoom_steps_change_the_size_in_both_directions() {
        let mut app = AppState::new();
        app.zoom_markdown_steps(3);
        assert_eq!(app.preferences.values().markdown.font_size, 19);
        app.zoom_markdown_steps(-5);
        assert_eq!(app.preferences.values().markdown.font_size, 14);
        app.zoom_markdown_steps(0);
        assert_eq!(app.preferences.values().markdown.font_size, 14);
    }

    #[test]
    fn editor_zoom_steps_change_the_font_size_and_keep_the_top_line() {
        let mut app = AppState::new();
        app.workspace
            .open_path("zoom.rs".into(), "fn main() {}\n".repeat(100));
        app.workspace.set_active_scroll(0.0, 240.0);
        app.zoom_editor_steps(2);
        assert_eq!(app.preferences.values().editor_font.size, 14);
        assert_eq!(app.preferences.values().terminal_font.size, 12);
        app.zoom_editor_steps(-3);
        assert_eq!(app.preferences.values().editor_font.size, 11);
        app.zoom_editor_steps(-1000);
        assert_eq!(app.preferences.values().editor_font.size, fonts::MIN_SIZE);
        app.zoom_editor_steps(1000);
        assert_eq!(app.preferences.values().editor_font.size, fonts::MAX_SIZE);
    }

    #[test]
    fn terminal_zoom_steps_change_only_the_terminal_font() {
        let mut app = AppState::new();
        let editor = app.preferences.values().editor_font.clone();
        app.zoom_terminal_steps(3);
        assert_eq!(app.preferences.values().terminal_font.size, 15);
        app.zoom_terminal_steps(-4);
        assert_eq!(app.preferences.values().terminal_font.size, 11);
        assert_eq!(app.preferences.values().editor_font, editor);
        app.zoom_terminal_steps(-1000);
        assert_eq!(app.preferences.values().terminal_font.size, fonts::MIN_SIZE);
        app.zoom_terminal_steps(1000);
        assert_eq!(app.preferences.values().terminal_font.size, fonts::MAX_SIZE);
    }
    #[test]
    fn settings_file_values_apply_and_round_trip() {
        let mut app = AppState::new();
        assert!(!app.apply_settings(app.settings()));

        let file = crate::features::settings::rules::parse(
            r#"{ "smooth_caret": false, "vim": { "enabled": true }, "editor_font": { "family": "Consolas", "size": 99 } }"#,
        )
        .unwrap();
        assert!(app.apply_settings(file.settings));
        assert!(!app.preferences.values().smooth_caret);
        assert!(app.editor.vim.options.enabled);
        assert_eq!(app.preferences.values().editor_font.family, "Consolas");
        // Out-of-range values are clamped, so the next save normalizes them.
        assert_eq!(app.preferences.values().editor_font.size, fonts::MAX_SIZE);
        assert_eq!(app.settings().editor_font.size, fonts::MAX_SIZE);
    }
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;
    #[test]
    fn preference_snapshots_preserve_old_values_without_sharing_live_mutations() {
        let mut app = AppState::new();
        app.preferences.values_mut().terminal_profiles.push(
            crate::features::terminal::profiles::ShellProfile {
                id: 7,
                name: "before".into(),
                program: "before-shell".into(),
                args: vec!["literal argument".into()],
            },
        );
        let saved = app.clone();
        app.preferences.values_mut().terminal_profiles[0].name = "after".into();
        app.set_editor_font(FontSettings {
            family: "Consolas".into(),
            size: 14,
            ..FontSettings::EDITOR
        });
        assert_eq!(
            saved.preferences.values().terminal_profiles[0].name,
            "before"
        );
        assert_eq!(saved.preferences.values().editor_font, FontSettings::EDITOR);
        assert_eq!(app.preferences.values().terminal_profiles[0].name, "after");
        assert_eq!(app.preferences.values().editor_font.family, "Consolas");
    }
}

#[cfg(test)]
mod keyboard_tests {
    use super::*;
    use crate::features::keys::actions::Action;
    use lgui::{
        application::{AppView, ApplicationContext},
        core::{
            EventPolicy, InputEvent, KeyModifiers, KeyState, KeyboardEvent, LogicalKey, Point,
            PointerButton, PointerData, UiElement, UiEventKind, UiId, UiScale,
        },
        prelude::VisualStyle,
        session::UiSession,
    };
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    /// A page that opens in the pane an editor had the keyboard in keeps the keyboard.
    #[test]
    fn the_settings_page_opened_over_a_focused_surface_receives_keys_at_once() {
        let exposed = Arc::new(Mutex::new(None::<AppContext>));
        let output = exposed.clone();
        let keys = Arc::new(AtomicUsize::new(0));
        let counted = keys.clone();
        let view: AppView = Arc::new(move |cx| {
            let state = AppContext::detached(cx.state_with(AppState::new));
            *output.lock().unwrap() = Some(state.clone());
            let rect = cx.viewport();
            let pane = state.get().workspace.active_pane();
            // The focused pane's surface, as the shell names it.
            let id = UiId::new("main-surface");
            let surface =
                if state.get().pane_surface(pane) == crate::app::state::MainSurface::Settings {
                    render(pane, rect, state.clone(), id)
                } else {
                    // Stands in for the editor.
                    lgui::prelude::Element::new(move |cx| {
                        UiElement::panel(
                            id.clone(),
                            rect,
                            VisualStyle::filled(lgui::core::Color(0x101010)),
                        )
                        .children(cx.children)
                    })
                    .event_policy(EventPolicy::INTERACTIVE)
                    // A press only lands on an element that handles presses, as the editor does.
                    .on_pointer_down_with_button(|_, _, _| {})
                };
            let counted = counted.clone();
            lgui::prelude::panel(rect, VisualStyle::default())
                .child(surface)
                .on_event_capture(UiEventKind::KeyDown, move |_, _| {
                    counted.fetch_add(1, Ordering::SeqCst);
                })
        });
        let context = ApplicationContext::empty(Default::default());
        let mut session = UiSession::new();
        let viewport = UiRect::new(0.0, 0.0, 800.0, 600.0);
        session.render_view(&view, viewport, UiScale::ONE);
        let state = exposed.lock().unwrap().clone().unwrap();
        let send = |session: &mut UiSession, event: InputEvent| {
            session.dispatch_input(event, &context, &lgui::window::WindowId::new("keys"));
            session.render_view(&view, viewport, UiScale::ONE);
        };
        let pointer = PointerData::mouse(Point::new(300.0, 300.0));
        for event in [
            InputEvent::PointerDown {
                pointer,
                button: PointerButton::Left,
            },
            InputEvent::PointerUp {
                pointer,
                button: PointerButton::Left,
            },
        ] {
            send(&mut session, event);
        }
        let key = || {
            InputEvent::Keyboard(KeyboardEvent {
                key: LogicalKey::Character("a".into()),
                state: KeyState::Down,
                modifiers: KeyModifiers::default(),
                ..KeyboardEvent::default()
            })
        };
        // The stand-in has the keyboard, so the test can tell a lost one from a missing one.
        send(&mut session, key());
        assert_eq!(keys.load(Ordering::SeqCst), 1);
        state.update(|app| app.apply(Action::OpenSettings));
        session.render_view(&view, viewport, UiScale::ONE);
        send(&mut session, key());
        assert_eq!(
            keys.load(Ordering::SeqCst),
            2,
            "a key typed right after the page opened must reach it"
        );
    }
}
