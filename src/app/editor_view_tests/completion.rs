use super::*;

#[test]
fn typing_opens_a_completion_list_that_narrows_with_more_typing() {
    let mut h = LanguageHarness::new("\n", &["--features", "completion"]);
    h.until_ready();
    h.type_text("a");
    h.until("the list", |h| h.completion_labels().len() == 2);
    h.render();
    assert!(h.has_label("alpha-fake"));
    // More typing narrows it without another round trip.
    h.type_text("l");
    assert_eq!(h.completion_labels(), ["alpha-fake"]);
    // Typing something that matches nothing ends it.
    h.type_text("zz");
    assert!(h.completion_labels().is_empty());
    assert!(h.state.get().editor.language.completion.is_none());
}

#[test]
fn completion_refresh_can_shrink_reorder_or_empty_the_candidates() {
    use crate::features::keymap::action::Action;
    let file = std::env::temp_dir().join(format!(
        "loog-completion-refresh-{}-{}.json",
        std::process::id(),
        LANGUAGE_CASES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let write = |labels: &[&str]| {
        std::fs::write(&file, serde_json::to_vec(&serde_json::json!({
            "isIncomplete": true,
            "items": labels.iter().map(|label| serde_json::json!({"label": label, "kind": 6})).collect::<Vec<_>>()
        })).unwrap()).unwrap();
    };
    write(&[
        "alpha0", "alpha1", "alpha2", "alpha3", "alpha4", "alpha5", "alpha6",
    ]);
    let file_arg = file.display().to_string();
    let mut h = LanguageHarness::new(
        "\n",
        &[
            "--features",
            "completion",
            "--completion-items-file",
            &file_arg,
        ],
    );
    h.until_ready();
    h.type_text("a");
    h.until("seven candidates", |h| h.completion_labels().len() == 7);
    h.act(Action::MenuSelectPrevious);
    assert_eq!(
        h.state
            .get()
            .editor
            .language
            .completion
            .as_ref()
            .unwrap()
            .selected,
        6
    );
    // This used to index entry 6 in the new three-item list while refiltering.
    write(&["alpha9", "alpha6", "alpha8"]);
    h.type_text("l");
    h.until("three refreshed candidates", |h| {
        h.completion_labels() == ["alpha6", "alpha8", "alpha9"]
    });
    assert_eq!(
        h.state
            .get()
            .editor
            .language
            .completion
            .as_ref()
            .unwrap()
            .selected,
        0
    );
    assert!(h.has_label("alpha6"));
    write(&[]);
    h.act(Action::ShowCompletions);
    h.until("the empty refresh", |h| h.completion_labels().is_empty());
    assert_eq!(h.document_text(), "al\n");
    write(&["alpha6", "alpha8", "alpha9"]);
    h.act(Action::ShowCompletions);
    h.until("fresh completion after an empty reply", |h| {
        h.completion_labels().len() == 3
    });
    h.act(Action::MenuConfirm);
    assert_eq!(h.document_text(), "alpha6\n");
    let _ = std::fs::remove_file(file);
}

#[test]
fn enter_accepts_the_highlighted_item_in_place_of_the_typed_word() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new("x = \n", &["--features", "completion"]);
    h.until_ready();
    h.set_cursor(4);
    h.type_text("al");
    h.until("the list", |h| h.completion_labels() == ["alpha-fake"]);
    h.act(Action::MenuConfirm);
    assert_eq!(h.document_text(), "x = alpha-fake\n");
    assert!(h.state.get().editor.language.completion.is_none());
    assert_eq!(h.cursor(), 14);
}

#[test]
fn a_snippet_item_leaves_its_stops_to_fill_in() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new("\n", &["--features", "completion"]);
    h.until_ready();
    h.type_text("be");
    h.until("the list", |h| h.completion_labels() == ["beta"]);
    h.act(Action::MenuConfirm);
    assert_eq!(h.document_text(), "beta()\n");
    assert_eq!(
        h.cursor(),
        5,
        "the caret is on the first stop, between the brackets"
    );
    assert!(h.state.get().editor.language.snippet.is_some());
    h.type_text("1, 2");
    assert_eq!(h.document_text(), "beta(1, 2)\n");
    h.act(Action::NextSnippetTabstop);
    assert_eq!(
        h.cursor(),
        10,
        "the final stop is after the closing bracket"
    );
    assert!(h.state.get().editor.language.snippet.is_none());
}

#[test]
fn escape_closes_the_list_and_leaves_the_text_alone() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new("\n", &["--features", "completion"]);
    h.until_ready();
    h.type_text("a");
    h.until("the list", |h| !h.completion_labels().is_empty());
    h.act(Action::MenuCancel);
    assert!(h.completion_labels().is_empty());
    assert_eq!(h.document_text(), "a\n");
}

#[test]
fn the_completion_key_asks_even_with_nothing_typed() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new("\n", &["--features", "completion"]);
    h.until_ready();
    h.act(Action::ShowCompletions);
    h.until("the list", |h| h.completion_labels().len() == 2);
}

#[test]
fn read_only_text_closes_completion_and_blocks_typing_and_manual_requests() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new("\n", &["--features", "completion"]);
    h.until_ready();
    h.type_text("a");
    h.until("the editable completion list", |h| {
        h.completion_labels().len() == 2
    });

    h.state.update(|app| {
        let document = app.workspace.active_document().unwrap();
        app.workspace
            .documents
            .get_mut(&document)
            .unwrap()
            .meta
            .read_only = true;
    });
    assert!(h.completion_labels().is_empty());

    h.type_text("l.");
    h.act(Action::ShowCompletions);

    let app = h.state.get();
    assert!(app.editor.language.completion.is_none());
    assert!(app.editor.language.completion_timer.is_none());
    assert_eq!(h.document_text(), "a\n");
}

#[test]
fn a_trigger_character_opens_the_list_without_a_word() {
    let mut h = LanguageHarness::new("x\n", &["--features", "completion"]);
    h.until_ready();
    h.set_cursor(1);
    h.type_text(".");
    h.until("the list", |h| h.completion_labels().len() == 2);
    // Typing a letter narrows it, as for any list.
    h.type_text("b");
    assert_eq!(h.completion_labels(), ["beta"]);
}

#[test]
fn the_highlighted_item_keeps_its_documentation_once_the_server_resolves_it() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new("\n", &["--features", "completion"]);
    h.until_ready();
    h.type_text("a");
    h.until("the list", |h| h.completion_labels().len() == 2);
    // Down to "beta", whose documentation the server only gives on request.
    h.act(Action::MenuSelectNext);
    // The compact list has no documentation panel; resolve still enriches the item.
    h.until("the selected item's documentation", |h| {
        let app = h.state.get();
        let Some(session) = app.editor.language.completion.as_ref() else {
            return false;
        };
        let Some(shown) = session.shown.get(session.selected) else {
            return false;
        };
        let entry = &session.data.entries[shown.entry];
        entry.item.label == "beta"
            && entry.resolved
            && entry.item.documentation.as_deref() == Some("resolved docs")
    });
    h.act(Action::MenuConfirm);
    assert_eq!(h.document_text(), "beta()\n");
}

#[test]
fn a_server_without_completion_never_opens_a_list() {
    let mut h = LanguageHarness::new("\n", &["--features", "hover"]);
    h.until_ready();
    h.type_text("abc");
    std::thread::sleep(std::time::Duration::from_millis(200));
    h.render();
    assert!(h.state.get().editor.language.completion.is_none());
}
