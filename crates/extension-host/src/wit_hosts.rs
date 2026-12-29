//! The small host imports: tools, session, status, palette, links, findings and UI.

use super::*;

impl types::Host for HostState {}

impl bindings::loog::workspace::tools::Host for HostState {
    fn launch(&mut self, program: String, args: Vec<String>) -> Result<u64, String> {
        self.unrestricted("starting a user tool")
            .map_err(|error| error.message)?;
        validate_launch(&program, &args, None, &[]).map_err(|error| error.message)?;
        self.processes
            .launch_tool(program, args, self.task_limit)
            .map_err(|error| error.message)
    }
}

impl bindings::loog::workspace::session::Host for HostState {
    fn submit(&mut self, command: String) -> Result<u64, String> {
        self.workspace
            .submit_with_policy(command, !self.save_requests.is_empty())
    }
    fn poll(&mut self) -> Vec<String> {
        self.workspace.poll()
    }
}

impl bindings::loog::service::status::Host for HostState {
    fn publish(&mut self, report: ServiceReport) -> Result<(), String> {
        self.unrestricted("reporting service status")
            .map_err(|error| error.message)?;
        self.service.publish(report)
    }

    fn withdraw(&mut self, key: String) -> Result<(), String> {
        self.unrestricted("reporting service status")
            .map_err(|error| error.message)?;
        self.service.withdraw(&key)
    }
}

impl bindings::loog::context::keys::Host for HostState {
    fn set(
        &mut self,
        name: String,
        value: bindings::loog::context::keys::Value,
    ) -> Result<(), String> {
        use bindings::loog::context::keys::Value;
        self.unrestricted("setting a context key")
            .map_err(|error| error.message)?;
        self.context.set(
            &name,
            match value {
                Value::Flag(flag) => crate::when::Value::Bool(flag),
                Value::Number(number) => crate::when::Value::Number(number),
                Value::Text(text) => crate::when::Value::Text(text),
            },
        )
    }

    fn clear(&mut self, name: String) -> Result<(), String> {
        self.unrestricted("setting a context key")
            .map_err(|error| error.message)?;
        self.context.clear(&name)
    }
}

impl bindings::loog::palette::picker::Host for HostState {
    fn open(&mut self, view: PaletteView) -> Result<u64, String> {
        self.unrestricted("showing the command palette")
            .map_err(|error| error.message)?;
        self.palette.open(view)
    }

    fn update(&mut self, session: u64, view: PaletteView) -> Result<(), String> {
        self.unrestricted("showing the command palette")
            .map_err(|error| error.message)?;
        self.palette.update(session, view)
    }

    fn close(&mut self, session: u64) -> Result<(), String> {
        self.palette.close(session)
    }

    fn publish_entries(&mut self, entries: Vec<PaletteEntry>) -> Result<(), String> {
        self.unrestricted("publishing palette entries")
            .map_err(|error| error.message)?;
        self.palette.publish_entries(entries)
    }

    fn pick_file(&mut self, title: String) -> Result<u64, String> {
        self.unrestricted("asking for a file")
            .map_err(|error| error.message)?;
        self.palette.pick_file(title)
    }

    fn poll(&mut self) -> Vec<PaletteEvent> {
        self.palette.poll()
    }
}

impl bindings::loog::palette::retained::Host for HostState {
    fn retain(&mut self, entries: Vec<PaletteEntry>) -> Result<(), String> {
        self.unrestricted("keeping palette entries")
            .map_err(|error| error.message)?;
        self.palette.retain_entries(entries)
    }
}

impl bindings::loog::deeplink::links::Host for HostState {
    fn poll(&mut self) -> Vec<bindings::loog::deeplink::links::Event> {
        self.links.poll()
    }

    fn complete(
        &mut self,
        id: u64,
        outcome: bindings::loog::deeplink::links::Outcome,
    ) -> Result<(), String> {
        self.links.complete(id, outcome)
    }

    fn format(
        &mut self,
        route: String,
        params: Vec<bindings::loog::deeplink::links::Param>,
    ) -> Result<String, String> {
        self.links.format(&route, params)
    }
}

impl bindings::loog::notify::notifications::Host for HostState {
    fn raise(
        &mut self,
        key: String,
        notification: bindings::loog::notify::notifications::Notification,
    ) -> Result<(), String> {
        self.unrestricted("raising a notification")
            .map_err(|error| error.message)?;
        self.notifications
            .raise(key, notification, std::time::Instant::now())
    }

    fn withdraw(&mut self, key: String) -> Result<(), String> {
        self.unrestricted("withdrawing a notification")
            .map_err(|error| error.message)?;
        self.notifications.withdraw(key)
    }

    fn poll(&mut self) -> Vec<bindings::loog::notify::notifications::Event> {
        self.notifications.poll()
    }
}

impl bindings::loog::recent::entries::Host for HostState {
    fn remember(
        &mut self,
        key: String,
        entry: bindings::loog::recent::entries::Entry,
    ) -> Result<(), String> {
        self.unrestricted("changing the recent list")
            .map_err(|error| error.message)?;
        self.recents.remember(key, entry, std::time::Instant::now())
    }

    fn forget(&mut self, key: String) -> Result<(), String> {
        self.unrestricted("changing the recent list")
            .map_err(|error| error.message)?;
        self.recents.forget(key, std::time::Instant::now())
    }

    fn poll(&mut self) -> Vec<bindings::loog::recent::entries::Event> {
        self.recents.poll()
    }
}

impl bindings::loog::service::findings::Host for HostState {
    fn publish(
        &mut self,
        key: String,
        path: String,
        encoding: FindingEncoding,
        items: Vec<Finding>,
    ) -> Result<(), String> {
        self.unrestricted("reporting findings")
            .map_err(|error| error.message)?;
        self.findings.publish(&key, &path, encoding, items)
    }

    fn withdraw(&mut self, key: String) -> Result<(), String> {
        self.unrestricted("reporting findings")
            .map_err(|error| error.message)?;
        self.findings.withdraw(&key)
    }
}

impl bindings::loog::ui::shared::Host for HostState {
    fn publish(&mut self, node: u64, contribution: UiContribution) -> Result<(), String> {
        self.unrestricted("publishing shared UI")
            .map_err(|error| error.message)?;
        self.ui
            .publish_shared(node, contribution)
            .map_err(|error| error.message)
    }
}

impl bindings::loog::ui::tree::Host for HostState {
    fn place(&mut self, node: u64, placement: UiPlacement) -> Result<(), String> {
        self.unrestricted("placing UI nodes")
            .map_err(|error| error.message)?;
        self.ui
            .place(node, placement)
            .map_err(|error| error.message)
    }
}

impl bindings::loog::ui::cursor::Host for HostState {
    fn set(&mut self, node: u64, value: Option<UiCursor>) -> Result<(), String> {
        self.unrestricted("setting a UI node cursor")
            .map_err(|error| error.message)?;
        self.ui
            .set_cursor(node, value)
            .map_err(|error| error.message)
    }
}

impl bindings::loog::ui::style::Host for HostState {
    fn set(&mut self, node: u64, value: Option<UiStyle>) -> Result<(), String> {
        self.unrestricted("styling UI nodes")
            .map_err(|error| error.message)?;
        self.ui
            .set_style(node, value)
            .map_err(|error| error.message)
    }
}

impl bindings::loog::ui::controls::Host for HostState {
    fn set(&mut self, node: u64, value: Option<UiControl>) -> Result<(), String> {
        self.unrestricted("making a control")
            .map_err(|error| error.message)?;
        self.ui
            .set_control(node, value)
            .map_err(|error| error.message)
    }
}

impl bindings::loog::ui::components::Host for HostState {
    fn set(&mut self, node: u64, value: Option<bindings::loog::ui::components::Component>) -> Result<(), String> {
        self.unrestricted("making a component")
            .map_err(|error| error.message)?;
        self.ui
            .set_component(node, value.as_ref().map(|c| (c.name.as_str(), c.props.as_str())))
            .map_err(|error| error.message)
    }

    fn poll(&mut self) -> Vec<crate::ComponentEvent> {
        self.component_events.poll()
    }
}

impl bindings::loog::ui::rows::Host for HostState {
    fn configure(&mut self, node: u64, spec: Option<UiRows>) -> Result<(), String> {
        self.unrestricted("making a windowed list")
            .map_err(|error| error.message)?;
        self.ui.set_rows(node, spec).map_err(|error| error.message)
    }

    fn row(&mut self, node: u64, index: Option<u32>) -> Result<(), String> {
        self.unrestricted("making a windowed list")
            .map_err(|error| error.message)?;
        self.ui.set_row(node, index).map_err(|error| error.message)
    }

    fn poll(&mut self) -> Vec<RowsEvent> {
        self.row_events.poll()
    }
}

impl bindings::loog::ui::scroll::Host for HostState {
    fn configure(&mut self, node: u64, spec: Option<UiScroll>) -> Result<(), String> {
        self.unrestricted("making a scroll area")
            .map_err(|error| error.message)?;
        self.ui
            .set_scroll(node, spec)
            .map_err(|error| error.message)
    }
}

impl bindings::loog::ui::canvas::Host for HostState {
    fn configure(
        &mut self,
        node: u64,
        spec: Option<bindings::loog::ui::canvas::Spec>,
    ) -> Result<(), String> {
        self.unrestricted("making a canvas")
            .map_err(|error| error.message)?;
        self.ui
            .set_canvas(node, spec)
            .map_err(|error| error.message)
    }

    fn present(&mut self, node: u64, bgra: Vec<u8>) -> Result<(), String> {
        self.unrestricted("drawing on a canvas")
            .map_err(|error| error.message)?;
        self.ui.present(node, bgra).map_err(|error| error.message)
    }

    fn poll(&mut self) -> Vec<CanvasEvent> {
        self.canvas_events.poll()
    }
}

impl bindings::loog::tasks::runnables::Host for HostState {
    fn publish(
        &mut self,
        set: String,
        items: Vec<bindings::loog::tasks::runnables::Runnable>,
    ) -> Result<(), String> {
        self.runnables.publish(set, items)
    }

    fn withdraw(&mut self, set: String) {
        self.runnables.withdraw(set);
    }

    fn poll(&mut self) -> Vec<bindings::loog::tasks::runnables::Event> {
        self.runnables.poll()
    }
}

impl bindings::loog::commands::registry::Host for HostState {
    fn execute(&mut self, command: String, args: String) -> Result<u64, String> {
        self.commands.execute(command, args)
    }

    fn cancel(&mut self, call: u64) {
        self.commands.cancel(call);
    }

    fn respond(&mut self, call: u64, outcome: Result<String, String>) {
        self.commands.respond(call, outcome);
    }

    fn poll(&mut self) -> Vec<bindings::loog::commands::registry::Event> {
        self.commands.poll()
    }
}

impl bindings::loog::input::hooks::Host for HostState {
    fn poll(&mut self) -> Vec<bindings::loog::input::hooks::KeyEvent> {
        self.hook_events.poll()
    }
}

impl bindings::loog::editor::write::Host for HostState {
    fn submit(&mut self, request: bindings::loog::editor::write::Request) -> Result<u64, String> {
        self.unrestricted("writing to the document")
            .map_err(|error| error.message)?;
        self.writes.submit(request)
    }

    fn poll(&mut self) -> Vec<bindings::loog::editor::write::Outcome> {
        self.writes.poll()
    }
}

impl bindings::loog::editor::selection::Host for HostState {
    fn acquire(&mut self) -> Option<u64> {
        self.selections.acquire()
    }

    fn release(&mut self, token: u64) {
        self.selections.release(token);
    }

    fn poll(&mut self) -> Vec<SelectionEvent> {
        self.selections.poll()
    }
}

impl bindings::loog::ui::motion::Host for HostState {
    fn animate(&mut self, node: u64, animation: MotionAnimation) -> Result<(), String> {
        self.unrestricted("animating UI nodes")
            .map_err(|error| error.message)?;
        self.ui
            .animate(node, animation)
            .map_err(|error| error.message)
    }
    fn stop(&mut self, node: u64) -> Result<(), String> {
        self.unrestricted("animating UI nodes")
            .map_err(|error| error.message)?;
        self.ui.stop_motion(node).map_err(|error| error.message)
    }
    fn set(&mut self, node: u64, property: MotionProperty, value: f32) -> Result<(), String> {
        self.unrestricted("animating UI nodes")
            .map_err(|error| error.message)?;
        self.ui
            .set_resting(node, property, value)
            .map_err(|error| error.message)
    }
    fn smooth(&mut self, node: u64, smoothing: MotionSmoothing) -> Result<(), String> {
        self.unrestricted("animating UI nodes")
            .map_err(|error| error.message)?;
        self.ui
            .smooth(node, smoothing)
            .map_err(|error| error.message)
    }
}
