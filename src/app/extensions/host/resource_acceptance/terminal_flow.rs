//! The native terminal acceptance.

use super::*;

pub(super) fn native_terminal(
    ui: &SavingUi,
    host: &ExtensionHost,
    root: &loog_workspace_api::PresentedRoot,
) {
    use crate::features::terminal::{
        ShellKind, TerminalSize, TerminalStatus, model::ProvidedTerminal, screen::Palette,
    };
    use crate::infrastructure::terminal::{
        notification::FrameNotifier, session::TerminalController,
    };
    use loog_workspace_api::{FailureKind, ResourceRef};
    let ResourceRef::Provided { path, .. } = &root.resource else {
        panic!("provided root")
    };
    ui.runtime
        .trust()
        .decide_resource(&root.resource, false)
        .unwrap();
    host.refresh_resource_grants();
    let denied = host
        .request_resource(
            root.scope,
            Operation::TerminalOpen {
                cwd: path.clone(),
                program: None,
                args: vec![],
                cols: 80,
                rows: 24,
            },
            Box::new(|_, _| panic!("untrusted terminal was submitted")),
        )
        .unwrap_err();
    assert_eq!(denied.kind, FailureKind::PermissionDenied);
    wait(ui, |app| {
        app.explorer
            .resources
            .root(root.scope)
            .unwrap()
            .watch
            .handle
            .is_some()
    });
    let watch = ui
        .state
        .get()
        .explorer
        .resources
        .root(root.scope)
        .unwrap()
        .watch
        .handle;
    ui.runtime
        .trust()
        .decide_resource(&root.resource, true)
        .unwrap();
    host.refresh_resource_grants();
    let controller = TerminalController::with_transport(
        root.name.clone(),
        crate::app::resource_terminal::transport(
            ui.state.clone(),
            ProvidedTerminal {
                root: root.resource.clone(),
                cwd: path.clone(),
                name: root.name.clone(),
            },
        ),
        true,
    );
    let palette = Palette {
        ansi: [0; 16],
        ansi_backgrounds: [None; 16],
        foreground: 0xffffff,
        background: 0,
    };
    let status = || controller.snapshot_with_palette(&palette).status;
    let size = TerminalSize {
        cols: 80,
        rows: 24,
        pixel_width: 0,
        pixel_height: 0,
    };
    let notifier = FrameNotifier::new(|| {});
    controller.ensure_started(None, size, notifier.clone());
    wait(ui, |_| {
        assert!(
            !matches!(status(), TerminalStatus::Failed(_)),
            "{:?}",
            status()
        );
        status() == TerminalStatus::Running
    });
    controller.write("stty -echo; printf '\\033c'; printf 'NATIVE中文\\n'; stty size\r".as_bytes());
    wait(ui, |_| {
        let output = controller.test_parser().screen().contents();
        output.contains("NATIVE中文") && output.contains("24 80")
    });
    controller.resize(TerminalSize {
        cols: 100,
        rows: 40,
        ..size
    });
    controller.write(b"stty size\r");
    wait(ui, |_| {
        controller
            .test_parser()
            .screen()
            .contents()
            .contains("40 100")
    });
    assert!(controller.working_directory().is_none());
    wait(ui, |_| {
        controller.reported_directory() == Some(Some(path.clone()))
    });
    let directory = child_path(
        ui,
        host,
        root.scope,
        path.clone(),
        &format!("native-terminal-中文-{}", std::process::id()),
    );
    request(
        ui,
        host,
        root.scope,
        Operation::CreateDirectory {
            path: directory.clone(),
        },
    );
    controller.write(format!("cd -- '{}'\r", directory.as_str().replace('\'', "'\\''")).as_bytes());
    wait(ui, |_| {
        controller.reported_directory() == Some(Some(directory.clone()))
    });
    controller.write(b"cd /\r");
    wait(ui, |_| controller.reported_directory() == Some(None));
    controller.write(format!("cd -- '{}'\r", path.as_str().replace('\'', "'\\''")).as_bytes());
    wait(ui, |_| {
        controller.reported_directory() == Some(Some(path.clone()))
    });
    request(
        ui,
        host,
        root.scope,
        Operation::Remove {
            path: directory,
            recursive: false,
        },
    );
    controller.write(b"exit 0\r");
    wait(ui, |_| status() == TerminalStatus::Exited(0));
    controller.restart(ShellKind::System, None, size, notifier.clone());
    wait(ui, |_| status() == TerminalStatus::Running);
    ui.runtime
        .trust()
        .decide_resource(&root.resource, false)
        .unwrap();
    host.refresh_resource_grants();
    wait(ui, |_| status() == TerminalStatus::Stopped);
    assert_eq!(
        ui.state
            .get()
            .explorer
            .resources
            .root(root.scope)
            .unwrap()
            .watch
            .handle,
        watch
    );
    assert!(matches!(
        request(ui, host, root.scope, Operation::Stat { path: path.clone() }),
        Answer::Info { .. }
    ));
    controller.terminate(notifier);
    ui.tasks.run_all();
    assert!(host.inner.resource_observers.lock().unwrap().is_empty());
}
