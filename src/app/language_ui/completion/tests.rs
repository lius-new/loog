use super::*;

#[test]
fn a_commit_character_only_accepts_a_match_that_starts_a_word() {
    // Typed from the first letter, or at a word of the name.
    assert!(starts_a_word("console", &[0, 1, 2]));
    assert!(starts_a_word("consoleLog", &[7, 8]), "a camel-case word");
    assert!(starts_a_word("console_log", &[8]), "after a separator");
    assert!(starts_a_word("foo", &[]), "nothing typed");
    // The letters of `console` are all in this name, but not as its words.
    let scattered =
        crate::features::language_service::fuzzy::fuzzy("console", "ondeviceorientationabsolute")
            .unwrap();
    assert!(!starts_a_word(
        "ondeviceorientationabsolute",
        &scattered.positions
    ));
}

fn word_session() -> Session {
    let mut app = AppState::new();
    app.workspace.open_path(
        std::env::temp_dir().join("completion-refresh.rs"),
        "\nalpha0 alpha1 alpha2 alpha3 alpha4 alpha5 alpha6".into(),
    );
    app.workspace.active_editor_mut().unwrap().set_cursor(0);
    words(&mut app);
    app.editor.language.completion.take().unwrap()
}

fn candidates(items: serde_json::Value, instance: u64) -> Completion {
    Completion::merge(
        0,
        0,
        vec![(
            instance,
            0,
            reply::completion(
                &items,
                crate::features::language_service::capabilities::PositionEncoding::Utf16,
            ),
        )],
    )
}

/// What a big server answer costs the application thread. Opt in; prints.
#[test]
#[ignore = "measurement: how the cost of an answer grows with its size"]
fn how_the_cost_of_a_server_answer_grows_with_its_size() {
    use crate::features::language_service::capabilities::PositionEncoding;
    use std::time::Instant;
    for count in [321usize, 2_000, 10_000, 20_000] {
        let items = (0..count)
            .map(|i| {
                json!({
                    "label": format!("someGlobalName{i}"),
                    "kind": 6,
                    "sortText": format!("11{i:06}"),
                    "data": {"entryNames": [format!("someGlobalName{i}")], "file": "main.mjs", "line": 1, "offset": 1},
                    "labelDetails": {"description": "node:process"},
                    "commitCharacters": [".", ",", ";"],
                })
            })
            .collect::<Vec<_>>();
        let list = json!({"isIncomplete": false, "items": items});
        let started = Instant::now();
        let parsed = reply::completion(&list, PositionEncoding::Utf16);
        let parse = started.elapsed();
        let started = Instant::now();
        let merged = Completion::merge(0, 0, vec![(1, 0, parsed)]);
        let merge = started.elapsed();
        let mut session = word_session();
        let started = Instant::now();
        replace_candidates(&mut session, merged, "con");
        let replace = started.elapsed();
        let started = Instant::now();
        let rows = view(&session).rows.len();
        let build = started.elapsed();
        println!(
            "ANSWER_COST {count} items: parse {:.0}ms, merge {:.0}ms, replace {:.0}ms, view {:.1}ms ({rows} rows)",
            parse.as_secs_f64() * 1000.0,
            merge.as_secs_f64() * 1000.0,
            replace.as_secs_f64() * 1000.0,
            build.as_secs_f64() * 1000.0,
        );
    }
}

#[test]
fn a_long_list_builds_only_the_rows_on_screen_and_keeps_whole_list_indexes() {
    let mut session = word_session();
    let items = (0..3000)
        .map(|index| json!({"label": format!("name{index}")}))
        .collect::<Vec<_>>();
    replace_candidates(&mut session, candidates(json!(items), 1), "");
    assert_eq!(session.shown.len(), 3000);
    let top = view(&session);
    assert_eq!((top.rows.len(), top.offset, top.total), (10, 0, 3000));
    assert!(top.sample.is_empty(), "the first rows are the window");
    session.set_selected(1234);
    let middle = view(&session);
    assert_eq!(middle.rows.len(), 10, "not the whole list");
    assert_eq!(middle.total, 3000);
    assert!(
        middle.offset <= 1234 && 1234 < middle.offset + middle.rows.len(),
        "the selected row is in the window"
    );
    assert_eq!(middle.selected, 1234, "indexes are those of the whole list");
    assert_eq!(middle.scroll, session.scroll);
    assert_eq!(middle.offset, session.scroll);
    assert!(middle.sample.len() <= SAMPLE_ROWS && !middle.sample.is_empty());
    // The list is sorted, so what stands at 1234 is not "name1234".
    let wanted = &session.data.entries[session.shown[1234].entry].item.label;
    assert_eq!(&middle.rows[1234 - middle.offset].label, wanted);
}

#[test]
fn badge_column_follows_the_entire_filtered_list() {
    let mut session = word_session();
    assert!(!view(&session).show_badge_column);

    let mut items = (0..SAMPLE_ROWS)
        .map(|index| json!({"label": format!("alpha{index}")}))
        .collect::<Vec<_>>();
    items.push(json!({"label": "alphaOther", "kind": 99}));
    items.push(json!({"label": "omega", "kind": 3}));
    replace_candidates(&mut session, candidates(json!(items), 1), "");
    session.scroll_by(1);
    let mixed = view(&session);
    assert_eq!(mixed.sample.len(), SAMPLE_ROWS);
    assert!(
        mixed
            .rows
            .iter()
            .chain(mixed.sample.iter())
            .all(|row| row.badge.is_empty())
    );
    assert!(mixed.show_badge_column);

    refilter(&mut session, "alpha");
    let filtered = view(&session);
    assert_eq!(filtered.total, SAMPLE_ROWS + 1);
    assert!(!filtered.show_badge_column);
}

#[test]
fn replacing_candidates_rebuilds_old_indices_for_every_shorter_list() {
    for count in 0..=7 {
        let mut session = word_session();
        session.set_selected(6);
        let items = (0..count)
            .map(|index| json!({"label": format!("alpha{index}")}))
            .collect::<Vec<_>>();
        replace_candidates(&mut session, candidates(json!(items), 1), "");
        assert_eq!(session.shown.len(), count);
        assert_eq!(view(&session).rows.len(), count);
        assert!(
            session
                .shown
                .iter()
                .all(|shown| shown.entry < session.data.entries.len())
        );
        if count == 0 {
            assert!(session.selected_entry().is_none());
        } else {
            assert!(session.selected_entry().is_some());
            assert_eq!(session.selected, if count == 7 { 6 } else { 0 });
        }
    }
    let mut session = word_session();
    session.set_selected(6);
    replace_candidates(
        &mut session,
        candidates(
            json!([
                {"label":"alpha9"}, {"label":"alpha6"}, {"label":"alpha8"}
            ]),
            1,
        ),
        "",
    );
    assert_eq!(session.selected_entry().unwrap().item.label, "alpha6");
    assert_eq!(session.selected, 0);
    assert_eq!(session.shown[0].entry, 1);
}

#[test]
fn resolved_candidates_are_reused_only_for_the_same_server_and_payload() {
    let original = json!([{"label":"alpha", "data":1}]);
    let mut session = word_session();
    replace_candidates(&mut session, candidates(original.clone(), 7), "");
    let entries = std::sync::Arc::make_mut(&mut session.data.entries);
    entries[0].resolved = true;
    entries[0].item.documentation = Some("old docs".into());
    for (items, instance, reused) in [
        (original.clone(), 7, true),
        (original, 8, false),
        (json!([{"label":"alpha", "data":2}]), 7, false),
    ] {
        let mut refreshed = session.clone();
        replace_candidates(&mut refreshed, candidates(items, instance), "");
        assert_eq!(refreshed.data.entries[0].resolved, reused);
        assert_eq!(
            refreshed.data.entries[0].item.documentation.is_some(),
            reused
        );
    }
}

fn extension_item(label: &str, data: &str) -> serde_json::Value {
    json!({
        "label": label,
        "insertText": format!("{label}()"),
        "x-loog": { "extension": "example.tools", "provider": "example.tools.complete", "data": data },
    })
}

/// A live session on a document: returns the app and the session's identity.
fn app_with_session() -> (AppState, FileId, u64, usize) {
    app_with_text_session("lo", 2)
}

fn app_with_text_session(text: &str, cursor: usize) -> (AppState, FileId, u64, usize) {
    let mut app = AppState::new();
    app.workspace.open_path(
        std::env::temp_dir().join("completion-external.rs"),
        text.into(),
    );
    app.workspace
        .active_editor_mut()
        .unwrap()
        .set_cursor(cursor);
    let mut session = word_session();
    let file = app.workspace.active_document().unwrap();
    let t = target(&app, app.workspace.active_pane()).unwrap();
    session.pane = t.pane;
    session.view = t.view;
    session.input_generation = t.input_generation;
    session.requested = t.text.clone();
    session.last_cursor = t.cursor;
    session.last_version = t.stamp.version;
    session.local_identity = None;
    session.document = file;
    session.incarnation = app.workspace.documents[&file].stamp(file).incarnation;
    session.data = Completion {
        word_start: word_start(text, cursor),
        cursor,
        ..Completion::default()
    };
    session.external_pending = 1;
    let incarnation = session.incarnation;
    app.editor.language.completion = Some(session);
    (app, file, incarnation, word_start(text, cursor))
}

#[test]
fn deleting_to_an_empty_manual_prefix_requeries_an_incomplete_provider_list() {
    use crate::app::language_services::{CapabilitySource, ExternalAnswers, LanguageServices};
    use crate::features::providers::{Cancellation, PartSink};
    use std::sync::Mutex;
    struct Source(Arc<Mutex<Vec<usize>>>);
    impl ExternalAnswers for Source {
        fn capabilities(
            &self,
            _: Option<&loog_workspace_api::ResourceRef>,
        ) -> Vec<CapabilitySource> {
            vec![CapabilitySource {
                id: crate::features::providers::EXTERNAL_SOURCE | 1,
                run: 1,
                revision: 1,
                providers: crate::features::language_service::providers::Providers {
                    completion: Some(Default::default()),
                    ..Default::default()
                },
            }]
        }
        fn expected(&self, _: &RequestSpec) -> usize {
            1
        }
        fn ask(&self, spec: RequestSpec, _: usize, sink: PartSink) -> Option<Cancellation> {
            self.0.lock().unwrap().push(spec.start);
            sink.deliver(None);
            None
        }
    }
    let asked = Arc::new(Mutex::new(Vec::new()));
    let services = LanguageServices::new();
    services.set_external(Arc::new(Source(asked.clone())));
    let queue = crate::app::test_support::UiTasks::default();
    let runtime = Arc::new(crate::app::runtime::AppRuntime::default());
    runtime.set_application(queue.application());
    runtime.install_language_services(services);
    let (mut app, _, _, _) = app_with_text_session("a", 1);
    let session = app.editor.language.completion.as_mut().unwrap();
    session.manual = true;
    session.data.incomplete = true;
    app.workspace
        .active_editor_mut()
        .unwrap()
        .select_range(0..1);
    app.workspace
        .active_editor_mut()
        .unwrap()
        .replace_selection("", EditKind::Typing)
        .unwrap();
    let state = crate::app::test_support::live(app).with_runtime(&runtime);
    state.update(|app| observe(&state, app, None));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while asked.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
        queue.run_all();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(*asked.lock().unwrap(), vec![0]);
}

#[test]
fn typed_commit_characters_accept_utf8_edits_and_leave_the_caret_before_trailing_text() {
    use crate::features::extensions::providers::{Offered, completion_json};
    for c in ['.', '中'] {
        let original = "中 lo rest";
        let (mut app, file, incarnation, start) = app_with_text_session(original, "中 lo".len());
        let source = crate::features::providers::EXTERNAL_SOURCE | 1;
        let item = Offered {
            label: "loog".into(),
            text_edit: Some((start.."中 lo".len(), "loog".into())),
            additional_text_edits: vec![(0..0, "import x;\n".into())],
            insert_text_format: Some(1),
            commit_characters: vec![c.to_string()],
            command: Some(("accepted".into(), "[]".into())),
            ..Default::default()
        };
        let (items, dropped) =
            completion_json("example.tools", "example.tools.complete", original, &[item]);
        assert_eq!(dropped, 0);
        offer_external(
            &mut app,
            file,
            incarnation,
            start,
            source,
            1000,
            Some((items, false)),
        );
        app.workspace
            .active_editor_mut()
            .unwrap()
            .replace_selection(&c.to_string(), EditKind::Typing)
            .unwrap();
        let context = crate::app::test_support::live(app.clone());
        observe(&context, &mut app, Some(c));
        let expected = format!("import x;\n中 loog{c} rest");
        let editor = app.workspace.active_editor().unwrap();
        assert_eq!(editor.text_snapshot().as_str(), expected);
        assert_eq!(editor.cursor(), expected.find(" rest").unwrap());
    }
}

#[test]
fn an_import_at_the_primary_edits_start_keeps_snippet_stops_on_the_completion() {
    use crate::features::extensions::providers::{Offered, completion_json};
    let original = "lo tail";
    let (mut app, file, incarnation, start) = app_with_text_session(original, 2);
    let source = crate::features::providers::EXTERNAL_SOURCE | 1;
    let item = Offered {
        label: "loog".into(),
        text_edit: Some((0..2, "loog(${1:x})$0".into())),
        additional_text_edits: vec![(0..0, "import x;\n".into())],
        insert_text_format: Some(2),
        ..Default::default()
    };
    let (items, dropped) =
        completion_json("example.tools", "example.tools.complete", original, &[item]);
    assert_eq!(dropped, 0);
    offer_external(
        &mut app,
        file,
        incarnation,
        start,
        source,
        1000,
        Some((items, false)),
    );
    assert!(accept(&mut app, None));
    let editor = app.workspace.active_editor().unwrap();
    assert_eq!(editor.text_snapshot().as_str(), "import x;\nloog(x) tail");
    let selection = editor.selection().unwrap();
    assert_eq!(
        selection,
        "import x;\nloog(".len().."import x;\nloog(x".len()
    );
}

#[test]
fn an_extensions_items_join_the_list_filter_with_typing_and_keep_their_origin() {
    let source = crate::features::providers::EXTERNAL_SOURCE | 1;
    let (mut app, file, incarnation, word_start) = app_with_session();
    offer_external(
        &mut app,
        file,
        incarnation,
        word_start,
        source,
        1000,
        Some((
            vec![
                extension_item("loog_hello", "h"),
                extension_item("other", "o"),
            ],
            false,
        )),
    );
    let session = app
        .editor
        .language
        .completion
        .as_ref()
        .expect("the list stays open");
    assert_eq!(session.external_pending, 0);
    let shown: Vec<_> = session
        .shown
        .iter()
        .map(|s| session.data.entries[s.entry].item.label.as_str())
        .collect();
    assert_eq!(shown, ["loog_hello"], "filtered by the typed \"lo\"");
    let entry = &session.data.entries[session.shown[0].entry];
    assert_eq!(entry.instance, source);
    assert_eq!(entry.item.plain_insert(), "loog_hello()");
}

#[test]
fn an_answer_for_another_word_or_document_life_is_ignored() {
    let source = crate::features::providers::EXTERNAL_SOURCE | 1;
    let (mut app, file, incarnation, _) = app_with_session();
    for (inc, start) in [(incarnation + 1, 0), (incarnation, 5)] {
        offer_external(
            &mut app,
            file,
            inc,
            start,
            source,
            1000,
            Some((vec![extension_item("loog_hello", "h")], false)),
        );
    }
    let session = app.editor.language.completion.as_ref().unwrap();
    assert!(session.data.entries.is_empty());
    assert_eq!(
        session.external_pending, 1,
        "still waiting for the right answer"
    );
}

#[test]
fn a_session_with_nothing_to_show_closes_only_after_every_extension_answered() {
    let source = crate::features::providers::EXTERNAL_SOURCE | 1;
    let (mut app, file, incarnation, word_start) = app_with_session();
    app.editor
        .language
        .completion
        .as_mut()
        .unwrap()
        .external_pending = 2;
    offer_external(
        &mut app,
        file,
        incarnation,
        word_start,
        source,
        1000,
        Some((vec![], false)),
    );
    assert!(
        app.editor.language.completion.is_some(),
        "one extension is still working"
    );
    offer_external(
        &mut app,
        file,
        incarnation,
        word_start,
        source | 2,
        1000,
        None,
    );
    assert!(app.editor.language.completion.is_none());
}

#[test]
fn a_new_answer_from_a_source_replaces_its_earlier_items_and_survives_server_merges() {
    let source = crate::features::providers::EXTERNAL_SOURCE | 1;
    let (mut app, file, incarnation, word_start) = app_with_session();
    offer_external(
        &mut app,
        file,
        incarnation,
        word_start,
        source,
        1000,
        Some((vec![extension_item("loog_a", "a")], true)),
    );
    offer_external(
        &mut app,
        file,
        incarnation,
        word_start,
        source,
        1000,
        Some((vec![extension_item("loog_b", "b")], false)),
    );
    let session = app.editor.language.completion.as_ref().unwrap();
    let labels: Vec<_> = session
        .data
        .entries
        .iter()
        .map(|e| e.item.label.as_str())
        .collect();
    assert_eq!(labels, ["loog_b"]);
    // The stored lists are what a later server answer is merged with.
    assert_eq!(session.external.len(), 1);
}

#[test]
fn a_resolved_item_updates_only_the_entry_that_matches_its_origin() {
    let source = crate::features::providers::EXTERNAL_SOURCE | 1;
    let (mut app, file, incarnation, word_start) = app_with_session();
    let offered = extension_item("loog_hello", "h");
    offer_external(
        &mut app,
        file,
        incarnation,
        word_start,
        source,
        1000,
        Some((vec![offered.clone()], false)),
    );
    let mut done = offered.clone();
    done["documentation"] = json!("docs for h");
    offer_resolved(&mut app, source | 9, &offered, &done);
    assert!(
        !app.editor
            .language
            .completion
            .as_ref()
            .unwrap()
            .data
            .entries[0]
            .resolved,
        "another source"
    );
    offer_resolved(&mut app, source, &offered, &done);
    let entry = &app
        .editor
        .language
        .completion
        .as_ref()
        .unwrap()
        .data
        .entries[0];
    assert!(entry.resolved && entry.item.documentation.is_some());
    assert_eq!(entry.item.raw, offered, "the original identity is kept");
}

#[test]
fn extension_items_reach_a_live_session_through_the_running_host() {
    use crate::app::extensions::host::ExtensionHost;
    use crate::app::extensions::tests::{language_of, package_dir_with, provider_manifest};
    use crate::app::{
        runtime::AppRuntime,
        test_support::{UiTasks, live},
    };
    use std::time::Instant;

    let cache = crate::app::extensions::tests::precompiled_cache().clone();
    let path =
        std::env::temp_dir().join(format!("loog-live-completion-{}.txt", std::process::id()));
    let queue = UiTasks::default();
    let runtime = Arc::new(AppRuntime::default());
    runtime.set_application(queue.application());
    runtime.install_language_services(crate::app::language_services::LanguageServices::new());
    let mut app = AppState::new();
    app.workspace.open_path(path.clone(), "lo".into());
    app.workspace.active_editor_mut().unwrap().set_cursor(2);
    let file = app.workspace.active_document().unwrap();
    let mut session = word_session();
    let pane = app.workspace.active_pane();
    let t = target(&app, pane).unwrap();
    session.pane = pane;
    session.document = file;
    session.view = t.view;
    session.input_generation = t.input_generation;
    session.requested = t.text.clone();
    session.last_cursor = t.cursor;
    session.last_version = t.stamp.version;
    session.incarnation = t.stamp.incarnation;
    session.data = Completion {
        word_start: 0,
        cursor: 2,
        ..Completion::default()
    };
    app.editor.language.completion = Some(session);
    let state = live(app).with_runtime(&runtime);

    let host = ExtensionHost::start(
        state.clone(),
        queue.application(),
        cache,
        runtime.trust().clone(),
        None,
    )
    .unwrap();
    host.service().set_clock(|| 0); // cold start time is not under test
    host.load_package(&package_dir_with(
        "live-completion",
        &provider_manifest(&language_of(&path)),
    ))
    .unwrap();
    runtime.install_extensions(host);

    state.update(|app| request(&state, app, true, None));
    assert!(
        state
            .get()
            .editor
            .language
            .completion
            .as_ref()
            .unwrap()
            .handle
            .is_some()
    );

    let limit = Instant::now() + Duration::from_secs(60);
    loop {
        queue.run_all();
        let app = state.get();
        let session = app
            .editor
            .language
            .completion
            .as_ref()
            .expect("the list stays open");
        if !session.data.entries.is_empty() {
            let labels: Vec<_> = session
                .data
                .entries
                .iter()
                .map(|e| e.item.label.clone())
                .collect();
            assert_eq!(labels, ["loog_hello", "loog_world"]);
            assert_eq!(session.external_pending, 0);
            assert_eq!(session.shown.len(), 2, "both match the typed \"lo\"");
            break;
        }
        assert!(Instant::now() < limit, "the extension never answered");
        std::thread::sleep(Duration::from_millis(10));
    }

    // Resolving the highlighted item goes back to the extension that offered it.
    state.update(|app| resolve_selected(&state, app));
    let limit = Instant::now() + Duration::from_secs(60);
    loop {
        queue.run_all();
        let app = state.get();
        let session = app.editor.language.completion.as_ref().unwrap();
        if session.data.entries.iter().any(|e| e.resolved) {
            let docs = session
                .data
                .entries
                .iter()
                .find(|e| e.resolved)
                .and_then(|e| e.item.documentation.clone());
            assert!(docs.is_some(), "the resolved item has documentation");
            break;
        }
        assert!(Instant::now() < limit, "the resolve never came back");
        std::thread::sleep(Duration::from_millis(10));
    }
    state.update(|app| request(&state, app, true, Some('!')));
    let limit = Instant::now() + Duration::from_secs(60);
    loop {
        queue.run_all();
        let ready = state
            .get()
            .editor
            .language
            .completion
            .as_ref()
            .is_some_and(|session| session.data.entries.iter().any(|entry| entry.item.snippet));
        if ready {
            break;
        }
        assert!(
            Instant::now() < limit,
            "the edit-bearing completion never arrived"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    {
        let app = state.get();
        let entry = app
            .editor
            .language
            .completion
            .as_ref()
            .unwrap()
            .selected_entry()
            .unwrap();
        assert!(commits(entry, '('));
        assert!(entry.item.command.is_some());
    }
    state.update(|app| assert!(accept(app, None)));
    assert_eq!(
        state
            .get()
            .workspace
            .active_editor()
            .unwrap()
            .text_snapshot()
            .as_str(),
        "loog_hello(x)\n// imported"
    );
    assert!(state.get().editor.language.snippet.is_some());
    let limit = Instant::now() + Duration::from_secs(60);
    loop {
        queue.run_all();
        if runtime
            .extensions()
            .unwrap()
            .service()
            .package("example.tools")
            .unwrap()
            .logs
            .iter()
            .any(|(_, text)| text.contains("provider command example.tools.complete accepted [42]"))
        {
            break;
        }
        assert!(
            Instant::now() < limit,
            "the accepted-item command did not reach its origin"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    runtime.clear_extensions();
}

#[test]
fn background_words_reject_closed_or_changed_requests() {
    use crate::app::{
        runtime::AppRuntime,
        test_support::{UiTasks, live},
    };
    use std::time::Instant;
    for change in 0..3 {
        let mut app = AppState::new();
        app.workspace
            .open_path("words.txt".into(), "alphabet alphanumeric\nal".into());
        app.workspace.active_editor_mut().unwrap().set_cursor(24);
        let queue = UiTasks::default();
        let runtime = Arc::new(AppRuntime::default());
        runtime.set_application(queue.application());
        let state = live(app).with_runtime(&runtime);
        let snapshot = state
            .get()
            .workspace
            .active_editor()
            .unwrap()
            .text_snapshot();
        let owners = Arc::strong_count(&snapshot);
        state.update(|app| schedule_words(&state, app));
        assert_eq!(
            Arc::strong_count(&snapshot),
            owners,
            "debouncing retains only the bounded window"
        );
        let limit = Instant::now() + Duration::from_secs(5);
        while queue.pending_ids().is_empty() {
            assert!(Instant::now() < limit);
            std::thread::yield_now();
        }
        if change == 1 {
            state.update(|app| {
                app.workspace
                    .active_editor_mut()
                    .unwrap()
                    .replace_selection("x", EditKind::Typing)
                    .unwrap();
            });
        } else if change == 2 {
            state.update(|app| {
                app.preferences
                    .values_mut()
                    .language_features
                    .completion
                    .words_fallback = false;
                request(&state, app, true, None);
            });
        } else {
            state.update(close);
        }
        queue.run_all();
        assert!(state.get().editor.language.completion.is_none());
    }
}

#[test]
fn local_list_reuses_candidates_without_retaining_source() {
    let mut app = AppState::new();
    app.workspace
        .open_path("words.txt".into(), "alphabet alphanumeric\nal".into());
    app.workspace.active_editor_mut().unwrap().set_cursor(24);
    words(&mut app);
    assert!(
        app.editor
            .language
            .completion
            .as_ref()
            .unwrap()
            .requested
            .is_empty()
    );
    app.workspace
        .active_editor_mut()
        .unwrap()
        .replace_selection("p", EditKind::Typing)
        .unwrap();
    let t = target(&app, app.workspace.active_pane()).unwrap();
    assert!(follow(&mut app, &t));
    assert_eq!(
        app.editor.language.completion.as_ref().unwrap().shown.len(),
        2
    );
    assert!(accept(&mut app, None));
    assert!(
        app.workspace
            .active_editor()
            .unwrap()
            .text()
            .ends_with("alphabet")
    );
}

#[test]
fn local_words_are_bounded_unicode_safe_and_cancellable() {
    let text = format!("distantword {}\nnearbyword ne", "变量 ".repeat(100_000));
    let words = collect_words(&text, text.len(), &|| false).unwrap();
    assert!(words.contains("nearbyword"));
    assert!(!words.contains("distantword"));
    assert!(!words.contains("ne"));
    assert!(collect_words(&text, text.len(), &|| true).is_none());
    assert!(local_start(&"x".repeat(1024 * 1024), 1024 * 1024).is_none());
}

#[test]
fn words_are_identifiers_without_the_numbers() {
    let found: Vec<_> = words_of("let value_1 = 42 + other; 9abc").collect();
    let words: Vec<&str> = found.iter().map(|(_, w)| *w).collect();
    assert_eq!(words, ["let", "value_1", "other"]);
    assert_eq!(found[1].0, 4);
}

#[test]
fn indentation_is_the_leading_whitespace_of_the_line() {
    assert_eq!(line_indent("  \tfoo bar", 6), "  \t");
    assert_eq!(line_indent("a\n    b", 7), "    ");
    assert_eq!(line_indent("x", 0), "");
}

#[test]
fn kinds_have_badges() {
    assert_eq!(kind_badge(Some(3)), "fn");
    assert_eq!(kind_badge(Some(15)), "sn");
    assert_eq!(kind_badge(None), "");
}
