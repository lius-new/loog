use super::*;

fn opened() -> PaletteState {
    let entries = palette::catalog(&[]);
    PaletteState {
        visible: true,
        entries: Arc::new(entries),
        ..Default::default()
    }
}

#[test]
fn the_theme_list_offers_every_theme_and_marks_the_current_one() {
    let current = ThemeId::default();
    let entries = theme_entries(current);
    assert!(!entries.is_empty());
    assert!(
        entries
            .iter()
            .all(|entry| matches!(entry.target, Target::Theme(_)) && entry.category == "Theme")
    );
    let marked: Vec<_> = entries
        .iter()
        .filter(|entry| entry.description == "Current theme")
        .collect();
    assert_eq!(marked.len(), 1);
    assert_eq!(marked[0].target, Target::Theme(current));
}

#[test]
fn the_theme_preview_follows_selection_and_clears_on_cancel() {
    use crate::features::keymap::action::Action;

    let mut app = AppState::new();
    let saved = app.preferences.values().theme;
    let preview = ThemeId::from_index(1);
    app.palette.visible = true;
    app.palette.entries = Arc::new(vec![
        Entry {
            id: "theme:saved".into(),
            title: "Saved".into(),
            category: "Theme".into(),
            description: String::new(),
            target: Target::Theme(saved),
        },
        Entry {
            id: "theme:preview".into(),
            title: "Preview".into(),
            category: "Theme".into(),
            description: String::new(),
            target: Target::Theme(preview),
        },
    ]);
    assert_eq!(display_theme(&app), saved);
    app.apply(Action::MenuSelectNext);
    assert_eq!(display_theme(&app), preview);
    app.palette.input.set_text("no matches");
    assert_eq!(display_theme(&app), saved);
    app.palette.input.set_text("preview");
    assert_eq!(display_theme(&app), preview);
    app.apply(Action::CloseOverlay);
    assert_eq!(display_theme(&app), saved);
    assert_eq!(app.preferences.values().theme, saved);
}

#[test]
fn the_command_list_offers_the_theme_picker() {
    let entries = palette::catalog(&[]);
    let select = entries
        .iter()
        .find(|entry| entry.id == "workspace::SelectTheme")
        .expect("Select Theme is listed");
    assert_eq!(select.title, "Select Theme");
}

#[test]
fn key_chips_split_a_label_and_keep_a_plus_key() {
    assert_eq!(key_chips("Ctrl+Shift+P"), ["Ctrl", "Shift", "P"]);
    assert_eq!(key_chips("Ctrl++"), ["Ctrl", "+"]);
}

#[test]
fn moving_wraps_and_keeps_the_selection_in_view() {
    let mut palette = opened();
    palette.move_selection(-1);
    let hits = palette.hits();
    assert_eq!(palette.selected, hits.len() - 1);
    let lines = palette.lines(&hits);
    assert!(palette.top + VISIBLE_ROWS > lines.len() - 1);
    palette.move_selection(1);
    assert_eq!(palette.selected, 0);
    assert_eq!(palette.top, 0);
}

#[test]
fn a_new_query_starts_from_the_first_match() {
    let mut palette = opened();
    palette.move_selection(5);
    assert_eq!(palette.selected, 5);
    palette.input.set_text("save");
    assert_eq!(palette.view(), (0, 0));
}

#[test]
fn empty_query_groups_rows_under_headers() {
    let palette = opened();
    let lines = palette.lines(&palette.hits());
    assert!(matches!(lines.first(), Some(Line::Header(_))));
}

#[test]
fn typed_query_names_each_group_once_when_matches_come_from_several() {
    let mut palette = opened();
    palette.input.set_text("save");
    let hits = palette.hits();
    let lines = palette.lines(&hits);
    let categories: std::collections::BTreeSet<_> = hits
        .iter()
        .map(|hit| palette.entries[hit.index].category.clone())
        .collect();
    let headers = lines
        .iter()
        .filter(|line| matches!(line, Line::Header(_)))
        .count();
    assert!(!hits.is_empty());
    assert_eq!(
        headers,
        if categories.len() > 1 {
            categories.len()
        } else {
            0
        }
    );
}

fn choice(id: &str, title: &str, group: &str) -> loog_extension_host::PaletteChoice {
    loog_extension_host::PaletteChoice {
        id: id.into(),
        title: title.into(),
        detail: None,
        group: Some(group.into()),
        trailing: None,
        depth: 0,
        expanded: None,
        icon: None,
        action: None,
        dim: false,
    }
}

fn extension_view(mode: PaletteMode, tags: &[&str]) -> PaletteView {
    let mut first = choice("one", "One", "Group");
    first.trailing = Some("Tip".into());
    PaletteView {
        tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
        placeholder: "Pick".into(),
        mode,
        choices: vec![first, choice("two", "Two", "Group")],
        activity: PaletteActivity::Idle,
        note: None,
        text: None,
        selected: None,
    }
}

/// A browsing view of a small tree under `path`, with the rows in the order given.
fn browse_view(path: &str) -> PaletteView {
    let mut folder = choice("/home", "home", "FILE TREE");
    folder.icon = Some(loog_extension_host::PaletteIcon::Folder);
    folder.expanded = Some(true);
    folder.action = Some("Open this folder".into());
    let mut file = choice("/home/a.txt", "a.txt", "FILE TREE");
    file.icon = Some(loog_extension_host::PaletteIcon::File);
    file.depth = 1;
    file.dim = true;
    let mut view = extension_view(PaletteMode::Browse, &["Host"]);
    view.choices = vec![choice("recent:/srv", "/srv", "RECENT"), folder, file];
    view.text = Some(path.into());
    view
}

#[test]
fn an_extension_can_select_a_row_by_its_id_and_the_list_scrolls_to_it() {
    let mut app = AppState::new();
    let mut view = browse_view("/");
    view.choices = (0..40)
        .map(|index| choice(&format!("row{index}"), &format!("Row {index}"), "TREE"))
        .collect();
    view.selected = Some("row30".into());
    apply_commands(
        &mut app,
        "acme.tool",
        1,
        vec![PaletteCommand::Open { session: 3, view }],
    );
    assert_eq!(app.palette.view().0, 30);
    let shown: Vec<String> = frame(&app)
        .rows
        .into_iter()
        .filter_map(|row| match row {
            Row::Item(item) if item.selected => Some(item.title),
            _ => None,
        })
        .collect();
    assert_eq!(
        shown,
        ["Row 30"],
        "the selected row is within the visible rows"
    );
}

#[test]
fn the_wheel_scrolls_the_list_and_leaves_the_active_row_and_a_redraw_alone() {
    let mut app = AppState::new();
    let mut view = browse_view("/");
    view.choices = (0..40)
        .map(|index| choice(&format!("row{index}"), &format!("Row {index}"), "TREE"))
        .collect();
    view.selected = Some("row2".into());
    apply_commands(
        &mut app,
        "acme.tool",
        1,
        vec![PaletteCommand::Open { session: 3, view }],
    );
    for _ in 0..4 {
        app.palette.scroll_list(true);
    }
    assert_eq!(
        app.palette.view().0,
        2,
        "the active row did not move with the wheel"
    );
    let top = app.palette.top;
    assert!(top > 0, "the list scrolled");
    let titles = |app: &AppState| -> Vec<String> {
        frame(app)
            .rows
            .into_iter()
            .filter_map(|row| match row {
                Row::Item(item) => Some(item.title),
                Row::Header(_) => None,
            })
            .collect()
    };
    assert_ne!(
        titles(&app).first().map(String::as_str),
        Some("Row 0"),
        "and is not snapped back"
    );
    // The extension redrawing the same rows does not undo it either.
    let mut again = browse_view("/");
    again.choices = (0..40)
        .map(|index| choice(&format!("row{index}"), &format!("Row {index}"), "TREE"))
        .collect();
    again.text = None;
    apply_commands(
        &mut app,
        "acme.tool",
        1,
        vec![PaletteCommand::Update {
            session: 3,
            view: again,
        }],
    );
    assert_eq!(app.palette.top, top);
    for _ in 0..40 {
        app.palette.scroll_list(false);
    }
    assert_eq!(app.palette.top, 0);
}

#[test]
fn a_browsing_session_has_no_active_row_until_one_is_chosen_or_named() {
    let selected_rows = |app: &AppState| {
        frame(app)
            .rows
            .into_iter()
            .filter(|row| matches!(row, Row::Item(item) if item.selected))
            .count()
    };
    let mut app = AppState::new();
    let mut view = browse_view("");
    view.text = None;
    apply_commands(
        &mut app,
        "acme.tool",
        1,
        vec![PaletteCommand::Open { session: 3, view }],
    );
    assert_eq!(selected_rows(&app), 0, "opening activates nothing");
    // The keys' first step in lands on the first row.
    app.palette.move_selection(1);
    assert_eq!(selected_rows(&app), 1);
    assert_eq!(app.palette.view().0, 0);
    // Typing puts it back, and a redraw that names no row leaves it so.
    app.palette.input.set_text("/nothing");
    app.palette.take_typed();
    let mut view = browse_view("/");
    view.text = None;
    apply_commands(
        &mut app,
        "acme.tool",
        1,
        vec![PaletteCommand::Update { session: 3, view }],
    );
    assert_eq!(
        selected_rows(&app),
        0,
        "a path that names no row activates none"
    );
    // A row the extension names is active.
    app.palette.input.set_text("/home");
    app.palette.take_typed();
    let mut view = browse_view("/");
    view.text = None;
    view.selected = Some("/home".into());
    apply_commands(
        &mut app,
        "acme.tool",
        1,
        vec![PaletteCommand::Update { session: 3, view }],
    );
    assert_eq!(selected_rows(&app), 1);
    assert_eq!(app.palette.view().0, 1);
}

#[test]
fn a_browsing_session_lists_the_rows_as_given_and_keeps_their_tree_marks() {
    let mut app = AppState::new();
    apply_commands(
        &mut app,
        "acme.tool",
        1,
        vec![PaletteCommand::Open {
            session: 3,
            view: browse_view("/home/"),
        }],
    );
    assert_eq!(app.palette.input.text(), "/home/");
    // What is typed is a path, not a filter: every row stays, in the extension's order.
    app.palette.input.set_text("/nothing/matches");
    let frame = frame(&app);
    let rows: Vec<_> = frame.rows.iter().collect();
    assert!(matches!(rows[0], Row::Header(label) if label == "RECENT"));
    let items: Vec<_> = frame
        .rows
        .iter()
        .filter_map(|row| match row {
            Row::Item(item) => Some(item),
            Row::Header(_) => None,
        })
        .collect();
    assert_eq!(items.len(), 3);
    assert_eq!(items[1].expanded, Some(true));
    assert_eq!(items[1].action.as_deref(), Some("Open this folder"));
    assert_eq!(items[2].depth, 1);
    assert!(items[2].dim);
    assert!(items.iter().all(|item| !item.hovered));
}

#[test]
fn typing_in_a_browsing_session_is_reported_once_and_a_text_the_extension_set_is_not() {
    let mut app = AppState::new();
    apply_commands(
        &mut app,
        "acme.tool",
        1,
        vec![PaletteCommand::Open {
            session: 3,
            view: browse_view("/home/"),
        }],
    );
    assert!(
        app.palette.take_typed().is_none(),
        "the preset text is not typing"
    );
    app.palette.input.set_text("/home/li");
    let answer = app.palette.take_typed().expect("typing is reported");
    assert!(matches!(
        answer.event,
        loog_extension_host::PaletteEvent::Input(ref input) if input.text == "/home/li" && input.session == 3
    ));
    assert!(app.palette.take_typed().is_none(), "and only once");
    apply_commands(
        &mut app,
        "acme.tool",
        1,
        vec![PaletteCommand::Update {
            session: 3,
            view: PaletteView {
                text: Some("/home/liu/".into()),
                ..browse_view("")
            },
        }],
    );
    assert_eq!(app.palette.input.text(), "/home/liu/");
    assert!(
        app.palette.take_typed().is_none(),
        "an update by the extension is not echoed"
    );
}

#[test]
fn a_browsing_answer_carries_the_row_the_text_and_how_it_was_chosen() {
    let mut app = AppState::new();
    apply_commands(
        &mut app,
        "acme.tool",
        1,
        vec![PaletteCommand::Open {
            session: 3,
            view: browse_view("/home/"),
        }],
    );
    let hits = app.palette.hits();
    let enter = loog_extension_host::PaletteTrigger::Enter;
    let answer = browse_answer(
        &app,
        hits.get(1),
        loog_extension_host::PaletteTrigger::Action,
        false,
    )
    .unwrap();
    assert!(matches!(
        answer.event,
        loog_extension_host::PaletteEvent::Accepted(ref accepted)
            if accepted.choice.as_deref() == Some("/home")
                && accepted.text == "/home/"
                && accepted.trigger == loog_extension_host::PaletteTrigger::Action
    ));
    // Enter with no row selected still answers, with the text.
    let answer = browse_answer(&app, None, enter, false).unwrap();
    assert!(matches!(
        answer.event,
        loog_extension_host::PaletteEvent::Accepted(ref accepted) if accepted.choice.is_none()
    ));
    // Tab needs a row to complete.
    assert!(browse_answer(&app, None, enter, true).is_none());
    let answer = browse_answer(&app, hits.get(2), enter, true).unwrap();
    assert!(matches!(
        answer.event,
        loog_extension_host::PaletteEvent::Complete(_)
    ));
}

#[test]
fn the_pointer_shows_a_rows_action_and_the_keys_take_it_away() {
    let mut app = AppState::new();
    apply_commands(
        &mut app,
        "acme.tool",
        1,
        vec![PaletteCommand::Open {
            session: 3,
            view: browse_view("/"),
        }],
    );
    app.palette.hovered = Some(1);
    let shown = |app: &AppState| {
        frame(app)
            .rows
            .into_iter()
            .filter_map(|row| match row {
                Row::Item(item) => Some(item.hovered),
                Row::Header(_) => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(&app), [false, true, false]);
    app.palette.move_selection(1);
    assert_eq!(shown(&app), [false, false, false]);
}

#[test]
fn an_extension_session_shows_its_choices_under_the_palette() {
    let mut app = AppState::new();
    apply_commands(
        &mut app,
        "acme.tool",
        1,
        vec![PaletteCommand::Open {
            session: 7,
            view: extension_view(PaletteMode::Choose, &["Step"]),
        }],
    );
    assert!(app.palette.visible);
    let frame = frame(&app);
    assert_eq!(frame.tags, ["Step"]);
    assert_eq!(frame.placeholder, "Pick");
    let items: Vec<_> = frame
        .rows
        .iter()
        .filter_map(|row| match row {
            Row::Item(item) => Some(item),
            Row::Header(_) => None,
        })
        .collect();
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|item| item.extension));
    assert_eq!(items[0].trailing.as_deref(), Some("Tip"));
}

#[test]
fn a_session_without_rows_shows_no_count_or_empty_message() {
    let mut app = AppState::new();
    let mut view = extension_view(PaletteMode::Choose, &["Step"]);
    view.choices.clear();
    view.activity = PaletteActivity::Busy;
    apply_commands(
        &mut app,
        "acme.tool",
        1,
        vec![PaletteCommand::Open { session: 1, view }],
    );
    let frame = frame(&app);
    assert!(frame.position.is_empty());
    assert!(frame.empty.is_none());
    assert_eq!(frame.activity, Activity::Busy);
}

#[test]
fn closing_the_palette_cancels_the_session_but_an_extension_close_does_not() {
    let mut app = AppState::new();
    let open = |app: &mut AppState, session| {
        apply_commands(
            app,
            "acme.tool",
            1,
            vec![PaletteCommand::Open {
                session,
                view: extension_view(PaletteMode::Choose, &[]),
            }],
        )
    };
    open(&mut app, 1);
    app.palette.close();
    let answers = take_answers(&mut app);
    assert!(matches!(
        answers[0].event,
        loog_extension_host::PaletteEvent::Cancelled(1)
    ));
    open(&mut app, 2);
    apply_commands(
        &mut app,
        "acme.tool",
        1,
        vec![PaletteCommand::Close { session: 2 }],
    );
    assert!(!app.palette.visible);
    assert!(take_answers(&mut app).is_empty());
}

#[test]
fn replacing_a_session_cancels_the_earlier_one() {
    let mut app = AppState::new();
    for session in [1, 2] {
        apply_commands(
            &mut app,
            "acme.tool",
            1,
            vec![PaletteCommand::Open {
                session,
                view: extension_view(PaletteMode::Choose, &[]),
            }],
        );
    }
    let answers = take_answers(&mut app);
    assert_eq!(answers.len(), 1);
    assert!(matches!(
        answers[0].event,
        loog_extension_host::PaletteEvent::Cancelled(1)
    ));
}

#[test]
fn a_secret_session_masks_the_field_and_a_new_step_starts_it_empty() {
    let mut app = AppState::new();
    apply_commands(
        &mut app,
        "acme.tool",
        1,
        vec![PaletteCommand::Open {
            session: 1,
            view: extension_view(PaletteMode::Secret, &["Password"]),
        }],
    );
    assert!(app.palette.input.masked);
    assert!(frame(&app).rows.is_empty(), "a text session lists no rows");
    app.palette.input.set_text("hunter2");
    apply_commands(
        &mut app,
        "acme.tool",
        1,
        vec![PaletteCommand::Update {
            session: 1,
            view: extension_view(PaletteMode::Choose, &["Next"]),
        }],
    );
    assert!(!app.palette.input.masked);
    assert!(app.palette.input.text().is_empty());
}

#[test]
fn published_entries_join_the_command_list_and_go_when_withdrawn() {
    let mut app = AppState::new();
    let entry = loog_extension_host::PaletteEntry {
        id: "a".into(),
        title: "Open A".into(),
        detail: Some("detail".into()),
        category: "Places".into(),
    };
    apply_commands(
        &mut app,
        "acme.tool",
        3,
        vec![PaletteCommand::Entries(vec![entry])],
    );
    let listed = published_entries(&app.palette.published);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].category, "Places");
    assert!(matches!(
        &listed[0].target,
        Target::ExtensionEntry { owner, generation: 3, id } if owner == "acme.tool" && id == "a"
    ));
    apply_commands(
        &mut app,
        "acme.tool",
        3,
        vec![PaletteCommand::Entries(vec![])],
    );
    assert!(published_entries(&app.palette.published).is_empty());
}
#[test]
fn kept_rows_are_listed_for_stopped_extensions_and_give_way_to_the_rows_a_running_one_publishes() {
    let kept = |id: &str| loog_extension_host::PaletteEntry {
        id: id.into(),
        title: format!("Open {id}"),
        detail: Some("detail".into()),
        category: "Saved".into(),
    };
    let retained = vec![
        ("acme.live".to_owned(), vec![kept("old")]),
        ("acme.stopped".to_owned(), vec![kept("a"), kept("b")]),
    ];
    let mut app = AppState::new();
    apply_commands(
        &mut app,
        "acme.live",
        5,
        vec![PaletteCommand::Entries(vec![kept("fresh")])],
    );
    let listed = retained_entries(&retained, &app.palette.published);
    assert_eq!(listed.len(), 2, "the running extension is not listed twice");
    assert!(listed.iter().all(|entry| matches!(
        &entry.target,
        Target::RetainedEntry { owner, .. } if owner == "acme.stopped"
    )));
    assert_eq!(listed[0].id, "acme.stopped:a");
    assert_eq!(listed[1].title, "Open b");
    assert_eq!(listed[1].description, "detail");
    // Asking to keep rows is the service's business: the palette lists nothing for it.
    apply_commands(
        &mut app,
        "acme.stopped",
        1,
        vec![PaletteCommand::Retain(vec![kept("x")])],
    );
    assert!(!app.palette.published.contains_key("acme.stopped"));
}

#[test]
fn the_language_list_offers_english_and_each_installed_language_and_applies_a_choice() {
    use crate::features::localization::{self as loc, Locale};
    let _turn = loc::TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
    loc::set_available(vec![Locale {
        tag: "xx-Test".to_owned(),
        label: "Testish".to_owned(),
        messages: Arc::new([("Language".to_owned(), "Sprache".to_owned())].into()),
    }]);

    let entries = language_entries(Some("XX-test"));
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].target, Target::Language(None));
    assert_eq!(entries[0].title, "English");
    assert_eq!(entries[1].title, "Testish");
    assert_eq!(entries[1].description, "Current language");
    assert_eq!(entries[0].description, "Default");

    let mut app = AppState::new();
    crate::app::display_language::set(&mut app, Some("xx-Test".to_owned()));
    assert_eq!(
        app.preferences.values().ui_language.as_deref(),
        Some("xx-Test")
    );
    assert_eq!(loc::tr("Language"), "Sprache");
    crate::app::display_language::set(&mut app, None);
    assert_eq!(app.preferences.values().ui_language, None);
    assert_eq!(loc::tr("Language"), "Language");
    loc::set_available(Vec::new());
}
