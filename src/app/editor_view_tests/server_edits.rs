use super::*;

#[test]
fn the_other_occurrences_of_a_symbol_are_tinted_once_the_caret_rests() {
    let mut h = LanguageHarness::new("ab\nab\n", &["--features", "highlight"]);
    h.until_ready();
    h.set_cursor(1);
    h.until("the tint", |h| {
        h.state.get().editor.language.highlights.shown.is_some()
    });
    let ranges = h
        .state
        .get()
        .editor
        .language
        .highlights
        .shown
        .as_ref()
        .unwrap()
        .ranges
        .to_vec();
    assert_eq!(ranges, [0..2, 3..5]);
    // Typing makes the old tint stale.
    h.type_text("x");
    h.render();
    let pane = h.state.get().workspace.active_pane();
    let app = h.state.get();
    let id = app.workspace.active().unwrap();
    let document = app.workspace.view_document(id).unwrap();
    let stamp = app.workspace.documents[&document].stamp(document);
    assert!(
        app.editor
            .language
            .highlights
            .for_view(pane, &stamp)
            .is_none()
    );
}

#[test]
fn growing_the_selection_walks_out_through_the_servers_ranges_and_shrinking_walks_back() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new("abcdefghij\n", &["--features", "selection"]);
    h.until_ready();
    h.set_cursor(1);
    h.act(Action::SelectLargerSyntaxNode);
    h.until("the first growth", |h| h.selection() == Some(1..2));
    h.act(Action::SelectLargerSyntaxNode);
    assert_eq!(h.selection(), Some(0..9));
    h.act(Action::SelectLargerSyntaxNode);
    assert_eq!(h.selection(), Some(0..9), "nothing larger");
    h.act(Action::SelectSmallerSyntaxNode);
    assert_eq!(h.selection(), Some(1..2));
    h.act(Action::SelectSmallerSyntaxNode);
    assert_eq!(h.selection(), None, "back to the caret");
}

#[test]
fn a_server_can_edit_the_document_and_hear_that_it_was_done() {
    use crate::features::keymap::action::Action;
    let log = std::env::temp_dir().join(format!("loog-apply-{}.log", std::process::id()));
    let _ = std::fs::remove_file(&log);
    let log_arg = log.display().to_string();
    let mut h = LanguageHarness::new(
        "fn alpha() {}\n",
        &[
            "--features",
            "codeAction,execute",
            "--exec-edit",
            "--log",
            &log_arg,
        ],
    );
    h.until_ready();
    h.act(Action::ToggleCodeActions);
    h.until_popup("the actions");
    // The second action resolves to a command; running it makes the server edit.
    h.act(Action::MenuSelectNext);
    h.act(Action::MenuConfirm);
    h.until("the server's edit", |h| {
        h.document_text().starts_with("// by server\n")
    });
    h.until("the server to hear back", |_| {
        server_responses(&log)
            .iter()
            .any(|r| r["id"] == 9300 && r["result"]["applied"] == true)
    });
}

#[test]
fn a_server_can_ask_for_a_document_to_be_shown() {
    use crate::features::keymap::action::Action;
    let log = std::env::temp_dir().join(format!("loog-show-{}.log", std::process::id()));
    let _ = std::fs::remove_file(&log);
    let log_arg = log.display().to_string();
    let mut h = LanguageHarness::new(
        "fn alpha() {}\nsecond\n",
        &[
            "--features",
            "codeAction,execute",
            "--exec-show",
            "--log",
            &log_arg,
        ],
    );
    h.until_ready();
    h.act(Action::ToggleCodeActions);
    h.until_popup("the actions");
    h.act(Action::MenuSelectNext);
    h.act(Action::MenuConfirm);
    // The server selects the first three characters of the second line.
    h.until("the selection", |h| h.selection() == Some(14..17));
    h.until("the answer", |_| {
        server_responses(&log)
            .iter()
            .any(|r| r["id"] == 9301 && r["result"]["success"] == true)
    });
}

#[test]
fn saving_formats_and_applies_the_chosen_actions_first() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::configured(
        "fn alpha() {}\n",
        &["--features", "formatting,codeAction"],
        on_save(&["quickfix"], true),
    );
    h.until_ready();
    h.act(Action::Save);
    let path = h.state.get().workspace.active_path().unwrap().to_path_buf();
    // The actions come first, then the formatting goes in front of them.
    h.until("the file on disk", |_| {
        std::fs::read_to_string(&path)
            .is_ok_and(|text| text == "// formatted\n// fixed\nfn alpha() {}\n")
    });
    assert_eq!(h.document_text(), "// formatted\n// fixed\nfn alpha() {}\n");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_server_that_does_not_answer_never_keeps_the_file_from_being_saved() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::configured(
        "fn alpha() {}\n",
        &["--features", "formatting", "--ignore-requests"],
        on_save(&[], true),
    );
    h.until_ready();
    h.act(Action::Save);
    let path = h.state.get().workspace.active_path().unwrap().to_path_buf();
    h.until("the file on disk", |_| {
        std::fs::read_to_string(&path).is_ok_and(|text| text == "fn alpha() {}\n")
    });
    assert_eq!(
        h.document_text(),
        "fn alpha() {}\n",
        "unformatted but saved"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_language_without_save_settings_saves_without_waiting_for_the_server() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new("fn alpha() {}\n", &["--features", "formatting"]);
    h.until_ready();
    h.act(Action::Save);
    let path = h.state.get().workspace.active_path().unwrap().to_path_buf();
    h.until("the background save", |h| {
        h.state.get().editor.saving.pending == 0
            && std::fs::read_to_string(&path).is_ok_and(|t| t == "fn alpha() {}\n")
    });
    let _ = std::fs::remove_file(&path);
}
