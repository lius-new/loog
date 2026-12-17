use super::*;

#[test]
fn participants_change_the_text_in_one_undoable_step_after_all_of_them_answered() {
    let mut f = Fixture::saver("chain", "a  \nb  \nkeep\n");
    let file = f.app.workspace.file_id_for_path(&f.path).unwrap();
    assert!(f.service.has_participants(&f.app, &[file]));
    let chain = f.begin_save();
    assert_eq!(
        f.text(),
        "a  \nb  \nkeep\n",
        "nothing changes before the participants answered"
    );
    f.pump_until(|f| !f.ready.is_empty());
    assert_eq!(f.ready, [(chain, true, None)]);
    assert_eq!(f.text(), "a\nb\nkeep\n");
    f.app.workspace.document_editor_mut(file).unwrap().undo();
    assert_eq!(f.text(), "a  \nb  \nkeep\n", "one undo step");
}

#[test]
fn resource_save_participants_share_temporary_snapshots_and_preserve_environment_identity() {
    use loog_workspace_api::{EnvironmentKey, Owner, ResourceRef};
    let probe = std::env::temp_dir().join("resource-save.txt");
    let mut manifest: serde_json::Value =
        serde_json::from_str(&save_manifest(&language_of(&probe))).unwrap();
    manifest["capabilities"]
        .as_array_mut()
        .unwrap()
        .push("languages".into());
    let mut prefix = manifest["contributes"]["language_service"]["providers"][0].clone();
    prefix["id"] = "example.tools.a-prefix".into();
    manifest["contributes"]["language_service"]["providers"]
        .as_array_mut()
        .unwrap()
        .push(prefix);
    let mut f = fixture_with(
        "resource-save-chain",
        "local  \n",
        0..0,
        &manifest.to_string(),
    );
    f.service.set_clock(|| 0);
    // Activate through the unchanged local ABI, then opt in to resources.
    f.begin_save();
    f.pump_until(|f| !f.ready.is_empty());
    assert!(f.ready[0].1);
    f.ready.clear();
    let local = f.text();
    let mut resources = vec![];
    let mut files = vec![];
    for environment in ["one", "two"] {
        let resource = ResourceRef::provided(
            EnvironmentKey::new("test.provider", environment).unwrap(),
            "/same/file.txt",
        )
        .unwrap();
        let file = f.app.workspace.open_prepared_text(
            crate::domain::workspace::PreparedTextFile::with_resource(
                resource.clone(),
                "file.txt".into(),
                "x  \ny \n".into(),
                crate::domain::document::DiskState::from_contents("x  \ny \n"),
            ),
            crate::domain::workspace::OpenMode::Permanent,
        );
        files.push(file);
        resources.push(resource);
    }
    assert!(!f.service.has_participants(&f.app, &files));
    let owner = Owner {
        id: "example.tools".into(),
        generation: f.service.packages["example.tools"].lifecycle.generation(),
    };
    f.service
        .bind_resource_providers(
            &owner,
            vec!["example.tools.a-prefix".into(), "example.tools.trim".into()],
        )
        .unwrap();
    assert!(f.service.has_participants(&f.app, &files));
    let (chain, effects) = f.service.begin_save(&mut f.app, vec![files[0]]);
    f.apply(effects);
    assert_eq!(
        f.app.workspace.documents[&files[0]].buffer.text(),
        "x  \ny \n"
    );
    f.pump_until(|f| !f.ready.is_empty());
    assert_eq!(f.ready, [(chain, true, None)]);
    assert_eq!(
        f.app.workspace.documents[&files[0]].buffer.text(),
        "😀 x\ny\n"
    );
    assert_eq!(
        f.app.workspace.documents[&files[0]].meta.resource,
        resources[0]
    );
    assert_eq!(
        f.app.workspace.documents[&files[1]].buffer.text(),
        "x  \ny \n"
    );
    assert_eq!(f.text(), local);
    f.app
        .workspace
        .document_editor_mut(files[0])
        .unwrap()
        .undo();
    assert_eq!(
        f.app.workspace.documents[&files[0]].buffer.text(),
        "x  \ny \n"
    );
    f.ready.clear();
    let (chain, effects) = f.service.begin_save(&mut f.app, vec![files[0]]);
    f.apply(effects);
    f.service.set_clock(|| u64::MAX);
    let effects = f.service.expire_save(chain);
    f.apply(effects);
    assert_eq!(f.ready.len(), 1);
    assert!(!f.ready[0].1);
    assert_eq!(
        f.app.workspace.documents[&files[0]].buffer.text(),
        "x  \ny \n"
    );
}

#[test]
fn a_file_with_nothing_to_change_is_ready_without_an_edit() {
    let mut f = Fixture::saver("clean", "already clean\n");
    let before = f.app.workspace.documents[&f.app.workspace.file_id_for_path(&f.path).unwrap()]
        .buffer
        .version();
    f.begin_save();
    f.pump_until(|f| !f.ready.is_empty());
    assert!(f.ready[0].1);
    let after = f.app.workspace.documents[&f.app.workspace.file_id_for_path(&f.path).unwrap()]
        .buffer
        .version();
    assert_eq!(before, after);
}

#[test]
fn a_language_without_a_participant_has_none() {
    let f = fixture_with(
        "other-lang",
        "x  ",
        0..0,
        &save_manifest("no-such-language"),
    );
    let file = f.app.workspace.file_id_for_path(&f.path).unwrap();
    assert!(!f.service.has_participants(&f.app, &[file]));
}

#[test]
fn typing_while_the_participants_work_makes_them_run_again_on_the_new_text() {
    let mut f = Fixture::saver("typing", "a  \n");
    f.begin_save();
    let id = f.app.workspace.file_id_for_path(&f.path).unwrap();
    f.app
        .workspace
        .document_editor_mut(id)
        .unwrap()
        .set_cursor(4);
    loog_editor_core::normal::insert(&mut f.app.workspace.document_editor_mut(id).unwrap(), "b  ");
    f.pump_until(|f| !f.ready.is_empty());
    assert!(f.ready[0].1, "{:?}", f.ready);
    assert_eq!(
        f.text(),
        "a\nb",
        "the person's typing is kept and also cleaned"
    );
}

#[test]
fn an_answer_after_the_deadline_discards_everything_and_releases_the_participant() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    let mut f = Fixture::saver("late", "a  \n");
    let now = Arc::new(AtomicU64::new(0));
    let clock = now.clone();
    f.service.set_clock(move || clock.load(Ordering::Relaxed));
    f.begin_save();
    now.store(60_000, Ordering::Relaxed);
    f.pump_until(|f| !f.ready.is_empty());
    assert!(!f.ready[0].1);
    assert!(
        f.ready[0].2.as_deref().unwrap().contains("too late"),
        "{:?}",
        f.ready
    );
    assert_eq!(f.text(), "a  \n", "the real document is untouched");
}

#[test]
fn a_stopped_participant_ends_the_chain_with_a_reason_and_changes_nothing() {
    let mut f = Fixture::saver("stopped", "a  \n");
    // A failed extension stays down until retried (a dormant one would simply be woken).
    f.service
        .packages
        .get_mut("example.tools")
        .unwrap()
        .lifecycle
        .fail(crate::features::extensions::lifecycle::FailureStage::Execution);
    f.begin_save();
    assert_eq!(f.ready.len(), 1);
    assert!(!f.ready[0].1);
    assert!(
        f.ready[0].2.as_deref().unwrap().contains("not running"),
        "{:?}",
        f.ready
    );
    assert_eq!(f.text(), "a  \n");
}

#[test]
fn the_timer_cuts_off_a_chain_whose_participant_never_answers() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    let mut f = Fixture::saver("timer", "a  \n");
    let now = Arc::new(AtomicU64::new(0));
    let clock = now.clone();
    f.service.set_clock(move || clock.load(Ordering::Relaxed));
    let chain = f.begin_save();
    assert!(f.service.expire_save(chain).is_empty(), "not due yet");
    now.store(10_000, Ordering::Relaxed);
    let effects = f.service.expire_save(chain);
    f.apply(effects);
    assert_eq!(
        f.ready,
        [(
            chain,
            false,
            Some("a save participant did not answer in time".into())
        )]
    );
    assert!(
        !f.submitted.is_empty(),
        "the restriction on the silent participant was lifted"
    );
    assert!(f.service.expire_save(chain).is_empty(), "a chain ends once");
}

#[test]
fn saving_runs_the_participants_before_writing_and_closing_waits_for_them() {
    use crate::app::saving;
    use crate::app::test_support::SavingUi;
    let dir = std::env::temp_dir().join(format!("loog-save-chain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("file.txt");
    std::fs::write(&path, "x  \ny  \n").unwrap();
    let mut app = AppState::new();
    let id = app.workspace.open_path(path.clone(), "x  \ny  \n".into());
    {
        // Make the document dirty so a save has something to write.
        let mut editor = app.workspace.document_editor_mut(id).unwrap();
        editor.select_to(usize::MAX, false);
        editor
            .replace_selection("x  \ny  \nz  \n", loog_editor_core::text::EditKind::Other)
            .unwrap();
    }
    let ui = SavingUi::new(app);
    let host = host::ExtensionHost::start(
        ui.state.clone(),
        ui.tasks.application(),
        // Warm the shared guest cache before timing the save and its callback.
        precompiled_cache().clone(),
        ui.runtime.trust().clone(),
        None,
    )
    .unwrap();
    host.service().set_clock(|| 0);
    host.load_package(&package_dir_with(
        "save-live",
        &save_manifest(&language_of(&path)),
    ))
    .unwrap();
    ui.runtime.install_extensions(host);

    assert!(saving::document(&ui.state, id, |_, _| {}));
    assert!(
        ui.state.get().editor.saving.pending > 0,
        "the window cannot close while participants work"
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "x  \ny  \n",
        "nothing is written yet"
    );
    ui.wait();
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(
        !written.contains("  ") && written.ends_with("z\n"),
        "{written:?}"
    );
    assert_eq!(
        ui.state.get().workspace.documents[&id].buffer.text(),
        written
    );
    assert!(!ui.state.get().workspace.is_dirty(id));

    // The way out: saving without the extensions writes the text as it is.
    ui.state.update(|app| {
        let mut editor = app.workspace.document_editor_mut(id).unwrap();
        editor.select_to(usize::MAX, false);
        editor
            .replace_selection("raw  \n", loog_editor_core::text::EditKind::Other)
            .unwrap();
    });
    assert!(saving::document_without_participants(
        &ui.state,
        id,
        |_, _| {}
    ));
    ui.wait();
    assert!(std::fs::read_to_string(&path).unwrap().contains("raw  \n"));
    ui.runtime.clear_extensions();
}

#[test]
fn a_failing_participant_keeps_the_file_from_being_written() {
    use crate::app::saving;
    use crate::app::test_support::SavingUi;
    let dir = std::env::temp_dir().join(format!("loog-save-fail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("file.txt");
    std::fs::write(&path, "old\n").unwrap();
    let mut app = AppState::new();
    let id = app.workspace.open_path(path.clone(), "old\n".into());
    {
        let mut editor = app.workspace.document_editor_mut(id).unwrap();
        editor.select_to(usize::MAX, false);
        editor
            .replace_selection("new  \n", loog_editor_core::text::EditKind::Other)
            .unwrap();
    }
    let ui = SavingUi::new(app);
    let host = host::ExtensionHost::start(
        ui.state.clone(),
        ui.tasks.application(),
        std::env::temp_dir().join(format!("loog-save-fail-cache-{}", std::process::id())),
        ui.runtime.trust().clone(),
        None,
    )
    .unwrap();
    let extension = host
        .load_package(&package_dir_with(
            "save-fail",
            &save_manifest(&language_of(&path)),
        ))
        .unwrap();
    host.service()
        .packages
        .get_mut(&extension)
        .unwrap()
        .lifecycle
        .fail(crate::features::extensions::lifecycle::FailureStage::Execution);
    ui.runtime.install_extensions(host);

    let reported = std::sync::Arc::new(std::sync::Mutex::new(None));
    let sink = reported.clone();
    assert!(saving::document(&ui.state, id, move |_, ok| *sink
        .lock()
        .unwrap() =
        Some(ok)));
    ui.wait();
    assert_eq!(*reported.lock().unwrap(), Some(false));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "old\n",
        "nothing was written"
    );
    assert!(
        ui.state.get().workspace.is_dirty(id),
        "the person's changes are still there"
    );
    ui.runtime.clear_extensions();
}
