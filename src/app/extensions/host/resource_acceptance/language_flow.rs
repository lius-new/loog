//! The native language acceptance.

use super::*;

pub(super) fn native_language(
    ui: &SavingUi,
    host: &ExtensionHost,
    root: &loog_workspace_api::PresentedRoot,
    package: &Path,
) {
    let program = std::env::var("LOOG_REMOTE_LANGUAGE_PROGRAM").unwrap();
    let managed = program == "@bundled";
    let loog_workspace_api::ResourceRef::Provided {
        path: root_path,
        environment,
    } = &root.resource
    else {
        panic!("root")
    };
    let project = child_path(
        ui,
        host,
        root.scope,
        root_path.clone(),
        &format!("native-language-project-{}", std::process::id()),
    );
    request(
        ui,
        host,
        root.scope,
        Operation::CreateDirectory {
            path: project.clone(),
        },
    );
    let source = child_path(ui, host, root.scope, project.clone(), "src-中文");
    request(
        ui,
        host,
        root.scope,
        Operation::CreateDirectory {
            path: source.clone(),
        },
    );
    let path = child_path(ui, host, root.scope, source.clone(), "main.rs");
    let marker = child_path(ui, host, root.scope, project.clone(), "rust-project.json");
    request(ui, host, root.scope, Operation::Write {
        path: marker.clone(),
        bytes: serde_json::json!({"crates":[{"root_module":path.as_str(),"edition":"2021","deps":[],"cfg":[],"env":{}}]}).to_string().into_bytes(),
        expected_revision: None,
    });
    let good = "// 中文😀\nmod helper;\n/// Remote completion documentation 中文.\nfn value() -> i32 { 7 }\nfn main() { let result = value(); let other = helper::remote_target(); }\n";
    let helper = child_path(ui, host, root.scope, source.clone(), "helper.rs");
    let helper_text = "// 中文😀\npub fn remote_target() -> i32 { 9 }\n";
    request(
        ui,
        host,
        root.scope,
        Operation::Write {
            path: helper.clone(),
            bytes: helper_text.as_bytes().to_vec(),
            expected_revision: None,
        },
    );
    request(
        ui,
        host,
        root.scope,
        Operation::Write {
            path: path.clone(),
            bytes: good.as_bytes().to_vec(),
            expected_revision: None,
        },
    );
    ui.runtime
        .install_language_services(crate::app::language_services::LanguageServices::new());
    let id = host.load_package(package).unwrap();
    let formatter = std::env::var("LOOG_REMOTE_FORMATTER").ok();
    let mut initialization = serde_json::json!({
        "procMacro":{"enable":false},"cargo":{"buildScripts":{"enable":false}},
        "check":{"enable":false},"checkOnSave":false
    });
    if let Some(formatter) = &formatter {
        initialization["rustfmt"] =
            serde_json::json!({"overrideCommand":[formatter,"--edition","2021"]});
    }
    let config_dir = child_path(ui, host, root.scope, project.clone(), ".loog");
    request(
        ui,
        host,
        root.scope,
        Operation::CreateDirectory {
            path: config_dir.clone(),
        },
    );
    let config_file = child_path(
        ui,
        host,
        root.scope,
        config_dir.clone(),
        "extension-settings.json",
    );
    let project_settings = serde_json::json!({
        format!("{id}.initialization"): initialization.to_string()
    });
    request(
        ui,
        host,
        root.scope,
        Operation::Write {
            path: config_file.clone(),
            bytes: project_settings.to_string().into_bytes(),
            expected_revision: None,
        },
    );
    let mut settings = serde_json::json!({
        format!("{id}.environmentProgram"): program,
        format!("{id}.initialization"): "{}"
    });
    if managed {
        settings[format!("{id}.environmentCache")] = serde_json::json!(
            std::env::var("LOOG_REMOTE_TOOL_CACHE")
                .expect("managed acceptance requires an isolated target cache")
        );
    }
    let unrelated_local_project = serde_json::json!({
        format!("{id}.environmentProgram"): "/loog-acceptance-wrong-native-project-server",
        format!("{id}.initialization"): "{}"
    });
    let effects = host.inner.service.lock().unwrap().set_setting_sources(
        settings.clone(),
        Some(unrelated_local_project),
        true,
    );
    ui.state.update(|app| host.inner.apply(app, effects));
    ui.runtime
        .trust()
        .decide_resource(&root.resource, true)
        .unwrap();
    host.refresh_resource_grants();
    let Answer::Info { file: info } =
        request(ui, host, root.scope, Operation::Stat { path: path.clone() })
    else {
        panic!("file")
    };
    crate::app::resources::open(&ui.state, root.scope, info);
    let resource =
        loog_workspace_api::ResourceRef::provided(environment.clone(), path.as_str()).unwrap();
    wait(ui, |app| {
        app.workspace
            .documents
            .values()
            .any(|d| d.meta.resource == resource)
    });
    let file = ui
        .state
        .get()
        .workspace
        .documents
        .iter()
        .find(|(_, d)| d.meta.resource == resource)
        .map(|(id, _)| *id)
        .unwrap();
    host.observe(&ui.state.get());
    // Each acceptance run owns a fresh compiler cache. Cold compilation is
    // separate from the subsequent 45-second resource-operation deadlines.
    wait_for(ui, Duration::from_secs(120), |_| {
        host.inner.service.lock().unwrap().packages[&id]
            .lifecycle
            .state()
            == super::super::super::State::Active
    });
    ui.state.update(|app| {
        let length = app.workspace.documents[&file].buffer.len();
        app.workspace
            .document_editor_mut(file)
            .unwrap()
            .replace(
                0..length,
                "// 中文😀\nfn broken( {",
                loog_editor_core::text::EditKind::Other,
            )
            .unwrap();
    });
    host.observe(&ui.state.get());
    let services = ui.runtime.language_services().unwrap();
    println!("CHECK: resource language diagnostics after project discovery");
    wait_for(
        ui,
        Duration::from_secs(if managed { 300 } else { 45 }),
        |app| {
            assert!(
                !host
                    .language_services(Some(&resource))
                    .iter()
                    .any(|service| service.extension == id
                        && service.state == crate::features::language_services_menu::State::Failed),
                "{}",
                host.report()
            );
            services
                .results(&resource, &app.workspace.documents[&file].stamp(file))
                .diagnostics
                .is_some_and(|items| !items.is_empty())
        },
    );
    let local = loog_workspace_api::ResourceRef::local(PathBuf::from(path.as_str()));
    wait(ui, |_| {
        host.language_services(Some(&resource))
            .iter()
            .any(|service| service.extension == id && service.note == "Ready")
    });
    assert!(
        host.language_services(Some(&local))
            .iter()
            .all(|service| service.note.is_empty())
    );
    let foreign = loog_workspace_api::ResourceRef::provided(
        loog_workspace_api::EnvironmentKey::new(environment.provider(), "another-environment")
            .unwrap(),
        path.as_str(),
    )
    .unwrap();
    assert!(
        host.language_services(Some(&foreign))
            .iter()
            .all(|service| service.note.is_empty())
    );
    assert!(
        services
            .results(
                &local,
                &ui.state.get().workspace.documents[&file].stamp(file)
            )
            .diagnostics
            .is_none()
    );
    ui.state.update(|app| {
        let length = app.workspace.documents[&file].buffer.len();
        app.workspace
            .document_editor_mut(file)
            .unwrap()
            .replace(0..length, good, loog_editor_core::text::EditKind::Other)
            .unwrap();
    });
    host.observe(&ui.state.get());
    wait(ui, |app| {
        services
            .results(&resource, &app.workspace.documents[&file].stamp(file))
            .diagnostics
            .is_some_and(|items| items.is_empty())
    });
    ui.state.update(|app| {
        app.workspace
            .document_editor_mut(file)
            .unwrap()
            .set_cursor(good.rfind("value();").unwrap() + 2)
    });
    crate::app::language_ui::hover::show_at_cursor(&ui.state);
    println!("CHECK: resource language hover");
    wait(ui, |app| {
        app.editor
            .language
            .hover
            .card_for(
                app.workspace.active_pane(),
                &app.workspace.documents[&file].stamp(file),
            )
            .is_some()
    });
    {
        let app = ui.state.get();
        let card = app
            .editor
            .language
            .hover
            .card_for(
                app.workspace.active_pane(),
                &app.workspace.documents[&file].stamp(file),
            )
            .unwrap();
        assert!(
            card.documentation.text.contains("value"),
            "{}",
            card.documentation.text
        );
    }
    // Request through the actual completion model, resolve the selected server
    // item and apply its edit to the provider-backed native buffer.
    use crate::app::language_ui::{actions, navigate, peek, popup};
    use crate::features::providers::Feature;
    let rect = lgui::prelude::UiRect::new(0.0, 0.0, 800.0, 600.0);
    let helper_resource =
        loog_workspace_api::ResourceRef::provided(environment.clone(), helper.as_str()).unwrap();
    assert!(
        ui.state
            .get()
            .workspace
            .file_id_for_resource(&helper_resource)
            .is_none()
    );
    ui.state.update(|app| {
        app.workspace
            .document_editor_mut(file)
            .unwrap()
            .set_cursor(good.rfind("remote_target()").unwrap() + 3)
    });
    actions::begin(
        &ui.state,
        actions::Wanted::Peek(Feature::Definition),
        rect,
        None,
    );
    println!("CHECK: resource language preview of unopened target");
    wait(ui, |app| {
        peek::view(app, app.workspace.active_pane()).is_some_and(|view| {
            view.lines
                .iter()
                .any(|(_, line, _)| line.contains("pub fn remote_target"))
        })
    });
    assert_eq!(ui.state.get().workspace.active_document(), Some(file));
    assert!(
        ui.state
            .get()
            .workspace
            .file_id_for_resource(&helper_resource)
            .is_none()
    );
    actions::begin(
        &ui.state,
        actions::Wanted::Goto(Feature::Definition),
        rect,
        None,
    );
    println!("CHECK: resource language definition opens target");
    wait(ui, |app| {
        app.workspace
            .active_document()
            .is_some_and(|id| app.workspace.documents[&id].meta.resource == helper_resource)
    });
    let helper_file = ui.state.get().workspace.active_document().unwrap();
    assert_eq!(
        ui.state.get().workspace.documents[&helper_file]
            .buffer
            .text(),
        helper_text
    );
    host.observe(&ui.state.get());
    wait(ui, |app| {
        services
            .results(
                &helper_resource,
                &app.workspace.documents[&helper_file].stamp(helper_file),
            )
            .diagnostics
            .is_some()
    });
    ui.state.update(|app| {
        app.workspace
            .document_editor_mut(helper_file)
            .unwrap()
            .set_cursor(helper_text.find("remote_target").unwrap() + 3)
    });
    actions::begin(&ui.state, actions::Wanted::References, rect, None);
    println!("CHECK: resource language references retain target identities");
    wait(ui, |app| {
        app.editor.language.popup.as_ref().is_some_and(|panel| {
            panel.kind == popup::Kind::References && panel.items.iter().any(|item|
            matches!(&item.payload, popup::Payload::Place(place) if place.resource == resource))
        })
    });
    navigate::back(&ui.state, rect);
    assert_eq!(ui.state.get().workspace.active_document(), Some(file));
    navigate::forward(&ui.state, rect);
    assert_eq!(
        ui.state.get().workspace.active_document(),
        Some(helper_file)
    );
    navigate::back(&ui.state, rect);
    assert_eq!(ui.state.get().workspace.active_document(), Some(file));
    ui.state.update(|app| {
        app.workspace.close(helper_file);
        app.editor.language.close_popups();
    });
    let at = good.rfind("value();").unwrap();
    println!("CHECK: resource rename reads unopened target and commits one undo group");
    host.observe(&ui.state.get());
    ui.state.update(|app| {
        app.workspace
            .document_editor_mut(file)
            .unwrap()
            .set_cursor(good.rfind("remote_target()").unwrap() + 3)
    });
    crate::app::language_ui::refactor::begin_rename(&ui.state, rect);
    wait(ui, |app| {
        app.editor
            .language
            .popup
            .as_ref()
            .is_some_and(|p| p.kind == popup::Kind::Rename)
    });
    ui.state.update(|app| {
        let panel = app.editor.language.popup.as_mut().unwrap();
        assert_eq!(panel.query.as_deref(), Some("remote_target"));
        panel.query = Some("renamed_target".into());
    });
    crate::app::language_ui::refactor::commit_rename(&ui.state, rect);
    wait(ui, |app| {
        app.workspace
            .file_id_for_resource(&helper_resource)
            .is_some_and(|helper| {
                app.workspace.documents[&helper]
                    .buffer
                    .text()
                    .contains("fn renamed_target")
                    && app.workspace.documents[&file]
                        .buffer
                        .text()
                        .contains("helper::renamed_target()")
            })
    });
    let renamed_helper = ui
        .state
        .get()
        .workspace
        .file_id_for_resource(&helper_resource)
        .unwrap();
    assert_eq!(ui.state.get().workspace.active_document(), Some(file));
    assert_eq!(read(ui, host, root.scope, &path), good.as_bytes());
    assert_eq!(read(ui, host, root.scope, &helper), helper_text.as_bytes());
    ui.state.update(|app| {
        assert_eq!(
            crate::app::language_ui::edit::undo_redo(app, true),
            Some(Ok(()))
        );
        assert_eq!(app.workspace.documents[&file].buffer.text(), good);
        assert_eq!(
            app.workspace.documents[&renamed_helper].buffer.text(),
            helper_text
        );
        assert_eq!(
            crate::app::language_ui::edit::undo_redo(app, false),
            Some(Ok(()))
        );
        assert!(
            app.workspace.documents[&renamed_helper]
                .buffer
                .text()
                .contains("fn renamed_target")
        );
        assert_eq!(
            crate::app::language_ui::edit::undo_redo(app, true),
            Some(Ok(()))
        );
        app.workspace.close(renamed_helper);
    });
    ui.state.update(|app| {
        let mut editor = app.workspace.document_editor_mut(file).unwrap();
        editor
            .replace(
                at..at + "value()".len(),
                "val",
                loog_editor_core::text::EditKind::Other,
            )
            .unwrap();
        editor.set_cursor(at + 3);
    });
    host.observe(&ui.state.get());
    ui.state
        .update(|app| crate::app::language_ui::completion::request(&ui.state, app, true, None));
    println!("CHECK: resource language completion");
    wait(ui, |app| {
        app.editor
            .language
            .completion
            .as_ref()
            .is_some_and(|session| {
                session.shown.iter().any(|shown| {
                    let entry = &session.data.entries[shown.entry];
                    entry.item.label.starts_with("value")
                        && entry.item.raw["x-loog"]["data"].is_string()
                })
            })
    });
    ui.state.update(|app| {
        let session = app.editor.language.completion.as_mut().unwrap();
        let selected = session
            .shown
            .iter()
            .position(|shown| {
                let entry = &session.data.entries[shown.entry];
                entry.item.label.starts_with("value")
                    && entry.item.raw["x-loog"]["data"].is_string()
            })
            .unwrap();
        session.set_selected(selected);
        crate::app::language_ui::completion::resolve_selected(&ui.state, app);
    });
    wait(ui, |app| {
        app.editor
            .language
            .completion
            .as_ref()
            .is_some_and(|session| {
                let entry = &session.data.entries[session.shown[session.selected].entry];
                entry
                    .item
                    .documentation
                    .as_ref()
                    .is_some_and(|text| text.contains("Remote completion documentation"))
            })
    });
    ui.state.update(|app| {
        assert!(crate::app::language_ui::completion::accept(app, None));
        assert!(
            app.workspace.documents[&file]
                .buffer
                .text()
                .contains("let result = value()")
        );
        assert_eq!(app.workspace.documents[&file].meta.resource, resource);
    });
    if formatter.is_some() {
        println!("CHECK: resource language formatting and undo");
        let before = ui.state.get().workspace.documents[&file]
            .buffer
            .text()
            .to_owned();
        host.observe(&ui.state.get());
        crate::app::language_ui::refactor::format(&ui.state, rect, false);
        wait(ui, |app| app.editor.language.refactor.is_none());
        let formatted = ui.state.get().workspace.documents[&file]
            .buffer
            .text()
            .to_owned();
        assert_ne!(formatted, before);
        assert!(formatted.contains("fn value() -> i32 {\n    7\n}"));
        assert_eq!(read(ui, host, root.scope, &path), good.as_bytes());
        ui.state.update(|app| {
            app.workspace.document_editor_mut(file).unwrap().undo();
            assert_eq!(app.workspace.documents[&file].buffer.text(), before);
            let language = app.workspace.documents[&file].meta.lang.name().to_owned();
            app.preferences
                .values_mut()
                .languages
                .entry(language)
                .or_default()
                .format_on_save = true;
        });
        println!("CHECK: resource language format before save");
        let _budget = crate::app::language_ui::save::test_step_budget(Duration::from_secs(10));
        let saved = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done = saved.clone();
        crate::app::language_ui::save::save(
            &ui.state,
            rect,
            Arc::new(move |state| {
                let done = done.clone();
                crate::app::saving::document(state, file, move |_, ok| {
                    assert!(ok);
                    done.store(true, std::sync::atomic::Ordering::Release);
                });
            }),
        );
        wait(ui, |_| saved.load(std::sync::atomic::Ordering::Acquire));
        assert_eq!(read(ui, host, root.scope, &path), formatted.as_bytes());
        ui.state.update(|app| {
            let language = app.workspace.documents[&file].meta.lang.name().to_owned();
            app.preferences
                .values_mut()
                .languages
                .get_mut(&language)
                .unwrap()
                .format_on_save = false;
        });
    }
    ui.state.update(|app| {
        app.workspace.close(file);
    });
    host.observe(&ui.state.get());
    request(
        ui,
        host,
        root.scope,
        Operation::Write {
            path: path.clone(),
            bytes: good.as_bytes().to_vec(),
            expected_revision: None,
        },
    );
    // Reopen the on-disk revision after closing an edited resource. A former
    // document lifecycle must not suppress or satisfy the new hover request.
    let Answer::Info { file: info } =
        request(ui, host, root.scope, Operation::Stat { path: path.clone() })
    else {
        panic!("file")
    };
    crate::app::resources::open(&ui.state, root.scope, info);
    println!("CHECK: resource language reopen");
    wait(ui, |app| {
        app.workspace
            .active_editor()
            .is_some_and(|editor| editor.text() == good)
    });
    let reopened = ui.state.get().workspace.active_document().unwrap();
    host.observe(&ui.state.get());
    // A cold language session has its own readiness; a hover request keeps its
    // ordinary deadline. Wait for this new buffer revision to reach the server.
    wait(ui, |app| {
        services
            .results(
                &resource,
                &app.workspace.documents[&reopened].stamp(reopened),
            )
            .diagnostics
            .is_some()
    });
    ui.state.update(|app| {
        app.workspace
            .document_editor_mut(reopened)
            .unwrap()
            .set_cursor(at + 2)
    });
    host.observe(&ui.state.get());
    crate::app::language_ui::hover::show_at_cursor(&ui.state);
    wait(ui, |app| {
        app.editor
            .language
            .hover
            .card_for(
                app.workspace.active_pane(),
                &app.workspace.documents[&reopened].stamp(reopened),
            )
            .is_some()
    });
    println!("CHECK: resource language service restart");
    let generation = host
        .inner
        .service
        .lock()
        .unwrap()
        .package(&id)
        .unwrap()
        .lifecycle
        .generation();
    host.restart(&ui.state, &id);
    assert!(
        host.language_services(Some(&resource))
            .iter()
            .all(|service| service.note.is_empty())
    );
    ui.state.update(|app| {
        let len = app.workspace.documents[&reopened].buffer.len();
        app.workspace
            .document_editor_mut(reopened)
            .unwrap()
            .replace(
                0..len,
                "fn restart_broken( {",
                loog_editor_core::text::EditKind::Other,
            )
            .unwrap();
    });
    host.observe(&ui.state.get());
    wait(ui, |app| {
        let current = host
            .inner
            .service
            .lock()
            .unwrap()
            .package(&id)
            .unwrap()
            .lifecycle
            .generation();
        current > generation
            && services
                .results(
                    &resource,
                    &app.workspace.documents[&reopened].stamp(reopened),
                )
                .diagnostics
                .as_ref()
                .is_some_and(|diagnostics| !diagnostics.is_empty())
    });
    ui.state.update(|app| {
        let len = app.workspace.documents[&reopened].buffer.len();
        app.workspace
            .document_editor_mut(reopened)
            .unwrap()
            .replace(0..len, good, loog_editor_core::text::EditKind::Other)
            .unwrap();
    });
    host.observe(&ui.state.get());
    wait(ui, |app| {
        services
            .results(
                &resource,
                &app.workspace.documents[&reopened].stamp(reopened),
            )
            .diagnostics
            .as_ref()
            .is_some_and(|diagnostics| diagnostics.is_empty())
    });
    println!("CHECK: resource language startup failure and recovery status");
    let mut broken_settings = settings.clone();
    broken_settings[format!("{id}.environmentProgram")] =
        serde_json::json!("/loog-acceptance-intentionally-missing-server");
    let effects =
        host.inner
            .service
            .lock()
            .unwrap()
            .set_setting_sources(broken_settings, None, false);
    ui.state.update(|app| host.inner.apply(app, effects));
    wait(ui, |_| {
        host.language_services(Some(&resource))
            .iter()
            .any(|service| {
                service.extension == id
                    && service.state == crate::features::language_services_menu::State::Failed
            })
    });
    assert!(
        host.language_services(Some(&foreign))
            .iter()
            .all(|service| service.note.is_empty())
    );
    let effects =
        host.inner
            .service
            .lock()
            .unwrap()
            .set_setting_sources(settings.clone(), None, false);
    ui.state.update(|app| host.inner.apply(app, effects));
    wait(ui, |_| {
        host.language_services(Some(&resource))
            .iter()
            .any(|service| service.extension == id && service.note == "Ready")
    });
    if let Ok(probe) = std::env::var("LOOG_REMOTE_EDIT_SERVER") {
        phase(|| {
            println!("CHECK: server applyEdit waits for native buffer receipts (protocol fixture)");
            println!("CHECK: target project initialization and configuration override user values");
            request(ui, host, root.scope, Operation::Write {
            path: config_file.clone(),
            bytes: serde_json::json!({
                format!("{id}.initialization"): serde_json::json!({"acceptanceSettings":"project-中文"}).to_string(),
                format!("{id}.configuration"): serde_json::json!({"acceptance":{"marker":"project-中文"}}).to_string()
            }).to_string().into_bytes(),
            expected_revision: None,
        });
            let mut probe_settings = settings.clone();
            probe_settings[format!("{id}.environmentProgram")] = serde_json::json!(probe);
            probe_settings[format!("{id}.configuration")] =
                serde_json::json!("{\"acceptance\":{\"marker\":\"wrong-user\"}}");
            let effects =
                host.inner
                    .service
                    .lock()
                    .unwrap()
                    .set_setting_sources(probe_settings, None, false);
            ui.state.update(|app| host.inner.apply(app, effects));
            wait(ui, |app| {
                services
                    .results(
                        &resource,
                        &app.workspace.documents[&reopened].stamp(reopened),
                    )
                    .diagnostics
                    .as_ref()
                    .is_some_and(|items| {
                        items
                            .iter()
                            .any(|d| d.message == "Both edit receipts verified")
                    })
            });
            let edited_helper = ui
                .state
                .get()
                .workspace
                .file_id_for_resource(&helper_resource)
                .unwrap();
            assert_eq!(
                ui.state.get().workspace.documents[&reopened].buffer.text(),
                format!("// server edit\n{good}")
            );
            assert_eq!(
                ui.state.get().workspace.documents[&edited_helper]
                    .buffer
                    .text(),
                format!("// helper edit\n{helper_text}")
            );
            assert_eq!(read(ui, host, root.scope, &path), good.as_bytes());
            assert_eq!(read(ui, host, root.scope, &helper), helper_text.as_bytes());
            ui.state.update(|app| {
                assert_eq!(
                    crate::app::language_ui::edit::undo_redo(app, true),
                    Some(Ok(()))
                );
                assert_eq!(app.workspace.documents[&reopened].buffer.text(), good);
                assert_eq!(
                    app.workspace.documents[&edited_helper].buffer.text(),
                    helper_text
                );
                app.workspace.close(edited_helper);
            });
            println!(
                "CHECK: resource capability activates native on-type formatting (protocol fixture)"
            );
            ui.state.update(|app| {
                let at = app.workspace.documents[&reopened]
                    .buffer
                    .text()
                    .find('\n')
                    .unwrap();
                {
                    let mut editor = app.workspace.document_editor_mut(reopened).unwrap();
                    editor.set_cursor(at);
                    loog_editor_core::normal::insert(&mut editor, ";");
                }
                crate::app::language_ui::refactor::on_type(&ui.state, app, ';');
            });
            wait(ui, |app| {
                app.workspace.documents[&reopened]
                    .buffer
                    .text()
                    .starts_with("// type formatting\n")
            });
            ui.state.update(|app| {
                app.workspace.document_editor_mut(reopened).unwrap().undo();
                app.workspace.document_editor_mut(reopened).unwrap().undo();
                assert_eq!(app.workspace.documents[&reopened].buffer.text(), good);
            });
            println!(
                "CHECK: native resource action resolve, unopened edits and command receipts (protocol fixture)"
            );
            let choose = |title: &str| {
                ui.state.update(|app| {
                    app.editor.language.popup = None;
                    app.chrome.toast = None;
                });
                crate::app::language_ui::refactor::code_actions(&ui.state, rect);
                wait(ui, |app| {
                    app.editor
                        .language
                        .popup
                        .as_ref()
                        .is_some_and(|p| p.items.iter().any(|i| i.label == title))
                });
                let mut selected = None;
                ui.state.update(|app| {
                    let panel = app.editor.language.popup.take().unwrap();
                    selected = panel.items.iter().find_map(|item| match &item.payload {
                        crate::app::language_ui::popup::Payload::Action { instance, action }
                            if action.title == title =>
                        {
                            Some((*instance, action.clone()))
                        }
                        _ => None,
                    });
                });
                let (instance, action) = selected.unwrap();
                assert!(action.needs_resolve);
                crate::app::language_ui::refactor::run_action(&ui.state, instance, action, rect);
            };
            choose("Reject invalid action atomically");
            wait(ui, |app| {
                app.chrome
                    .toast
                    .as_ref()
                    .is_some_and(|t| t.message.contains("outside its resource"))
            });
            assert_eq!(
                ui.state.get().workspace.documents[&reopened].buffer.text(),
                good
            );
            assert!(
                ui.state
                    .get()
                    .workspace
                    .file_id_for_resource(&helper_resource)
                    .is_none()
            );
            choose("Apply resource action and command");
            wait(ui, |app| {
                app.editor.language.refactor.is_none()
                    && services
                        .results(
                            &resource,
                            &app.workspace.documents[&reopened].stamp(reopened),
                        )
                        .diagnostics
                        .as_ref()
                        .is_some_and(|items| {
                            items
                                .iter()
                                .any(|d| d.message == "Action command receipt verified")
                        })
            });
            let action_helper = ui
                .state
                .get()
                .workspace
                .file_id_for_resource(&helper_resource)
                .unwrap();
            assert_eq!(
                ui.state.get().workspace.documents[&reopened].buffer.text(),
                format!("// command edit\n// action edit\n{good}")
            );
            assert_eq!(
                ui.state.get().workspace.documents[&action_helper]
                    .buffer
                    .text(),
                format!("// action helper\n{helper_text}")
            );
            assert_eq!(read(ui, host, root.scope, &path), good.as_bytes());
            assert_eq!(read(ui, host, root.scope, &helper), helper_text.as_bytes());
            ui.state.update(|app| {
                // The command edited only the source. Native Undo first falls back
                // to its ordinary buffer entry, then reaches the two-file group.
                assert_eq!(crate::app::language_ui::edit::undo_redo(app, true), None);
                app.workspace.document_editor_mut(reopened).unwrap().undo();
                assert_eq!(
                    crate::app::language_ui::edit::undo_redo(app, true),
                    Some(Ok(()))
                );
                assert_eq!(app.workspace.documents[&reopened].buffer.text(), good);
                assert_eq!(
                    app.workspace.documents[&action_helper].buffer.text(),
                    helper_text
                );
                app.workspace.close(action_helper);
            });
            choose("Fail resource command");
            wait(ui, |app| {
                app.editor.language.refactor.is_none()
                    && app
                        .chrome
                        .toast
                        .as_ref()
                        .is_some_and(|t| t.message.contains("fixture command failure"))
            });
            assert_eq!(
                ui.state.get().workspace.documents[&reopened].buffer.text(),
                good
            );
            println!(
                "CHECK: save action reads unopened resource and saves only requested document (protocol fixture)"
            );
            ui.state.update(|app| {
                let language = app.workspace.documents[&reopened]
                    .meta
                    .lang
                    .name()
                    .to_owned();
                app.preferences
                    .values_mut()
                    .languages
                    .entry(language)
                    .or_default()
                    .code_actions_on_save = vec!["source.fixAll".into()];
            });
            let _budget = crate::app::language_ui::save::test_step_budget(Duration::from_secs(10));
            let saved = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let done = saved.clone();
            crate::app::language_ui::save::save(
                &ui.state,
                rect,
                Arc::new(move |state| {
                    let done = done.clone();
                    crate::app::saving::document(state, reopened, move |_, ok| {
                        assert!(ok);
                        done.store(true, std::sync::atomic::Ordering::Release);
                    });
                }),
            );
            wait(ui, |_| saved.load(std::sync::atomic::Ordering::Acquire));
            let save_helper = ui
                .state
                .get()
                .workspace
                .file_id_for_resource(&helper_resource)
                .unwrap();
            assert_eq!(
                ui.state.get().workspace.documents[&reopened].buffer.text(),
                format!("// save action\n{good}")
            );
            assert_eq!(
                ui.state.get().workspace.documents[&save_helper]
                    .buffer
                    .text(),
                format!("// save helper\n{helper_text}")
            );
            assert_eq!(
                read(ui, host, root.scope, &path),
                format!("// save action\n{good}").as_bytes()
            );
            assert_eq!(read(ui, host, root.scope, &helper), helper_text.as_bytes());
            ui.state.update(|app| {
                let language = app.workspace.documents[&reopened]
                    .meta
                    .lang
                    .name()
                    .to_owned();
                app.preferences
                    .values_mut()
                    .languages
                    .get_mut(&language)
                    .unwrap()
                    .code_actions_on_save
                    .clear();
                assert_eq!(
                    crate::app::language_ui::edit::undo_redo(app, true),
                    Some(Ok(()))
                );
                assert_eq!(app.workspace.documents[&reopened].buffer.text(), good);
                assert_eq!(
                    app.workspace.documents[&save_helper].buffer.text(),
                    helper_text
                );
                app.workspace.close(save_helper);
            });
            saved.store(false, std::sync::atomic::Ordering::Release);
            let done = saved.clone();
            crate::app::saving::document(&ui.state, reopened, move |_, ok| {
                assert!(ok);
                done.store(true, std::sync::atomic::Ordering::Release);
            });
            wait(ui, |_| saved.load(std::sync::atomic::Ordering::Acquire));
            request(
                ui,
                host,
                root.scope,
                Operation::Write {
                    path: config_file.clone(),
                    bytes: project_settings.to_string().into_bytes(),
                    expected_revision: None,
                },
            );
            let effects = host
                .inner
                .service
                .lock()
                .unwrap()
                .set_setting_sources(settings, None, false);
            ui.state.update(|app| host.inner.apply(app, effects));
            wait(ui, |_| {
                host.language_services(Some(&resource))
                    .iter()
                    .any(|s| s.extension == id && s.note == "Ready")
            });
        });
    }
    ui.state.update(|app| {
        app.workspace.close(reopened);
    });
    host.observe(&ui.state.get());
    for path in [
        path,
        helper,
        marker,
        config_file,
        config_dir,
        source,
        project,
    ] {
        request(
            ui,
            host,
            root.scope,
            Operation::Remove {
                path,
                recursive: false,
            },
        );
    }
    println!(
        "PASS: official language WASM -> resource buffers -> SSH WASM -> rust-analyzer -> project discovery, native hover, unopened definition/preview/references/history, completion/resolve/insertion, optional formatting/undo/save, reopen, service restart and versioned diagnostics; local identity remains isolated"
    );
}
