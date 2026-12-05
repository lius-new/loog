//! The real-provider open, save, conflict and disconnect acceptance, with its save participants.

use super::*;

#[test]
#[ignore = "requires LOOG_REMOTE_PACKAGE and LOOG_REMOTE_PROFILE for a disposable workspace"]
pub(super) fn native_resource_editor_real_provider_open_save_conflict_and_disconnect() {
    let package = PathBuf::from(std::env::var("LOOG_REMOTE_PACKAGE").unwrap());
    let profile: serde_json::Value =
        serde_json::from_str(&std::env::var("LOOG_REMOTE_PROFILE").unwrap()).unwrap();
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(package.join("manifest.json")).unwrap()).unwrap();
    let id = manifest["id"].as_str().unwrap();
    let cache = std::env::temp_dir().join(format!("loog-native-resource-{}", std::process::id()));
    let ui = SavingUi::new(AppState::new());
    ui.runtime.trust().attach(cache.join("trust.json"));
    let host = ExtensionHost::start(
        ui.state.clone(),
        ui.tasks.application(),
        cache.join("compiled"),
        ui.runtime.trust().clone(),
        None,
    )
    .unwrap();
    host.inner
        .service
        .lock()
        .unwrap()
        .set_storage_dir(cache.join("storage"));
    host.load_package(&package).unwrap();
    ui.runtime.install_extensions(host);
    let host = ui.runtime.extensions().unwrap();
    host.run_command(&ui.state, &format!("{id}.connect"));
    wait(&ui, |app| {
        origin(&app.extension_widgets.roots(), "connect").is_some()
    });
    for field in ["target", "root", "config"] {
        event(
            &ui,
            &host,
            field,
            Payload::Input(profile[field].as_str().unwrap_or("").into()),
        );
    }
    event(
        &ui,
        &host,
        "port",
        Payload::Input(profile["port"].as_u64().unwrap_or(22).to_string()),
    );
    event(&ui, &host, "connect", Payload::Click);
    wait(&ui, |app| !app.explorer.resources.roots.is_empty());
    let root = ui.state.get().explorer.resources.roots[0]
        .descriptor
        .clone();
    let scope = root.scope;
    native_terminal(&ui, &host, &root);
    resource_process::run(&ui, &host, &root);
    resource_options::run(&ui, &host, &root);
    resource_project::run(&ui, &host, &root);
    resource_image::run(&ui, &host, &root);
    resource_markdown::run(&ui, &host, &root);
    resource_search::run(&ui, &host, &root);
    if let Ok(package) = std::env::var("LOOG_REMOTE_LANGUAGE_PACKAGE") {
        native_language(&ui, &host, &root, Path::new(&package));
    }
    if let Ok(package) = std::env::var("LOOG_REMOTE_NODE_PACKAGE") {
        node_language::run(&ui, &host, &root, Path::new(&package));
    }
    phase(|| {
        let name = format!("native-acceptance-{}.txt", std::process::id());
        let path = ProviderPath::new(name.clone()).unwrap();
        let format = crate::domain::encoding::TextFormat::new(
            crate::domain::encoding::Charset::Utf16Le,
            true,
        );
        let original = "中文\r\noriginal";
        request(
            &ui,
            &host,
            scope,
            Operation::Write {
                path: path.clone(),
                bytes: crate::features::encoding::encode(original, format).unwrap(),
                expected_revision: None,
            },
        );
        let loog_workspace_api::ResourceRef::Provided {
            path: root_path, ..
        } = root.resource
        else {
            panic!("provided root")
        };
        if !ui
            .state
            .get()
            .explorer
            .resources
            .root(scope)
            .unwrap()
            .directories
            .get(&root_path)
            .is_some_and(|directory| directory.expanded)
        {
            crate::app::resources::directory(&ui.state, scope, root_path.clone(), false);
        }
        wait(&ui, |app| {
            app.explorer
                .resources
                .root(scope)
                .unwrap()
                .directories
                .get(&root_path)
                .is_some_and(|dir| dir.loaded && dir.entries.iter().any(|entry| entry.name == name))
        });
        let file: FileInfo = ui
            .state
            .get()
            .explorer
            .resources
            .root(scope)
            .unwrap()
            .directories[&root_path]
            .entries
            .iter()
            .find(|entry| entry.name == name)
            .unwrap()
            .clone();
        crate::app::resources::open(&ui.state, scope, file.clone());
        wait(&ui, |app| app.workspace.active_document().is_some());
        let document = ui.state.get().workspace.active_document().unwrap();
        assert_eq!(
            ui.state.get().workspace.documents[&document].buffer.text(),
            original
        );
        assert_eq!(
            ui.state.get().workspace.documents[&document].format(),
            format
        );
        native_save_participants(&ui, &host, scope, document, &file.path, format);
        let large = "中文\r\n".repeat(70_000);
        ui.state.update(|app| {
            let len = app.workspace.documents[&document].buffer.len();
            app.workspace
                .document_editor_mut(document)
                .unwrap()
                .replace(0..len, &large, loog_editor_core::text::EditKind::Other)
                .unwrap();
        });
        assert!(crate::app::saving::document(
            &ui.state,
            document,
            |_, ok| assert!(ok)
        ));
        ui.state.update(|app| {
            let len = app.workspace.documents[&document].buffer.len();
            app.workspace
                .document_editor_mut(document)
                .unwrap()
                .replace(len..len, "later", loog_editor_core::text::EditKind::Other)
                .unwrap();
        });
        wait(&ui, |app| app.editor.saving.pending == 0);
        assert!(ui.state.get().workspace.is_dirty(document));
        assert_eq!(
            read(&ui, &host, scope, &file.path),
            crate::features::encoding::encode(&large, format).unwrap()
        );
        crate::app::saving::document(&ui.state, document, |_, ok| assert!(ok));
        wait(&ui, |app| app.editor.saving.pending == 0);
        assert!(!ui.state.get().workspace.is_dirty(document));
        request(
            &ui,
            &host,
            scope,
            Operation::Write {
                path: file.path.clone(),
                bytes: b"external".to_vec(),
                expected_revision: None,
            },
        );
        ui.state.update(|app| {
            app.workspace
                .document_editor_mut(document)
                .unwrap()
                .replace(0..0, "mine", loog_editor_core::text::EditKind::Other)
                .unwrap();
        });
        crate::app::saving::document(&ui.state, document, |_, ok| assert!(!ok));
        wait(&ui, |app| app.editor.saving.pending == 0);
        assert!(ui.state.get().workspace.documents[&document].disk_conflict);
        assert!(ui.state.get().workspace.is_dirty(document));
        assert_eq!(read(&ui, &host, scope, &file.path), b"external");
        crate::app::resources::resolve(
            &ui.state,
            document,
            crate::domain::workspace::ResourceResolution::KeepEditor,
        );
        wait(&ui, |app| !app.workspace.documents[&document].disk_conflict);
        crate::app::saving::document(&ui.state, document, |_, ok| assert!(ok));
        wait(&ui, |app| app.editor.saving.pending == 0);
        assert!(!ui.state.get().workspace.is_dirty(document));
        request(
            &ui,
            &host,
            scope,
            Operation::Remove {
                path: file.path,
                recursive: false,
            },
        );
        use crate::features::resource_tree::{EditKind, Target};
        use loog_workspace_api::FileKind;
        let root_target = Target {
            scope,
            path: root_path.clone(),
            parent: None,
            name: "root".into(),
            kind: FileKind::Directory,
        };
        let folder_name = format!("native-folder-{}", std::process::id());
        edit_resource(&ui, root_target.clone(), EditKind::NewFolder, &folder_name);
        let folder_path = child_path(&ui, &host, scope, root_path.clone(), &folder_name);
        let folder_target = Target {
            scope,
            path: folder_path.clone(),
            parent: Some(root_path.clone()),
            name: folder_name.clone(),
            kind: FileKind::Directory,
        };
        edit_resource(&ui, folder_target.clone(), EditKind::NewFile, "child.txt");
        wait(&ui, |app| {
            app.workspace
                .active_document()
                .is_some_and(|active| active != document)
        });
        let child = ui.state.get().workspace.active_document().unwrap();
        ui.state.update(|app| {
            app.workspace
                .document_editor_mut(child)
                .unwrap()
                .replace(
                    0..0,
                    "keep edits through directory rename",
                    loog_editor_core::text::EditKind::Other,
                )
                .unwrap();
        });
        let moved_name = format!("{folder_name}-moved");
        edit_resource(&ui, folder_target, EditKind::Rename, &moved_name);
        let moved_folder = child_path(&ui, &host, scope, root_path.clone(), &moved_name);
        let moved_child = child_path(&ui, &host, scope, moved_folder.clone(), "child.txt");
        wait(&ui, |app| !app.workspace.documents[&child].disk_conflict);
        assert_eq!(
            ui.state.get().workspace.documents[&child].buffer.text(),
            "keep edits through directory rename"
        );
        assert!(ui.state.get().workspace.is_dirty(child));
        assert!(
            matches!(&ui.state.get().workspace.documents[&child].meta.resource, loog_workspace_api::ResourceRef::Provided { path, .. } if path == &moved_child)
        );
        crate::app::saving::document(&ui.state, child, |_, ok| assert!(ok));
        wait(&ui, |app| app.editor.saving.pending == 0);
        assert_eq!(
            read(&ui, &host, scope, &moved_child),
            b"keep edits through directory rename"
        );
        ui.state.update(|app| {
            let len = app.workspace.documents[&child].buffer.len();
            app.workspace
                .document_editor_mut(child)
                .unwrap()
                .replace(
                    len..len,
                    " and cold restore",
                    loog_editor_core::text::EditKind::Other,
                )
                .unwrap();
        });
        wait(&ui, |app| app.explorer.resources.bookmarks.len() == 1);
        let child_resource = ui.state.get().workspace.documents[&child]
            .meta
            .resource
            .clone();
        let original_resource = ui.state.get().workspace.documents[&document]
            .meta
            .resource
            .clone();
        let session = crate::app::workspace_session::WorkspaceSession {
            resource_roots: ui.state.get().explorer.resources.bookmarks.clone(),
            editor_layout: crate::app::workspace_session::saved_editor_layout(
                &ui.state.get().workspace,
            ),
            ..Default::default()
        };
        let wire = serde_json::to_vec(&session).unwrap();
        ui.runtime.clear_extensions();
        drop(host);
        wait(&ui, |app| app.explorer.resources.roots.is_empty());
        assert_eq!(ui.state.get().explorer.resources.bookmarks.len(), 1);
        let session: crate::app::workspace_session::WorkspaceSession =
            serde_json::from_slice(&wire).unwrap();
        let mut restored = AppState::new();
        restored.explorer.resources.bookmarks = session.resource_roots;
        crate::app::workspace_commands::hydrate_editor_layout(&mut restored, session.editor_layout);
        let ui = SavingUi::new(restored);
        ui.runtime.trust().attach(cache.join("trust.json"));
        let child = *ui
            .state
            .get()
            .workspace
            .documents
            .iter()
            .find(|(_, doc)| doc.meta.resource == child_resource)
            .unwrap()
            .0;
        let document = *ui
            .state
            .get()
            .workspace
            .documents
            .iter()
            .find(|(_, doc)| doc.meta.resource == original_resource)
            .unwrap()
            .0;
        assert!(
            ui.state.get().workspace.documents[&child]
                .provider
                .is_none()
        );
        assert!(ui.state.get().workspace.is_dirty(child));
        let host = ExtensionHost::start(
            ui.state.clone(),
            ui.tasks.application(),
            cache.join("compiled"),
            ui.runtime.trust().clone(),
            None,
        )
        .unwrap();
        host.inner
            .service
            .lock()
            .unwrap()
            .set_storage_dir(cache.join("storage"));
        host.load_package(&package).unwrap();
        ui.runtime.install_extensions(host);
        let host = ui.runtime.extensions().unwrap();
        host.restore_resources();
        wait(&ui, |app| {
            !app.explorer.resources.roots.is_empty()
                && app.workspace.documents[&child].provider.is_some()
                && !app.workspace.documents[&child].disk_conflict
        });
        let scope = ui.state.get().explorer.resources.roots[0].descriptor.scope;
        assert_eq!(
            ui.state.get().workspace.documents[&child].buffer.text(),
            "keep edits through directory rename and cold restore"
        );
        assert!(ui.state.get().workspace.is_dirty(child));
        crate::app::saving::document(&ui.state, child, |_, ok| assert!(ok));
        wait(&ui, |app| app.editor.saving.pending == 0);
        assert_eq!(
            read(&ui, &host, scope, &moved_child),
            b"keep edits through directory rename and cold restore"
        );
        wait(&ui, |app| {
            app.explorer
                .resources
                .root(scope)
                .unwrap()
                .watch
                .handle
                .is_some()
        });
        request(
            &ui,
            &host,
            scope,
            Operation::Write {
                path: moved_child.clone(),
                bytes: b"watch changed the clean file".to_vec(),
                expected_revision: None,
            },
        );
        wait(&ui, |app| {
            app.workspace.documents[&child].buffer.text() == "watch changed the clean file"
                && !app.workspace.documents[&child].disk_conflict
        });
        ui.state.update(|app| {
            app.workspace
                .document_editor_mut(child)
                .unwrap()
                .replace(0..0, "unsaved ", loog_editor_core::text::EditKind::Other)
                .unwrap();
        });
        let Answer::Written { revision } = request(
            &ui,
            &host,
            scope,
            Operation::Write {
                path: moved_child.clone(),
                bytes: b"another external change".to_vec(),
                expected_revision: None,
            },
        ) else {
            panic!("write response")
        };
        wait(&ui, |app| {
            let doc = &app.workspace.documents[&child];
            doc.disk_conflict
                && doc
                    .provider
                    .as_ref()
                    .is_some_and(|(_, current)| *current == revision)
        });
        assert_eq!(
            ui.state.get().workspace.documents[&child].buffer.text(),
            "unsaved watch changed the clean file"
        );
        crate::app::resources::resolve(
            &ui.state,
            child,
            crate::domain::workspace::ResourceResolution::KeepEditor,
        );
        wait(&ui, |app| !app.workspace.documents[&child].disk_conflict);
        crate::app::saving::document(&ui.state, child, |_, ok| assert!(ok));
        wait(&ui, |app| app.editor.saving.pending == 0);
        crate::app::resources::directory(&ui.state, scope, root_path.clone(), false);
        let listed = |app: &AppState, name: &str| {
            app.explorer
                .resources
                .root(scope)
                .unwrap()
                .directories
                .get(&root_path)
                .is_some_and(|directory| directory.entries.iter().any(|entry| entry.name == name))
        };
        wait(&ui, |app| listed(app, &moved_name));
        let watched_path = child_path(&ui, &host, scope, root_path.clone(), "watch-created.txt");
        request(
            &ui,
            &host,
            scope,
            Operation::CreateFile {
                path: watched_path.clone(),
            },
        );
        wait(&ui, |app| listed(app, "watch-created.txt"));
        request(
            &ui,
            &host,
            scope,
            Operation::Remove {
                path: watched_path,
                recursive: false,
            },
        );
        wait(&ui, |app| !listed(app, "watch-created.txt"));
        edit_resource(
            &ui,
            Target {
                scope,
                path: moved_child,
                parent: Some(moved_folder.clone()),
                name: "child.txt".into(),
                kind: FileKind::File,
            },
            EditKind::Delete,
            "child.txt",
        );
        assert!(ui.state.get().workspace.documents[&child].missing_on_disk);
        assert_eq!(
            ui.state.get().workspace.documents[&child].buffer.text(),
            "unsaved watch changed the clean file"
        );
        edit_resource(
            &ui,
            Target {
                scope,
                path: moved_folder,
                parent: Some(root_path),
                name: moved_name.clone(),
                kind: FileKind::Directory,
            },
            EditKind::Delete,
            &moved_name,
        );
        host.run_command(&ui.state, &format!("{id}.disconnect"));
        wait(&ui, |app| {
            app.explorer.resources.roots.is_empty() && app.explorer.resources.bookmarks.is_empty()
        });
        assert!(host.inner.resource_callbacks.lock().unwrap().is_empty());
        assert!(ui.state.get().workspace.documents.contains_key(&document));
        println!(
            "PASS: native provider UI, terminal Unicode/resize/exit/trust revocation, directory, UTF-16 open, 560KB save, later edits, conflict resolution, create, directory rename, cold restore, live file/directory monitoring, external conflict preserving edits, delete and explicit disconnect"
        );
    });
}

pub(super) fn native_save_participants(
    ui: &SavingUi,
    host: &ExtensionHost,
    scope: ScopeId,
    file: crate::domain::identity::FileId,
    path: &ProviderPath,
    format: crate::domain::encoding::TextFormat,
) {
    println!("CHECK: snapshot save participants commit before resource persistence (WASM fixture)");
    let language = ui.state.get().workspace.documents[&file]
        .meta
        .lang
        .name()
        .to_owned();
    let manifest = serde_json::json!({"schema":1,"id":"example.tools","version":"0.1.0",
    "api":"loog:extension@0.1.0","component":"extension.wasm",
    "activation":[{"kind":"event","name":"resource.documents"}],
    "capabilities":["documents.read","workspace.edit","languages","events"],
    "contributes":{"language_service":{"providers":[
        {"id":"example.tools.a-prefix","kind":"save-participant","selector":{"languages":[language]}},
        {"id":"example.tools.trim","kind":"save-participant","selector":{"languages":[language]}}
    ]}}});
    let package = crate::app::extensions::tests::package_dir_with(
        "resource-save-native",
        &manifest.to_string(),
    );
    host.load_package(&package).unwrap();
    host.observe(&ui.state.get());
    wait(ui, |_| {
        host.inner.service.lock().unwrap().packages["example.tools"]
            .lifecycle
            .state()
            == super::super::super::State::Active
    });
    {
        let mut service = host.inner.service.lock().unwrap();
        let owner = loog_workspace_api::Owner {
            id: "example.tools".into(),
            generation: service.packages["example.tools"].lifecycle.generation(),
        };
        service
            .bind_resource_providers(
                &owner,
                vec!["example.tools.a-prefix".into(), "example.tools.trim".into()],
            )
            .unwrap();
    }
    let before = "中文  \r\noriginal  ";
    ui.state.update(|app| {
        let length = app.workspace.documents[&file].buffer.len();
        app.workspace
            .document_editor_mut(file)
            .unwrap()
            .replace(0..length, before, loog_editor_core::text::EditKind::Other)
            .unwrap();
    });
    let saved = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let done = saved.clone();
    assert!(crate::app::saving::document(
        &ui.state,
        file,
        move |_, ok| {
            assert!(ok);
            done.store(true, std::sync::atomic::Ordering::Release);
        }
    ));
    wait(ui, |_| saved.load(std::sync::atomic::Ordering::Acquire));
    let expected = "😀 中文\r\noriginal";
    assert_eq!(
        ui.state.get().workspace.documents[&file].buffer.text(),
        expected
    );
    assert_eq!(
        read(ui, host, scope, path),
        crate::features::encoding::encode(expected, format).unwrap()
    );
    ui.state.update(|app| {
        app.workspace.document_editor_mut(file).unwrap().undo();
        assert_eq!(app.workspace.documents[&file].buffer.text(), before);
    });
    let effects = host.inner.service.lock().unwrap().stop("example.tools");
    ui.state.update(|app| host.inner.apply(app, effects));
}
