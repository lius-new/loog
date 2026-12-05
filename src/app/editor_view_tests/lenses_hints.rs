use super::*;

#[test]
fn automatic_completion_can_be_turned_off_and_the_key_still_works() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::configured("\n", &["--features", "completion"], |app| {
        app.preferences
            .values_mut()
            .language_features
            .completion
            .auto = false
    });
    h.until_ready();
    h.type_text("a");
    std::thread::sleep(std::time::Duration::from_millis(200));
    h.render();
    assert!(h.state.get().editor.language.completion.is_none());
    h.act(Action::ShowCompletions);
    h.until("the list", |h| !h.completion_labels().is_empty());
}

#[test]
fn without_a_server_the_words_of_the_file_complete() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new("alphabet beta alphanumeric\n", &["--features", "hover"]);
    h.until_ready();
    h.set_cursor(27);
    h.type_text("alp");
    h.until("the words", |h| h.completion_labels().len() == 2);
    assert_eq!(h.completion_labels(), ["alphabet", "alphanumeric"]);
    h.act(Action::MenuConfirm);
    assert!(h.document_text().ends_with("alphabet\n") || h.document_text().contains("alphabet"));
}

#[test]
fn enter_alone_can_be_the_key_that_accepts() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::configured("\n", &["--features", "completion"], |app| {
        app.preferences
            .values_mut()
            .language_features
            .completion
            .accept_on = "enter".to_owned()
    });
    h.until_ready();
    h.type_text("al");
    h.until("the list", |h| h.completion_labels() == ["alpha-fake"]);
    // Tab is not an accepting key now: the list stays and nothing is inserted by it.
    let handled =
        crate::app::language_ui::keys::perform_with(&h.state, h.rect, Action::MenuConfirmTab);
    assert_eq!(handled, Some(false));
    assert_eq!(h.document_text(), "al\n");
    h.act(Action::MenuConfirm);
    assert_eq!(h.document_text(), "alpha-fake\n");
}

#[test]
fn callers_are_listed_and_choosing_one_goes_to_the_call() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new("fn f() {\n    f();\n}\n", &["--features", "callHierarchy"]);
    h.until_ready();
    h.set_cursor(3);
    h.act(Action::ShowCallHierarchy);
    h.until_popup("the callers");
    assert_eq!(h.popup_labels(), ["f"]);
    h.act(Action::MenuConfirm);
    // The server says the call is at line 1, column 0 to 1.
    h.until("the jump", |h| h.selection() == Some(9..10));
}

#[test]
fn supertypes_and_outgoing_calls_use_their_own_requests() {
    use crate::features::keymap::action::Action;
    let log = std::env::temp_dir().join(format!("loog-hier-{}.log", std::process::id()));
    let _ = std::fs::remove_file(&log);
    let log_arg = log.display().to_string();
    let mut h = LanguageHarness::new(
        "fn f() {}\n",
        &[
            "--features",
            "callHierarchy,typeHierarchy",
            "--log",
            &log_arg,
        ],
    );
    h.until_ready();
    h.act(Action::ShowSupertypes);
    h.until_popup("the supertypes");
    h.act(Action::MenuCancel);
    h.act(Action::ShowOutgoingCalls);
    h.until_popup("the callees");
    let methods = server_log(&h, &log);
    assert!(methods.contains(&"typeHierarchy/supertypes".to_owned()));
    assert!(methods.contains(&"callHierarchy/outgoingCalls".to_owned()));
}

#[test]
fn code_lenses_with_commands_are_listed_and_run() {
    use crate::features::keymap::action::Action;
    let log = std::env::temp_dir().join(format!("loog-lens-{}.log", std::process::id()));
    let _ = std::fs::remove_file(&log);
    let log_arg = log.display().to_string();
    let mut h = LanguageHarness::new(
        "fn f() {}\n",
        &["--features", "codeLens,execute", "--log", &log_arg],
    );
    h.until_ready();
    h.act(Action::ShowCodeLenses);
    h.until_popup("the lenses");
    assert_eq!(h.popup_labels(), ["Run test"]);
    h.act(Action::MenuConfirm);
    h.until("the command", |h| {
        server_log(h, &log).contains(&"workspace/executeCommand".to_owned())
    });
}

#[test]
fn the_problems_of_the_open_files_are_listed_with_the_worst_first() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new("fn f() {}\nsecond\n", &["--diagnostics"]);
    h.until_ready();
    h.until("diagnostics", |h| {
        let app = h.state.get();
        let id = *app.workspace.documents.keys().next().unwrap();
        let doc = &app.workspace.documents[&id];
        h.runtime
            .language_services()
            .and_then(|s| {
                s.results(doc.meta.local_path().unwrap(), &doc.stamp(id))
                    .diagnostics
            })
            .is_some_and(|items| !items.is_empty())
    });
    h.act(Action::ToggleProblems);
    h.until_popup("the problems");
    assert_eq!(h.popup_labels().last().unwrap(), "fake error");
    assert!(
        h.state
            .get()
            .editor
            .language
            .popup
            .as_ref()
            .unwrap()
            .view()
            .panel
    );
    h.act(Action::MenuConfirm);
    h.until("the jump", |h| h.selection() == Some(0..2));
    assert!(
        h.state
            .get()
            .editor
            .language
            .popup
            .as_ref()
            .is_some_and(|p| !p.panel_focused)
    );
}

#[test]
fn lazy_code_lenses_resolve_before_their_command_runs() {
    use crate::features::keymap::action::Action;
    let log = std::env::temp_dir().join(format!(
        "loog-lazy-lens-{}.log",
        LANGUAGE_CASES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let log_arg = log.display().to_string();
    let mut h = LanguageHarness::new(
        "fn f() {}\n",
        &[
            "--features",
            "codeLens,execute",
            "--lazy-lens",
            "--log",
            &log_arg,
        ],
    );
    h.until_ready();
    h.act(Action::ShowCodeLenses);
    h.until_popup("lazy lens");
    assert_eq!(h.popup_labels(), ["Resolve code lens…"]);
    h.act(Action::MenuConfirm);
    h.until("resolved command", |h| {
        server_log(h, &log).contains(&"workspace/executeCommand".into())
    });
    let calls = server_log(&h, &log);
    assert!(
        calls.iter().position(|m| m == "codeLens/resolve").unwrap()
            < calls
                .iter()
                .position(|m| m == "workspace/executeCommand")
                .unwrap()
    );
    assert_eq!(h.document_text(), "fn f() {}\n");
    let _ = std::fs::remove_file(log);
}

#[test]
fn async_navigation_does_not_open_a_target_after_the_source_cursor_moves() {
    use crate::app::language_ui::navigate::{self, Place};
    let mut h = LanguageHarness::new(NAV_SOURCE, &["--features", "definition"]);
    h.until_ready();
    let path = std::env::temp_dir().join(format!(
        "loog-stale-navigation-{}.rs",
        LANGUAGE_CASES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&path, "fn target() {}\n").unwrap();
    let tabs = h.state.get().workspace.documents.len();
    navigate::go(&h.state, Place::bytes(path.clone(), 3..9), h.rect, true);
    h.set_cursor(2);
    std::thread::sleep(std::time::Duration::from_millis(40));
    h.render();
    assert_eq!(h.state.get().workspace.documents.len(), tabs);
    assert_eq!(h.cursor(), 2);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_hint_moves_what_follows_it_and_clicks_still_find_the_source_character() {
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    fonts::set(&fonts::FontSettings::EDITOR, &fonts::FontSettings::TERMINAL);
    let plain = layout_line_at_column("abcd", 0.0, 0.0, 800.0, 0).unwrap();
    let hinted =
        crate::ui::editor::view::layout_line_hinted("abcd", &[(2, "XXX")], 0.0, 0.0, 800.0, 0)
            .unwrap();
    let width = fonts::editor().char_w;
    let x = |layout: &crate::ui::editor::view::LineLayout, i| caret_x(Some(layout), i).unwrap();
    // Before the hint nothing moves; from the character it belongs to on, it
    // moves by the hint's width.
    for i in 0..2 {
        assert!((x(&hinted, i) - x(&plain, i)).abs() < 0.5, "{i}");
    }
    for i in 2..=4 {
        assert!(
            (x(&hinted, i) - x(&plain, i) - 3.0 * width).abs() < 1.0,
            "{i}"
        );
    }
    // The hint's own place is between 'b' and 'c'.
    let hint_x = hinted.hint_x(0).unwrap();
    assert!((hint_x - x(&plain, 2)).abs() < 1.0);
    // A click on the hint lands next to it, on a character boundary of the source.
    let on_hint = crate::ui::editor::view::hit_column(&hinted, hint_x + width, 5.0);
    assert!(on_hint == 1 || on_hint == 2, "{on_hint}");
    // A click on the characters after it finds them where they now are.
    assert_eq!(
        crate::ui::editor::view::hit_column(&hinted, x(&hinted, 3) + 0.01, 5.0),
        3
    );
}

#[test]
fn inlay_hints_are_requested_after_the_text_settles_and_shown_inside_the_line() {
    let mut h = LanguageHarness::configured("let x = 1;\n", &["--features", "inlay"], |app| {
        app.preferences.values_mut().language_features.inlay_hints = true
    });
    h.until_ready();
    h.until("the hints", |h| {
        h.state
            .get()
            .editor
            .language
            .inlay
            .shown
            .as_ref()
            .is_some_and(|shown| !shown.hints.is_empty())
    });
    h.render();
    assert!(h.has_text(": i32"));
    // Typing makes the old hints stale at once.
    h.type_text("y");
    h.render();
    assert!(!h.has_text(": i32"));
}

#[test]
fn hints_are_off_unless_asked_for() {
    let mut h = LanguageHarness::new("let x = 1;\n", &["--features", "inlay"]);
    h.until_ready();
    std::thread::sleep(std::time::Duration::from_millis(500));
    h.render();
    assert!(h.state.get().editor.language.inlay.shown.is_none());
    assert!(!h.has_text(": i32"));
}
