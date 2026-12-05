use super::*;

#[test]
fn a_guest_applies_utf16_multi_file_edits_as_one_undoable_transaction_and_cannot_leave_the_workspace()
 {
    let (mut f, folder) = Fixture::ops("workspace-edit", r#"["documents.read","workspace.edit"]"#);
    let current = f.app.workspace.active_document().unwrap();
    f.app
        .workspace
        .documents
        .get_mut(&current)
        .unwrap()
        .buffer
        .reload("a😀b".into());
    let other = folder.join("other.txt");
    std::fs::write(&other, "a😀b").unwrap();
    let first = f.path.clone();
    assert_eq!(
        f.op(serde_json::json!({"op":"workspace-edit","paths":[first,other]})),
        "workspace edit accepted 1"
    );
    f.wait_for_log("operation 1 committed");
    let second = f.app.workspace.file_id_for_path(&other).unwrap();
    assert_eq!(f.text(), "a中b");
    assert_eq!(f.app.workspace.documents[&second].buffer.text(), "a中b");
    crate::app::language_ui::edit::undo_redo(&mut f.app, true)
        .unwrap()
        .unwrap();
    assert_eq!(f.text(), "a😀b");
    assert_eq!(f.app.workspace.documents[&second].buffer.text(), "a😀b");
    let outside = folder.parent().unwrap().join("outside.txt");
    std::fs::write(&outside, "a😀b").unwrap();
    assert_eq!(
        f.op(serde_json::json!({"op":"workspace-edit","paths":[outside]})),
        "workspace edit accepted 2"
    );
    f.wait_for_log("operation 2 failed");
    assert_eq!(std::fs::read_to_string(outside).unwrap(), "a😀b");
}

#[test]
fn typed_providers_cover_navigation_rename_hierarchies_lenses_and_their_origin_routing() {
    use crate::features::language_service::{
        capabilities::PositionEncoding, reply, request::Feature as F,
    };
    let language = language_of(&std::env::temp_dir().join("typed-provider.txt"));
    let kinds = [
        "references",
        "workspace-symbols",
        "document-highlights",
        "rename",
        "folding-ranges",
        "selection-ranges",
        "call-hierarchy",
        "type-hierarchy",
        "code-lens",
        "format-on-type",
        "execute-command",
        "code-actions",
    ];
    let entries = kinds.iter().enumerate().map(|(i,kind)|format!(r#"{{"id":"example.tools.p{i}","kind":"{kind}","selector":{{"languages":["{language}"]}}}},"#)).collect::<String>();
    let manifest = provider_manifest(&language)
        .replace("\"providers\": [", &format!("\"providers\": [{entries}"));
    let mut f = fixture_with("typed-provider", "hello world\nline2\n", 0..0, &manifest);
    f.service.set_clock(|| 0);
    let ask = |f: &mut Fixture, token, feature, extra, target| {
        let file = f.app.workspace.active_document().unwrap();
        let d = &f.app.workspace.documents[&file];
        let request = LanguageAsk {
            feature,
            resource: d.meta.resource.clone(),
            stamp: Stamp {
                incarnation: d.incarnation,
                version: d.buffer.version(),
            },
            start: 0,
            end: 5,
            extra,
            target,
            server: None,
            timeout: None,
        };
        let mut effects = Vec::new();
        assert_eq!(
            f.service
                .request_language(&f.app, &request, token, &mut effects),
            1,
            "{feature:?}"
        );
        f.apply(effects);
        f.pump_until(|f| f.language.iter().any(|(t, _)| *t == token));
        f.language
            .iter()
            .find(|(t, _)| *t == token)
            .unwrap()
            .1
            .clone()
            .expect("typed answer")
    };
    let references = ask(&mut f, 101, F::References, serde_json::Value::Null, None);
    assert_eq!(
        reply::locations(&references.value, PositionEncoding::Utf8).len(),
        1
    );
    let symbols = ask(
        &mut f,
        102,
        F::WorkspaceSymbol,
        serde_json::json!({"query":"needle"}),
        None,
    );
    assert_eq!(symbols.value[0]["name"], "needle");
    let highlights = ask(
        &mut f,
        103,
        F::DocumentHighlight,
        serde_json::Value::Null,
        None,
    );
    assert_eq!(highlights.value[0]["kind"], 2);
    let prepared = ask(&mut f, 104, F::PrepareRename, serde_json::Value::Null, None);
    assert_eq!(
        reply::prepare_rename(&prepared.value, PositionEncoding::Utf8)
            .unwrap()
            .placeholder
            .as_deref(),
        Some("hello")
    );
    let folds = ask(&mut f, 105, F::FoldingRange, serde_json::Value::Null, None);
    assert_eq!(reply::folding_ranges(&folds.value).len(), 1);
    let selections = ask(
        &mut f,
        106,
        F::SelectionRange,
        serde_json::Value::Null,
        None,
    );
    assert!(selections.value[0]["parent"].is_object());
    let calls = ask(
        &mut f,
        107,
        F::PrepareCallHierarchy,
        serde_json::Value::Null,
        None,
    );
    assert_eq!(calls.value[0]["data"], "owned-data");
    let incoming = ask(
        &mut f,
        108,
        F::IncomingCalls,
        calls.value[0].clone(),
        Some(calls.source),
    );
    assert_eq!(
        reply::calls(&incoming.value, "from", PositionEncoding::Utf8).len(),
        1
    );
    let types = ask(
        &mut f,
        109,
        F::PrepareTypeHierarchy,
        serde_json::Value::Null,
        None,
    );
    let supers = ask(
        &mut f,
        110,
        F::Supertypes,
        types.value[0].clone(),
        Some(types.source),
    );
    assert_eq!(
        reply::hierarchy_items(&supers.value, PositionEncoding::Utf8).len(),
        1
    );
    let lenses = ask(&mut f, 111, F::CodeLens, serde_json::Value::Null, None);
    assert_eq!(lenses.value[0]["data"], "lens-data");
    let lens = ask(
        &mut f,
        112,
        F::CodeLensResolve,
        lenses.value[0].clone(),
        Some(lenses.source),
    );
    assert_eq!(lens.value["command"]["command"], "run");
    let command = ask(
        &mut f,
        113,
        F::ExecuteCommand,
        serde_json::json!({"command":"run","arguments":[7]}),
        Some(lenses.source),
    );
    assert!(command.value.is_null());
    let actions = ask(&mut f, 114, F::CodeAction, serde_json::Value::Null, None);
    let action = ask(
        &mut f,
        115,
        F::CodeActionResolve,
        serde_json::json!({"data":"owned"}),
        Some(actions.source),
    );
    assert_eq!(action.value["command"]["command"], "run");
    assert!(action.value.get("disabled").is_none());
    let renamed = ask(
        &mut f,
        116,
        F::Rename,
        serde_json::json!({"newName":"中文"}),
        Some(prepared.source),
    );
    let edit = reply::workspace_edit(&renamed.value, PositionEncoding::Utf8).unwrap();
    let request = crate::app::language_ui::edit::Request {
        title: "Rename".into(),
        edit,
        stamps: crate::app::language_ui::edit::stamps(&f.app),
        rect: Default::default(),
        reply: None,
    };
    crate::app::language_ui::edit::apply_now(&mut f.app, &request, HashMap::new()).unwrap();
    assert_eq!(f.text(), "中文 world\nline2\n");
    f.app.workspace.active_editor_mut().unwrap().undo();
    assert_eq!(f.text(), "hello world\nline2\n");
}

#[test]
fn a_guest_creates_updates_and_removes_its_own_colored_widget_and_receives_events() {
    use crate::features::extensions::ui::Payload;
    let (mut f, _) = Fixture::ops("widgets", r#"["documents.read", "workspace.edit"]"#);
    assert_eq!(
        f.op(serde_json::json!({"op":"ui-create", "text":"Starting", "color":0x334455})),
        "ui created 1"
    );
    f.pump_until(|f| !f.app.extension_widgets.roots().is_empty());
    let root = f.app.extension_widgets.roots()[0].clone();
    assert_eq!(root.properties.background, Some(0x334455));
    let effects = f
        .service
        .ui_event(&f.app, root.origin.clone(), Payload::Click);
    f.apply(effects);
    f.wait_for_log("Click");
    assert_eq!(
        f.op(serde_json::json!({"op":"ui-update", "text":"Ready", "color":0x228844})),
        "ui updated"
    );
    f.pump_until(|f| {
        f.app.extension_widgets.roots()[0]
            .properties
            .text
            .as_deref()
            == Some("Ready")
    });
    assert_eq!(
        f.app.extension_widgets.roots()[0].properties.background,
        Some(0x228844)
    );
    assert_eq!(f.op(serde_json::json!({"op":"ui-remove"})), "ui removed");
    f.pump_until(|f| f.app.extension_widgets.roots().is_empty());
    assert!(
        f.service
            .ui_event(&f.app, root.origin.clone(), Payload::Click)
            .is_empty()
    );
    assert_eq!(f.op(serde_json::json!({"op":"ui-create"})), "ui created 2");
    f.pump_until(|f| !f.app.extension_widgets.roots().is_empty());
    let effects = f.service.set_setting_sources(
        serde_json::json!({"example.tools.spec": serde_json::json!({"op":"ui-trap"}).to_string()}),
        None,
        false,
    );
    f.apply(effects);
    f.run("example.tools.op");
    f.pump_until(|f| {
        f.service
            .package("example.tools")
            .unwrap()
            .lifecycle
            .state()
            == State::Failed
    });
    assert!(
        f.app.extension_widgets.roots().is_empty(),
        "a failed owner cannot leave widgets behind"
    );
}

#[test]
fn disk_watch_events_reach_the_guest_and_unwatch_releases_the_subscription() {
    let (mut f, folder) = Fixture::ops(
        "watch-files",
        r#"["documents.read", "workspace.edit", "workspace.files.read"]"#,
    );
    assert_eq!(
        f.op(serde_json::json!({"op":"watch", "pattern":"**/*.txt"})),
        "watch started 1"
    );
    f.wait_for_log("watch ready 1");
    std::fs::write(folder.join("watched.txt"), "hello").unwrap();
    f.wait_for_log("files changed 1");
    assert!(
        f.service
            .package("example.tools")
            .unwrap()
            .logs
            .iter()
            .any(|(_, text)| text.contains("watched.txt"))
    );
    assert_eq!(f.op(serde_json::json!({"op":"unwatch"})), "watch stopped");
    f.pump_until(|f| f.service.watches.is_empty());
    assert!(f.service.watches.is_empty());
}

#[test]
fn files_are_created_renamed_and_deleted_in_order_and_the_guest_hears_the_outcome() {
    let (mut f, dir) = Fixture::ops("fileops-ok", WRITER);
    f.file_ops(serde_json::json!([
        { "kind": "create", "path": "made.txt", "text": "hello" },
        { "kind": "rename", "source": "notes.txt", "target": "docs/notes.txt" },
        { "kind": "delete", "path": "blob.bin" },
    ]));
    f.pump_until(|f| f.log_lines().iter().any(|l| l.contains("committed as")));
    assert_eq!(
        std::fs::read_to_string(dir.join("made.txt")).unwrap(),
        "hello"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("docs/notes.txt")).unwrap(),
        "0123456789"
    );
    assert!(!dir.join("notes.txt").exists() && !dir.join("blob.bin").exists());
    assert_eq!(f.changed.len(), 3, "{:?}", f.changed);
    assert!(
        f.changed[0].starts_with("Created")
            && f.changed[1].starts_with("Renamed")
            && f.changed[2].starts_with("Deleted")
    );
}

#[test]
fn a_failing_step_undoes_the_earlier_ones_and_says_so() {
    let (mut f, dir) = Fixture::ops("fileops-undo", WRITER);
    f.file_ops(serde_json::json!([
        { "kind": "create", "path": "made.txt", "text": "hello" },
        { "kind": "rename", "source": "does-not-exist.txt", "target": "x.txt" },
    ]));
    f.pump_until(|f| f.log_lines().iter().any(|l| l.contains("failed")));
    assert!(!dir.join("made.txt").exists(), "the first step was undone");
    assert!(dir.join("notes.txt").exists());
    let logs = f.log_lines();
    assert!(
        logs.iter()
            .any(|l| l.contains("everything before it was undone")),
        "{logs:?}"
    );
    assert!(f.changed.is_empty());
}

#[test]
fn open_documents_follow_a_rename_and_close_with_a_delete() {
    let (mut f, dir) = Fixture::ops("fileops-docs", WRITER);
    let notes = dir.join("notes.txt");
    let src = dir.join("src/lib.rs");
    f.app
        .workspace
        .open_path(notes.clone(), "0123456789".into());
    f.app
        .workspace
        .open_path(src.clone(), "fn main() {}\n".into());
    f.file_ops(serde_json::json!([
        { "kind": "rename", "source": "notes.txt", "target": "renamed.txt" },
        { "kind": "delete", "path": "src/lib.rs" },
    ]));
    f.pump_until(|f| f.log_lines().iter().any(|l| l.contains("committed as")));
    assert!(
        f.app
            .workspace
            .file_id_for_path(&dir.join("renamed.txt"))
            .is_some(),
        "the open document moved"
    );
    assert!(f.app.workspace.file_id_for_path(&notes).is_none());
    assert!(
        f.app.workspace.file_id_for_path(&src).is_none(),
        "the deleted file's document closed"
    );
}

#[test]
fn a_file_with_unsaved_changes_is_never_touched() {
    let (mut f, dir) = Fixture::ops("fileops-dirty", WRITER);
    let notes = dir.join("notes.txt");
    let id = f
        .app
        .workspace
        .open_path(notes.clone(), "0123456789".into());
    f.app
        .workspace
        .document_editor_mut(id)
        .unwrap()
        .set_cursor(0);
    loog_editor_core::normal::insert(
        &mut f.app.workspace.document_editor_mut(id).unwrap(),
        "typed ",
    );
    f.file_ops(serde_json::json!([{ "kind": "delete", "path": "notes.txt" }]));
    f.pump_until(|f| f.log_lines().iter().any(|l| l.contains("failed")));
    assert!(
        f.log_lines()
            .iter()
            .any(|l| l.contains("has unsaved changes")),
        "{:?}",
        f.log_lines()
    );
    assert!(notes.exists());
    assert!(f.app.workspace.file_id_for_path(&notes).is_some());
}

#[test]
fn paths_outside_the_folder_protected_names_and_a_missing_grant_are_refused() {
    let (mut f, dir) = Fixture::ops("fileops-refuse", WRITER);
    for path in [
        "../outside.txt",
        "/abs.txt",
        ".git/config",
        "sub/.loog-edit-1/x",
    ] {
        let before = f.log_lines().len();
        f.file_ops(serde_json::json!([{ "kind": "create", "path": path }]));
        f.pump_until(|f| f.log_lines().len() > before + 1);
        assert!(
            f.log_lines()
                .iter()
                .any(|l| l.contains("inside the folder") || l.contains("cannot be changed")),
            "{path}: {:?}",
            f.log_lines()
        );
    }
    assert!(!dir.join("..").join("outside.txt").exists());

    let (mut g, _) = Fixture::ops(
        "fileops-ungranted",
        r#"["documents.read", "workspace.edit"]"#,
    );
    g.op(serde_json::json!({ "op": "fileops", "ops": [{ "kind": "create", "path": "a.txt" }] }));
    g.pump_until(|g| g.log_lines().iter().any(|l| l.contains("failed")));
    assert!(
        g.log_lines()
            .iter()
            .any(|l| l.contains("not declared") || l.contains("not been granted")),
        "{:?}",
        g.log_lines()
    );
}

#[test]
fn a_note_left_by_an_interrupted_operation_is_reported_when_the_folder_opens() {
    let (mut f, dir) = Fixture::ops("fileops-note", WRITER);
    let note = dir.join(format!(
        "{}1-1.txt",
        crate::infrastructure::extensions::fileops::NOTE_PREFIX
    ));
    std::fs::write(&note, "rename a -> b").unwrap();
    // The folder was added to the app before the service first looked at the roots.
    let effects = f.service.observe(&f.app);
    let messages = f.apply(effects);
    assert!(
        messages.iter().any(|m| m.contains("did not finish")),
        "{messages:?}"
    );
    // Reported once, not at every update.
    let again = f.service.observe(&f.app);
    assert!(f.apply(again).iter().all(|m| !m.contains("did not finish")));
}
