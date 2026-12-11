use super::*;

#[test]
fn an_explicit_hover_retries_the_same_symbol_after_content_modified() {
    use crate::features::keymap::action::Action;
    let log = std::env::temp_dir().join(format!("loog-hover-retry-{}.log", std::process::id()));
    let _ = std::fs::remove_file(&log);
    let log_arg = log.display().to_string();
    let mut h = LanguageHarness::new(
        "fn alpha() {}\n",
        &[
            "--features",
            "hover",
            "--feature-error",
            "--do-not-retrigger",
            "--log",
            &log_arg,
        ],
    );
    h.until_ready();
    h.set_cursor(5);
    h.act(Action::ShowHover);
    h.until("the first hover", |h| {
        server_log(h, &log)
            .iter()
            .filter(|m| *m == "textDocument/hover")
            .count()
            == 1
    });
    h.act(Action::ShowHover);
    h.until("the explicit retry", |h| {
        server_log(h, &log)
            .iter()
            .filter(|m| *m == "textDocument/hover")
            .count()
            == 2
    });
    assert!(h.state.get().editor.language.hover.card.is_none());
    let _ = std::fs::remove_file(log);
}

#[test]
fn resting_the_pointer_on_a_word_shows_what_the_server_says_about_it() {
    // Leave room below the card's title, diagnostics and footer for another word.
    let source = format!("fn alpha() {{}}\n{}last line\n", "\n".repeat(15));
    let mut h = LanguageHarness::new(&source, &["--features", "hover", "--diagnostics"]);
    h.until_ready();
    let (x, y) = h.point_at(0, 1);
    h.move_to(x, y);
    assert!(!h.has_text("0:1"), "nothing before the pointer has rested");
    // The middle of "fn" is column 1 of line 0.
    h.until("the hover card", |h| h.has_text("0:1"));
    assert!(h.has_text("fake"), "the server's text is on the card");
    // Moving to another word replaces the card; leaving the text removes it.
    let (x, y) = h.point_at(16, 2);
    h.move_to(x, y);
    assert!(!h.has_text("0:1"), "the old card went with the pointer");
    h.until("the new hover card", |h| h.has_text("16:2"));
    h.move_to(790.0, 390.0);
    assert!(!h.has_text("16:2"), "the card stays after the pointer left");
    // Typing hides the card too. This word has no diagnostic, which would take the card instead.
    let (x, y) = h.point_at(16, 2);
    h.move_to(x, y);
    h.until("the card again", |h| h.has_text("16:2"));
    h.state.update(|app| {
        crate::app::editor::insert_text(app, "x", UiRect::new(0.0, 0.0, 800.0, 400.0));
    });
    h.render();
    assert!(!h.has_text("16:2"), "typing hides the card");
}

#[test]
fn a_diagnostic_under_the_pointer_keeps_the_server_hover_from_replacing_its_card() {
    let source = format!("fn alpha() {{}}\n{}last line\n", "\n".repeat(15));
    let mut h = LanguageHarness::new(&source, &["--features", "hover", "--diagnostics"]);
    h.until_ready();
    let (x, y) = h.point_at(0, 1);
    h.move_to(x, y);
    // The pointer is on an underline over "fn", as the editor reports it.
    h.state.update(|app| {
        let pane = app.workspace.active_pane();
        app.editor.editor_diagnostic_hover = Some((pane, 0..2));
    });
    let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while std::time::Instant::now() < until {
        h.render();
        assert!(
            !h.has_text("0:1"),
            "the server's hover must not replace the diagnostic"
        );
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    // Asking for the hover with the keyboard is still answered.
    h.set_cursor(1);
    crate::app::language_ui::hover::show_at_cursor(&h.state);
    h.until("the explicit hover card", |h| h.has_text("0:1"));
}

#[test]
fn dragging_across_the_hover_card_selects_its_text_and_copy_takes_it() {
    use lgui::core::{InputEvent, Point, PointerButton, PointerData};
    let mut h = LanguageHarness::new("fn alpha() {}\n", &["--features", "hover", "--diagnostics"]);
    h.until_ready();
    let (x, y) = h.point_at(0, 1);
    h.move_to(x, y);
    h.until("the hover card", |h| {
        h.has_text("0:1") && h.has_text("fake")
    });
    let rect_of = |h: &LanguageHarness, wanted: &str| {
        h.session
            .tree()
            .nodes()
            .iter()
            .find(|node| {
                node.text.as_deref().or_else(|| {
                    node.semantics
                        .as_ref()
                        .and_then(|semantics| semantics.value.as_deref())
                }) == Some(wanted)
            })
            .map(|node| node.layout_rect)
            .expect("the card text is drawn")
    };
    let (first, last) = (rect_of(&h, "0:1"), rect_of(&h, "fake"));
    let middle = |r: UiRect| (r.top + r.bottom) / 2.0;
    // Onto the card first, then press at the start of the first word and
    // drag to the end of the last.
    h.move_to(first.left + 1.0, middle(first));
    let at = |x, y| PointerData::mouse(Point::new(x, y));
    h.send(InputEvent::PointerDown {
        pointer: at(first.left + 1.0, middle(first)),
        button: PointerButton::Left,
    });
    h.send(InputEvent::PointerMove(at(last.right - 1.0, middle(last))));
    // Dragging out of the card keeps it, so the selection can be finished.
    h.send(InputEvent::PointerMove(at(790.0, 390.0)));
    assert!(
        h.has_text("0:1"),
        "the card stays while a drag from it is held"
    );
    h.send(InputEvent::PointerMove(at(last.right - 1.0, middle(last))));
    h.send(InputEvent::PointerUp {
        pointer: at(last.right - 1.0, middle(last)),
        button: PointerButton::Left,
    });
    let selected = h
        .state
        .get()
        .editor
        .language
        .hover
        .selection
        .clone()
        .expect("the card text is selected");
    assert!(
        selected.starts_with("0:1") && selected.contains("fake"),
        "selected {selected:?}"
    );
    assert!(h.has_text("0:1"), "selecting keeps the card");

    // Copy takes the selection, not the editor's.
    let clipboard = std::sync::Arc::new(TestClipboard::default());
    h.state.update(|app| {
        app.editor.language.hover.selection = Some(selected.clone());
    });
    crate::app::editor::execute_command(
        &h.state,
        loog_editor_core::commands::Command::Copy,
        h.rect,
        clipboard.clone(),
    );
    assert_eq!(
        clipboard.text.lock().unwrap().as_deref(),
        Some(selected.as_str())
    );
}
#[test]
fn a_server_without_hover_leaves_the_pointer_alone() {
    let mut h = LanguageHarness::new("fn alpha() {}\n", &["--features", "definition"]);
    h.until_ready();
    let (x, y) = h.point_at(0, 1);
    h.move_to(x, y);
    std::thread::sleep(std::time::Duration::from_millis(500));
    h.render();
    assert!(!h.has_text("0:1"));
    assert!(h.state.get().editor.language.hover.card.is_none());
}

#[test]
fn go_to_definition_jumps_selects_and_goes_back() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new(NAV_SOURCE, &["--features", "definition"]);
    h.until_ready();
    h.set_cursor(15);
    h.act(Action::GoToDefinition);
    h.until("the jump", |h| h.selection() == Some(0..1));
    h.act(Action::GoBack);
    h.until("coming back", |h| h.cursor() == 15);
    h.act(Action::GoForward);
    h.until("going forward again", |h| h.cursor() == 1);
}

#[test]
fn a_server_without_definitions_says_so() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new(NAV_SOURCE, &["--features", "hover"]);
    h.until_ready();
    h.act(Action::GoToDefinition);
    h.until("the message", |h| {
        h.state
            .get()
            .chrome
            .toast
            .as_ref()
            .is_some_and(|toast| toast.message.contains("No language server"))
    });
    assert!(h.state.get().editor.language.popup.is_none());
}

#[test]
fn definition_peek_keeps_the_document_and_history_until_opened_and_rejects_old_events() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new(NAV_SOURCE, &["--features", "definition"]);
    h.until_ready();
    h.set_cursor(15);
    h.act(Action::PeekDefinition);
    h.until("definition preview", |h| {
        crate::app::language_ui::peek::view(&h.state.get(), PaneId::new(1)).is_some()
    });
    assert_eq!(h.cursor(), 15);
    assert!(!h.state.get().editor.language.history.can_go_back());
    let old = crate::app::language_ui::peek::view(&h.state.get(), PaneId::new(1))
        .unwrap()
        .revision;
    h.act(Action::ClosePeek);
    crate::app::language_ui::peek::jump(&h.state, old, h.rect);
    assert_eq!(h.cursor(), 15);
    h.act(Action::PeekDefinition);
    h.until("new preview", |h| {
        h.state.get().editor.language.peek.is_some()
    });
    h.act(Action::OpenPeekTarget);
    h.until("preview target", |h| h.selection() == Some(0..1));
    h.act(Action::GoBack);
    h.until("preview history", |h| h.cursor() == 15);
}

#[test]
fn definition_peek_expires_on_edits_and_late_definition_responses_do_not_navigate() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new(
        NAV_SOURCE,
        &["--features", "definition", "--slow-ms", "180"],
    );
    h.until_ready();
    h.set_cursor(15);
    h.act(Action::GoToDefinition);
    h.set_cursor(10);
    std::thread::sleep(std::time::Duration::from_millis(250));
    h.render();
    assert_eq!(h.cursor(), 10);
    h.act(Action::PeekDefinition);
    h.until("preview", |h| h.state.get().editor.language.peek.is_some());
    h.type_text("x");
    assert!(h.state.get().editor.language.peek.is_none());
}

#[test]
fn navigation_history_uses_line_and_column_after_a_prior_line_changes_length() {
    use crate::features::keymap::action::Action;
    let source = "// comment\nfn alpha() {}\n";
    let mut h = LanguageHarness::new(source, &["--features", "definition"]);
    h.until_ready();
    let before = source.find("alpha").unwrap() + 2;
    h.set_cursor(before);
    h.act(Action::GoToDefinition);
    h.until("definition jump", |h| h.selection() == Some(0..1));
    h.state.update(|app| {
        let mut editor = app.workspace.active_editor_mut().unwrap();
        editor.set_cursor(0);
        loog_editor_core::normal::insert(&mut editor, "😀");
    });
    h.act(Action::GoBack);
    h.until("line column history", |h| h.cursor() == before + "😀".len());
}

#[test]
fn peeking_an_unopened_target_does_not_create_a_tab_and_dismissal_invalidates_queued_reads() {
    use crate::app::language_ui::{navigate::Place, peek};
    let mut h = LanguageHarness::new(NAV_SOURCE, &["--features", "definition"]);
    h.until_ready();
    let path = std::env::temp_dir().join(format!(
        "loog-peek-{}-{}.rs",
        std::process::id(),
        LANGUAGE_CASES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&path, "fn target() {}\n").unwrap();
    // Opening stores the resolved path; the temp dir is a symlink on macOS.
    let opened = path.canonicalize().unwrap();
    let tabs = h.state.get().workspace.documents.len();
    let cursor = h.cursor();
    peek::open(&h.state, Place::bytes(path.clone(), 3..9));
    h.state.update(peek::close);
    std::thread::sleep(std::time::Duration::from_millis(40));
    h.render();
    assert!(h.state.get().editor.language.peek.is_none());
    peek::open(&h.state, Place::bytes(path.clone(), 3..9));
    h.until("unopened preview", |h| {
        h.state.get().editor.language.peek.is_some()
    });
    assert_eq!(h.state.get().workspace.documents.len(), tabs);
    assert_eq!(h.cursor(), cursor);
    h.act(crate::features::keymap::action::Action::OpenPeekTarget);
    h.until("opened preview target", |h| {
        h.state.get().workspace.active_path() == Some(opened.as_path())
    });
    assert_eq!(h.state.get().workspace.documents.len(), tabs + 1);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn references_open_a_list_whose_rows_go_to_their_places() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new(NAV_SOURCE, &["--features", "references"]);
    h.until_ready();
    h.act(Action::FindAllReferences);
    h.until_popup("the references");
    h.render();
    assert_eq!(
        h.popup_labels().len(),
        3,
        "one file group and two references"
    );
    assert!(h.has_text("2 references"));
    h.act(Action::MenuSelectNext);
    h.act(Action::MenuConfirm);
    // The second reference is line 1, columns 2 to 4.
    h.until("the jump", |h| h.selection() == Some(16..18));
    assert!(
        h.state.get().editor.language.popup.is_none(),
        "the panel ends with the jump"
    );
}

#[test]
fn escape_closes_the_list_without_going_anywhere() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new(NAV_SOURCE, &["--features", "references"]);
    h.until_ready();
    h.set_cursor(15);
    h.act(Action::FindAllReferences);
    h.until_popup("the references");
    h.act(Action::MenuCancel);
    assert!(h.state.get().editor.language.popup.is_none());
    assert_eq!(h.cursor(), 15);
}

#[test]
fn the_outline_filters_as_you_type_and_goes_to_the_symbol() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new(NAV_SOURCE, &["--features", "symbols"]);
    h.until_ready();
    h.act(Action::ToggleOutline);
    h.until_popup("the outline");
    assert_eq!(h.popup_labels(), ["main"]);
    assert!(crate::app::language_ui::keys::type_text(
        &h.state, "zz", h.rect
    ));
    assert!(h.popup_labels().is_empty(), "nothing matches zz");
    h.act(Action::Backspace);
    h.act(Action::Backspace);
    assert!(crate::app::language_ui::keys::type_text(
        &h.state, "ma", h.rect
    ));
    assert_eq!(h.popup_labels(), ["main"]);
    h.act(Action::MenuConfirm);
    h.until("the jump", |h| h.selection() == Some(3..7));
}

#[test]
fn the_workspace_symbol_search_asks_again_as_the_text_changes() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new(NAV_SOURCE, &["--features", "workspaceSymbols"]);
    h.until_ready();
    h.act(Action::ToggleProjectSymbols);
    h.until("the first answer", |h| h.popup_labels() == ["sym-"]);
    assert!(crate::app::language_ui::keys::type_text(
        &h.state, "ab", h.rect
    ));
    h.until("the answer for ab", |h| h.popup_labels() == ["sym-ab"]);
}

#[test]
fn problems_are_visited_in_order_and_wrap() {
    use crate::features::keymap::action::Action;
    let mut h = LanguageHarness::new(NAV_SOURCE, &["--diagnostics"]);
    h.until_ready();
    h.until("diagnostics", |h| {
        let app = h.state.get();
        let doc = app
            .workspace
            .documents
            .values()
            .find(|d| d.is_text())
            .unwrap();
        let id = *app.workspace.documents.keys().next().unwrap();
        h.runtime
            .language_services()
            .and_then(|s| {
                s.results(doc.meta.local_path().unwrap(), &doc.stamp(id))
                    .diagnostics
            })
            .is_some_and(|found| !found.is_empty())
    });
    h.set_cursor(10);
    h.act(Action::GoToDiagnostic);
    assert_eq!(h.cursor(), 0, "after the last problem comes the first");
    h.set_cursor(10);
    h.act(Action::GoToPreviousDiagnostic);
    assert_eq!(h.cursor(), 0);
}
