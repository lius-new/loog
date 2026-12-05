use super::*;

#[test]
fn retired_server_declarations_cannot_register_a_host_process() {
    let manifest = TASK_MANIFEST.replace(
        "\"settings\": [",
        "\"language_service\": { \"servers\": [{ \"id\": \"example.tools.lsp\", \"languages\": [\"rust\"], \
         \"command\": \"tools/lsp\", \"root_markers\": [\"Cargo.toml\"] }] }, \"settings\": [",
    );
    assert!(crate::features::extensions::manifest::Manifest::parse(&manifest).is_err());
}

#[test]
fn without_trust_a_task_is_refused_before_anything_starts() {
    let (mut f, _) = Fixture::tasks("denied-untrusted", task_json("echo hi", "echo hi"), false);
    f.start_with_roots();
    f.run("example.tools.run");
    f.wait_for_log("task exited 1");
    let logs: Vec<_> = f
        .service
        .package("example.tools")
        .unwrap()
        .logs
        .iter()
        .map(|l| l.1.clone())
        .collect();
    assert!(logs.iter().any(|l| l.contains("not trusted")), "{logs:?}");
    assert_eq!(f.runner.running(), 0);
}

#[test]
fn a_persistent_process_round_trips_binary_frames_through_the_real_guest() {
    let manifest = TASK_MANIFEST.replace("example.tools.run", "example.tools.stream");
    for framed in [false, true] {
        let spec = serde_json::json!({"program":"node", "args":["-e", "process.stdin.pipe(process.stdout)"], "framed":framed}).to_string();
        let (mut f, _) = Fixture::tasks_with(
            &manifest,
            if framed {
                "framed-process"
            } else {
                "raw-process"
            },
            spec,
            true,
        );
        f.start_with_roots();
        f.run("example.tools.stream");
        f.wait_for_log("process exited 1 code Some(0)");
        let logs = &f.service.package("example.tools").unwrap().logs;
        assert!(
            logs.iter()
                .any(|(_, text)| text.contains("process output 1 [0, 255, 1]")),
            "{logs:?}"
        );
        assert!(
            logs.iter()
                .any(|(_, text)| text.contains("process writable 1 3"))
        );
        assert_eq!(
            logs.iter()
                .filter(|(_, text)| text.contains("process exited 1"))
                .count(),
            1
        );
        assert!(f.service.processes.is_empty());
    }
}

#[test]
fn a_guest_exchanges_length_framed_messages_with_the_fake_language_server() {
    let binary = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples")
        .join(if cfg!(windows) {
            "fake_lsp.exe"
        } else {
            "fake_lsp"
        });
    assert!(
        binary.exists(),
        "build the fixture with cargo build --example fake_lsp"
    );
    let input = vec![
        serde_json::json!({"jsonrpc":"2.0", "id":1, "method":"initialize", "params":{"capabilities":{}}}).to_string(),
        serde_json::json!({"jsonrpc":"2.0", "id":2, "method":"shutdown", "params":null}).to_string(),
        serde_json::json!({"jsonrpc":"2.0", "method":"exit", "params":null}).to_string(),
    ];
    let spec =
        serde_json::json!({"program":binary, "args":["--chunk","3"], "framed":true, "input":input})
            .to_string();
    let manifest = TASK_MANIFEST.replace("example.tools.run", "example.tools.stream");
    let (mut f, _) = Fixture::tasks_with(&manifest, "fake-process", spec, true);
    f.start_with_roots();
    f.run("example.tools.stream");
    f.wait_for_log("process exited 1 code Some(0)");
    let logs = &f.service.package("example.tools").unwrap().logs;
    for id in [1, 2] {
        assert!(
            logs.iter()
                .any(|(_, text)| text == &format!("process message {id}")),
            "{logs:?}"
        );
    }
}

#[test]
fn persistent_processes_share_trust_and_are_reclaimed_on_revoke_and_root_removal() {
    let manifest = TASK_MANIFEST.replace("example.tools.run", "example.tools.stream");
    let spec = serde_json::json!({"program":"node", "args":["-e", "process.stdin.resume();setInterval(()=>{},1000)"], "persistent":true}).to_string();
    let (mut denied, _) = Fixture::tasks_with(&manifest, "process-denied", spec.clone(), false);
    denied.start_with_roots();
    denied.run("example.tools.stream");
    denied.wait_for_log("process exited 1");
    assert!(denied.service.processes.is_empty());
    assert!(
        denied
            .service
            .package("example.tools")
            .unwrap()
            .logs
            .iter()
            .any(|(_, text)| text.contains("trust"))
    );
    for revoke in [false, true] {
        let (mut f, folder) = Fixture::tasks_with(
            &manifest,
            if revoke {
                "process-revoke"
            } else {
                "process-remove"
            },
            spec.clone(),
            true,
        );
        f.start_with_roots();
        f.run("example.tools.stream");
        f.pump_until(|f| !f.service.processes.is_empty());
        let effects = if revoke {
            f.service.stop_tools_in(&folder)
        } else {
            f.app.explorer.model.remove_root(&folder);
            f.service.observe(&f.app)
        };
        f.apply(effects);
        f.wait_for_log("killed true");
        assert!(f.service.processes.is_empty());
        if !revoke {
            assert!(
                f.service
                    .package("example.tools")
                    .unwrap()
                    .logs
                    .iter()
                    .any(|(_, text)| text == "roots changed 0")
            );
        }
    }
}

#[test]
fn a_task_cannot_enter_an_untrusted_nested_workspace_folder() {
    let (mut f, folder) = Fixture::tasks("nested-cwd", task_json("echo x", "echo x"), true);
    let nested = folder.join("sub");
    f.app.explorer.model.add_root(
        &crate::infrastructure::explorer_filesystem::ExplorerFilesystem,
        nested.clone(),
    );
    f.service
        .trust
        .as_ref()
        .unwrap()
        .set_workspace(&[folder.clone(), nested.clone()]);
    let effects = f.service.sync_roots(&f.app);
    f.apply(effects);
    let root = f
        .service
        .roots
        .iter()
        .find(|(_, path)| path == &folder)
        .unwrap()
        .0;
    let request = loog_extension_host::TaskRequest {
        call: 0,
        root,
        program: "node".into(),
        args: vec![],
        cwd: Some("sub".into()),
        env: vec![],
        timeout_ms: None,
    };
    assert!(
        f.service
            .plan_task("example.tools", &request)
            .unwrap_err()
            .message
            .contains("untrusted")
    );
    f.service.trust.as_ref().unwrap().trust(&nested).unwrap();
    assert!(f.service.plan_task("example.tools", &request).is_ok());
}

#[test]
fn an_allowed_task_streams_output_and_reports_its_exit_once() {
    let (mut f, _) = Fixture::tasks("allowed", task_json("echo hello", "echo hello"), true);
    f.start_with_roots();
    f.run("example.tools.run");
    f.wait_for_log("task exited 1 code Some(0)");
    let logs: Vec<_> = f
        .service
        .package("example.tools")
        .unwrap()
        .logs
        .iter()
        .map(|l| l.1.clone())
        .collect();
    assert!(
        logs.iter().any(|l| l.contains("task started 1")),
        "{logs:?}"
    );
    assert!(
        logs.iter().any(|l| l.starts_with("task output 1: hello")),
        "{logs:?}"
    );
    assert_eq!(
        logs.iter().filter(|l| l.starts_with("task exited")).count(),
        1
    );
}

#[test]
fn a_working_directory_cannot_leave_the_folder() {
    let task = serde_json::json!({
        "program": if cfg!(windows) { "cmd" } else { "sh" },
        "args": [if cfg!(windows) { "/c" } else { "-c" }, "echo hi"],
        "cwd": "../..",
    })
    .to_string();
    let (mut f, _) = Fixture::tasks("escape", task, true);
    f.start_with_roots();
    f.run("example.tools.run");
    f.wait_for_log("task exited 1");
    let logs: Vec<_> = f
        .service
        .package("example.tools")
        .unwrap()
        .logs
        .iter()
        .map(|l| l.1.clone())
        .collect();
    assert!(
        logs.iter().any(|l| l.contains("inside the folder")),
        "{logs:?}"
    );
}

#[test]
fn the_guest_can_cancel_its_task_and_still_hears_one_exit() {
    let task = task_json("ping -n 30 127.0.0.1 >nul", "sleep 30");
    let (mut f, _) = Fixture::tasks("cancel", task, true);
    f.start_with_roots();
    f.run("example.tools.run");
    f.pump_until(|f| !f.service.tasks.is_empty());
    f.run("example.tools.cancel");
    f.wait_for_log("cancelled true");
}

#[test]
fn taking_trust_away_or_removing_a_folder_stops_what_runs_there() {
    let task = task_json("ping -n 30 127.0.0.1 >nul", "sleep 30");
    let (mut f, folder) = Fixture::tasks("revoke", task.clone(), true);
    f.start_with_roots();
    f.run("example.tools.run");
    f.pump_until(|f| !f.service.tasks.is_empty());
    let effects = f.service.stop_tools_in(&folder);
    assert_eq!(effects.len(), 1);
    f.apply(effects);
    f.wait_for_log("cancelled true");

    let (mut g, folder) = Fixture::tasks("removed", task, true);
    g.start_with_roots();
    g.run("example.tools.run");
    g.pump_until(|g| !g.service.tasks.is_empty());
    g.app.explorer.model.remove_root(&folder);
    g.observe();
    g.wait_for_log("cancelled true");
}

#[test]
fn a_checker_publishes_findings_for_the_state_it_checked_and_not_for_a_changed_one() {
    let (mut f, _) = Fixture::tasks("check", task_json("echo ok", "echo ok"), true);
    f.start_with_roots();
    f.wait_for_log("opened 1");
    f.run("example.tools.check");
    f.pump_until(|f| !f.published.is_empty());
    let (source, items) = &f.published[0];
    assert!(source & crate::features::providers::EXTERNAL_SOURCE != 0);
    assert_eq!(items[0].range, 0..4);
    assert_eq!(items[0].source.as_deref(), Some("example.tools.checker"));

    // The same check, but the text changes before the tool finishes.
    f.published.clear();
    let slow = task_json("ping -n 2 127.0.0.1 >nul", "sleep 1");
    let effects = f.service.set_setting_sources(
        serde_json::json!({ "example.tools.task": slow }),
        None,
        false,
    );
    f.apply(effects);
    f.run("example.tools.check");
    f.wait_for_log("task started 2");
    let id = f.app.workspace.file_id_for_path(&f.path).unwrap();
    f.app
        .workspace
        .document_editor_mut(id)
        .unwrap()
        .set_cursor(0);
    loog_editor_core::normal::insert(&mut f.app.workspace.document_editor_mut(id).unwrap(), "x");
    f.wait_for_log("task exited 2 code Some(0)");
    assert!(f.published.is_empty(), "{:?}", f.published);
}
