//! The notification center in application state: raising, the attention line's
//! position, the bell popover, and running a notification's actions.
//!
//! `NotificationCenter` holds the data. This module decides what the surfaces show
//! and how an `ActionRef` is resolved. It never writes to Output: code that fails
//! writes Output itself and then raises (see docs/architecture/notifications.md).

use crate::domain::action::{ActionRef, Resolution};
use crate::domain::notification_center::{Notification, Raise};
use crate::features::keymap::action::Action;
use crate::features::output::ChannelId;

use super::state::AppState;

/// Application code an action runs, for what an id cannot carry ("retry this
/// operation on this repository"). It lives with its notification and goes with it;
/// extensions cannot register one.
pub type Handler = std::sync::Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Default)]
pub struct Ui {
    /// Handlers by action id, `notification::<id>::<n>`.
    pub handlers: std::collections::HashMap<String, Handler>,
    /// What to tell the raiser when a notification is dismissed, by notification id.
    pub on_dismiss: std::collections::HashMap<u64, Handler>,
    /// Hooks a dismissal queued; whoever ran the update runs them after it.
    pub after: Vec<Handler>,
    pub popover_open: bool,
    /// The row expanded in the popover.
    pub expanded: Option<u64>,
    /// The notification the attention line shows, while it still needs an answer.
    pub shown: Option<u64>,
    /// `Details` is open above the line; the line stays on its notification.
    pub details_open: bool,
    /// The pointer is over the line, so it must not change under it.
    pub line_hovered: bool,
    /// The first popover row shown; older rows are reached by scrolling.
    pub scroll: usize,
}

/// What an action does once resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    ShowOutput(ChannelId),
    Keymap(Action),
    Handler(String),
}

/// Resolves by namespace. A new kind of action is a new arm here, not a change to
/// the notification model.
pub fn resolve(action: &ActionRef) -> Resolution<Resolved> {
    match action.namespace() {
        "output" if action.id == "output::Show" => match std::str::from_utf8(&action.args) {
            Ok(channel) if !channel.is_empty() => {
                Resolution::Run(Resolved::ShowOutput(ChannelId::new(channel)))
            }
            _ => Resolution::Unavailable("No Output channel was named".into()),
        },
        "workspace" => match Action::from_json(&serde_json::Value::String(action.id.clone())) {
            Ok(keymap) => Resolution::Run(Resolved::Keymap(keymap)),
            Err(_) => Resolution::Unavailable(format!("Unknown action {}", action.id)),
        },
        _ => Resolution::Unavailable(format!("Unknown action {}", action.id)),
    }
}

/// Resolves with the registered handlers in view: an ephemeral id is available only
/// while its notification holds the handler.
pub fn resolve_in(ui: &Ui, action: &ActionRef) -> Resolution<Resolved> {
    if action.namespace() == "notification" {
        return if ui.handlers.contains_key(&action.id) {
            Resolution::Run(Resolved::Handler(action.id.clone()))
        } else {
            Resolution::Unavailable("No longer available".into())
        };
    }
    resolve(action)
}

/// `Show in Output` for a channel the caller wrote.
pub fn show_in_output(channel: &ChannelId) -> ActionRef {
    ActionRef::new("output::Show", "Show in Output").with_args(channel.0.as_bytes().to_vec())
}

/// A failure notification for text already written to `channel`: the first line is the
/// summary, the whole text the details, and `Show in Output` the one action.
pub fn failure(source: &str, channel: &ChannelId, title: impl Into<String>, text: &str) -> Raise {
    use crate::domain::notification_center::Severity;
    // Titles are fixed sentences; one without a translation shows as written.
    let title = title.into();
    Raise::new(
        "app",
        source,
        Severity::Error,
        crate::features::localization::tr_dynamic(&title),
    )
    .summary(text.lines().next().unwrap_or_default())
        .details(text)
        .action(show_in_output(channel).default_action())
}

/// Runs the default action of the notification on the attention line. A handler runs
/// after the update, so it may update the state itself. False when nothing is there.
pub fn run_default(state: &crate::app::context::AppContext) -> bool {
    let mut handler = None;
    let mut hooks = Vec::new();
    let mut ran = false;
    state.update(|app| {
        let Some((id, index)) = app.attention_current().and_then(|n| {
            let index = n
                .actions
                .iter()
                .position(|a| a.role == crate::domain::action::Role::Default)
                .or(if n.actions.is_empty() { None } else { Some(0) })?;
            Some((n.id, index))
        }) else {
            return;
        };
        ran = true;
        handler = app.run_notification_action(id, index);
        hooks = app.take_notification_hooks();
    });
    for hook in hooks {
        hook();
    }
    if let Some(handler) = handler {
        handler();
    }
    ran
}

/// Dismisses the notification on the attention line, then tells its raiser.
pub fn dismiss_current(state: &crate::app::context::AppContext) -> bool {
    let mut hooks = Vec::new();
    let mut ran = false;
    state.update(|app| {
        if let Some(id) = app.attention_current().map(|n| n.id) {
            ran = true;
            app.dismiss_notification(id);
            hooks = app.take_notification_hooks();
        }
    });
    for hook in hooks {
        hook();
    }
    ran
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

impl AppState {
    /// Raises a notification. A new one needing an answer takes the attention line,
    /// unless the person has `Details` open.
    pub fn notify(&mut self, raise: Raise) -> u64 {
        let id = self.chrome.notifications.raise(raise, now_ms());
        let needs_answer = self
            .chrome
            .notifications
            .get(id)
            .is_some_and(Notification::needs_answer);
        let ui = &mut self.chrome.notification_ui;
        if needs_answer && !ui.details_open && !ui.line_hovered {
            ui.shown = Some(id);
        }
        id
    }

    /// Raises a notification whose first actions run application code. The handlers
    /// are registered under ids of the form `notification::<id>::<n>` and removed with
    /// the notification. A repeat replaces them with the newest raise's.
    pub fn notify_with(&mut self, raise: Raise, handlers: Vec<(String, Handler)>) -> u64 {
        self.notify_owned(raise, handlers, None)
    }

    /// `notify_with`, and `on_dismiss` runs if the person dismisses it.
    pub fn notify_owned(
        &mut self,
        raise: Raise,
        handlers: Vec<(String, Handler)>,
        on_dismiss: Option<Handler>,
    ) -> u64 {
        let others = raise.actions.clone();
        let id = self.notify(raise);
        self.install_handlers(id, handlers, others);
        // `notify` judged it before its actions were set; its own actions make it need an answer.
        let ui = &mut self.chrome.notification_ui;
        if !ui.details_open && !ui.line_hovered {
            ui.shown = Some(id);
        }
        if let Some(hook) = on_dismiss {
            self.chrome.notification_ui.on_dismiss.insert(id, hook);
        }
        self.prune_handlers();
        id
    }

    /// Gives the notification `owner`/`key` application actions in place of what it had,
    /// and puts it on the attention line. It is not a repeat: the count and the order
    /// stay as they are. For a step that was waiting for the one before it.
    pub fn enable_notification_actions(
        &mut self,
        owner: &str,
        key: &str,
        handlers: Vec<(String, Handler)>,
    ) {
        let Some(n) = self
            .chrome
            .notifications
            .all()
            .iter()
            .find(|n| n.owner == owner && n.key.as_deref() == Some(key))
        else {
            return;
        };
        let (id, others) = (n.id, n.actions.clone());
        // What it carried stays, except the earlier ephemeral actions and the placeholder
        // that stood in for these, which did not resolve.
        let ui = &self.chrome.notification_ui;
        let others = others
            .into_iter()
            .filter(|a| {
                !a.id.starts_with("notification::")
                    && !matches!(resolve_in(ui, a), Resolution::Unavailable(_))
            })
            .collect();
        self.install_handlers(id, handlers, others);
        let ui = &mut self.chrome.notification_ui;
        if !ui.details_open && !ui.line_hovered {
            ui.shown = Some(id);
        }
    }

    /// Registers `handlers` under `notification::<id>::<n>`, replacing earlier ones, and
    /// sets the notification's actions: the handlers first, then `others` as secondary.
    fn install_handlers(
        &mut self,
        id: u64,
        handlers: Vec<(String, Handler)>,
        others: Vec<ActionRef>,
    ) {
        let prefix = format!("notification::{id}::");
        self.chrome
            .notification_ui
            .handlers
            .retain(|k, _| !k.starts_with(&prefix));
        let mut actions = Vec::new();
        for (n, (label, handler)) in handlers.into_iter().enumerate() {
            let action_id = format!("{prefix}{n}");
            self.chrome
                .notification_ui
                .handlers
                .insert(action_id.clone(), handler);
            let action = ActionRef::new(action_id, label);
            actions.push(if n == 0 {
                action.default_action()
            } else {
                action
            });
        }
        actions.extend(others.into_iter().map(|mut a| {
            a.role = crate::domain::action::Role::Secondary;
            a
        }));
        self.chrome.notifications.set_actions(id, actions);
    }

    /// Drops handlers whose notification is gone.
    fn prune_handlers(&mut self) {
        let center = &self.chrome.notifications;
        self.chrome
            .notification_ui
            .on_dismiss
            .retain(|id, _| center.get(*id).is_some());
        let center = &self.chrome.notifications;
        self.chrome.notification_ui.handlers.retain(|key, _| {
            key.split("::")
                .nth(1)
                .and_then(|id| id.parse::<u64>().ok())
                .is_some_and(|id| center.get(id).is_some())
        });
    }

    /// Records a failure in the application channel `source` and raises a
    /// notification with the same text: the one place a caller does both. The
    /// notification layer itself never writes Output.
    pub fn report_failure(
        &mut self,
        source: &str,
        source_title: &str,
        title: impl Into<String>,
        text: impl Into<String>,
    ) -> u64 {
        let text = crate::features::output::source_error(source, source_title, text);
        let channel = ChannelId::new(format!("app:{source}"));
        self.notify(failure(source_title, &channel, title, &text))
    }

    /// The same for an extension's failure, written to that extension's channel.
    pub fn report_extension_failure(
        &mut self,
        extension: &str,
        title: impl Into<String>,
        text: impl Into<String>,
    ) -> u64 {
        let text = crate::features::output::extension_error(extension, text);
        let channel = crate::features::output::extension_channel(extension);
        self.notify(failure(extension, &channel, title, &text))
    }

    /// The raiser withdrew the notification under `key`.
    pub fn withdraw_notification(&mut self, owner: &str, key: &str) {
        self.chrome.notifications.withdraw(owner, key);
        self.settle_after_removal();
    }

    /// Everything an owner raised goes, for example when an extension stops.
    pub fn withdraw_owner(&mut self, owner: &str) {
        let keys: Vec<String> = self
            .chrome
            .notifications
            .all()
            .iter()
            .filter(|n| n.owner == owner)
            .filter_map(|n| n.key.clone())
            .collect();
        for key in keys {
            self.chrome.notifications.withdraw(owner, &key);
        }
        self.settle_after_removal();
    }

    fn settle_after_removal(&mut self) {
        self.prune_handlers();
        let ui = &mut self.chrome.notification_ui;
        let center = &self.chrome.notifications;
        if ui.shown.is_some_and(|id| center.get(id).is_none()) {
            ui.shown = None;
            ui.details_open = false;
        }
        if ui.expanded.is_some_and(|id| center.get(id).is_none()) {
            ui.expanded = None;
        }
        if center.all().is_empty() {
            ui.popover_open = false;
        }
    }

    /// Hooks queued by dismissals, to run once the update is over.
    pub fn take_notification_hooks(&mut self) -> Vec<Handler> {
        std::mem::take(&mut self.chrome.notification_ui.after)
    }

    /// The notification on the attention line.
    pub fn attention_current(&self) -> Option<&Notification> {
        let center = &self.chrome.notifications;
        self.chrome
            .notification_ui
            .shown
            .and_then(|id| center.get(id))
            .filter(|n| n.needs_answer())
            .or_else(|| center.attention().next())
    }

    /// Moves along the attention order; wraps at both ends.
    pub fn attention_step(&mut self, forward: bool) {
        let ids: Vec<u64> = self
            .chrome
            .notifications
            .attention()
            .map(|n| n.id)
            .collect();
        let Some(current) = self.attention_current().map(|n| n.id) else {
            return;
        };
        let at = ids.iter().position(|id| *id == current).unwrap_or(0);
        let next = if forward {
            (at + 1) % ids.len()
        } else {
            (at + ids.len() - 1) % ids.len()
        };
        self.chrome.notification_ui.shown = Some(ids[next]);
        self.chrome.notification_ui.details_open = false;
        self.chrome.notifications.mark_read(ids[next]);
    }

    pub fn dismiss_notification(&mut self, id: u64) {
        if self.chrome.notifications.dismiss(id)
            && let Some(hook) = self.chrome.notification_ui.on_dismiss.remove(&id)
        {
            self.chrome.notification_ui.after.push(hook);
        }
        self.prune_handlers();
        let ui = &mut self.chrome.notification_ui;
        if ui.expanded == Some(id) {
            ui.expanded = None;
        }
        if ui.shown == Some(id) {
            ui.shown = None;
            ui.details_open = false;
        }
        if self.chrome.notifications.all().is_empty() {
            ui.popover_open = false;
        }
    }

    pub fn close_notifications(&mut self) {
        let ui = &mut self.chrome.notification_ui;
        ui.popover_open = false;
        ui.expanded = None;
        ui.scroll = 0;
    }

    /// With nothing in the history there is nothing to open: the bell stays quiet.
    pub fn toggle_notifications(&mut self) {
        if self.chrome.notifications.all().is_empty() {
            self.close_notifications();
            return;
        }
        let ui = &mut self.chrome.notification_ui;
        ui.popover_open = !ui.popover_open;
        if !ui.popover_open {
            ui.expanded = None;
            ui.scroll = 0;
        }
    }

    /// Expands a row in the popover, or folds it again; opening reads it.
    pub fn expand_notification(&mut self, id: u64) {
        let ui = &mut self.chrome.notification_ui;
        ui.expanded = if ui.expanded == Some(id) {
            None
        } else {
            Some(id)
        };
        if ui.expanded.is_some() {
            self.chrome.notifications.mark_read(id);
        }
    }

    /// `Details` on the attention line opens the same expanded row in the popover.
    pub fn open_notification_details(&mut self, id: u64) {
        let ui = &mut self.chrome.notification_ui;
        ui.popover_open = true;
        ui.expanded = Some(id);
        ui.details_open = true;
        ui.shown = Some(id);
        self.chrome.notifications.mark_read(id);
    }

    /// Scrolls the popover by whole rows, newest at the top.
    pub fn scroll_notifications(&mut self, rows: isize) {
        let last = self.chrome.notifications.all().len().saturating_sub(1);
        let ui = &mut self.chrome.notification_ui;
        ui.scroll = ui.scroll.saturating_add_signed(rows).min(last);
    }

    /// Copies the full text of a notification.
    pub fn copy_notification_details(&mut self, id: u64) {
        let Some(text) = self.chrome.notifications.get(id).map(|n| n.details.clone()) else {
            return;
        };
        if let Err(error) = lgui::services::clipboard::write_text(&text) {
            self.show_error(format!("Clipboard: {error}"));
        }
    }

    pub fn close_notification_details(&mut self) {
        self.chrome.notification_ui.details_open = false;
    }

    /// Runs action `index` of a notification. An unavailable action does nothing:
    /// the surface already shows it disabled with the reason.
    pub fn run_notification_action(&mut self, id: u64, index: usize) -> Option<Handler> {
        let action = self
            .chrome
            .notifications
            .get(id)
            .and_then(|n| n.actions.get(index))
            .cloned()?;
        self.chrome.notifications.mark_read(id);
        match resolve_in(&self.chrome.notification_ui, &action) {
            Resolution::Run(Resolved::ShowOutput(channel)) => {
                self.log_panel.channel = Some(channel);
                if self.log_panel_visible() != Some(crate::ui::terminal::state::PanelTab::Output) {
                    self.toggle_log_panel(crate::ui::terminal::state::PanelTab::Output);
                }
            }
            Resolution::Run(Resolved::Keymap(keymap)) => self.apply(keymap),
            Resolution::Run(Resolved::Handler(key)) => {
                return self.chrome.notification_ui.handlers.get(&key).cloned();
            }
            Resolution::Unavailable(_) => {}
        }
        None
    }

    /// Whether the line is drawn: something needs an answer. It is drawn over the
    /// bottom of the content at any window height, so it never moves the layout.
    pub fn attention_line_visible(&self) -> bool {
        self.chrome.notifications.attention().next().is_some()
    }
}

// ---- Projections for the views -------------------------------------------

fn age(last: u64, now: u64) -> String {
    let seconds = now.saturating_sub(last) / 1000;
    match seconds {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m", seconds / 60),
        3600..=86_399 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86_400),
    }
}

fn item(ui: &Ui, n: &Notification, now: u64) -> crate::ui::notifications::Item {
    use crate::domain::notification_center::{Progress, ReadState};
    crate::ui::notifications::Item {
        id: n.id,
        severity: n.severity,
        title: n.title.clone(),
        count: n.count,
        summary: n.summary.clone(),
        details: n.details.clone(),
        source: n.source.clone(),
        age: age(n.last, now),
        unread: n.state == ReadState::Unread,
        actions: n
            .actions
            .iter()
            .map(|a| crate::ui::notifications::ActionView {
                label: a.label.clone(),
                unavailable: match resolve_in(ui, a) {
                    Resolution::Unavailable(reason) => Some(reason),
                    Resolution::Run(_) => None,
                },
            })
            .collect(),
        progress: n.progress.map(|p| match p {
            Progress::Percent(v) => Some(v),
            Progress::Indeterminate => None,
        }),
    }
}

impl AppState {
    pub fn notification_line_frame(&self) -> Option<crate::ui::notifications::LineFrame> {
        let current = self.attention_current()?;
        let ids: Vec<u64> = self
            .chrome
            .notifications
            .attention()
            .map(|n| n.id)
            .collect();
        let at = ids.iter().position(|id| *id == current.id).unwrap_or(0) + 1;
        Some(crate::ui::notifications::LineFrame {
            item: item(&self.chrome.notification_ui, current, now_ms()),
            place: (at, ids.len()),
            details_open: self.chrome.notification_ui.details_open,
        })
    }

    /// The bell exists only while the history has something to open.
    pub fn notification_bell_visible(&self) -> bool {
        !self.chrome.notifications.all().is_empty()
    }

    pub fn notification_bell_frame(&self) -> crate::ui::notifications::BellFrame {
        crate::ui::notifications::BellFrame {
            unread: self.chrome.notifications.unread_count(),
            unread_error: self.chrome.notifications.has_unread_error(),
            open: self.chrome.notification_ui.popover_open,
        }
    }

    pub fn notification_popover_frame(&self) -> Option<crate::ui::notifications::PopoverFrame> {
        let ui = &self.chrome.notification_ui;
        (ui.popover_open && self.notification_bell_visible()).then(|| {
            let now = now_ms();
            crate::ui::notifications::PopoverFrame {
                items: self
                    .chrome
                    .notifications
                    .all()
                    .iter()
                    .map(|n| item(ui, n, now))
                    .collect(),
                expanded: ui.expanded,
                scroll: ui.scroll,
            }
        })
    }

    /// Carries out what a press on a notification surface asked for.
    pub fn notification_command(
        &mut self,
        command: crate::ui::notifications::Command,
    ) -> Vec<Handler> {
        use crate::ui::notifications::Command;
        match command {
            Command::Dismiss(id) => self.dismiss_notification(id),
            Command::Step(forward) => self.attention_step(forward),
            Command::Details(id) => self.open_notification_details(id),
            Command::CloseDetails => self.close_notification_details(),
            Command::Run(id, index) => {
                let mut hooks: Vec<Handler> = self
                    .run_notification_action(id, index)
                    .into_iter()
                    .collect();
                hooks.extend(self.take_notification_hooks());
                return hooks;
            }
            Command::ToggleBell => self.toggle_notifications(),
            Command::CloseBell => self.close_notifications(),
            Command::Expand(id) => self.expand_notification(id),
            Command::Scroll(rows) => self.scroll_notifications(rows),
            Command::Copy(id) => self.copy_notification_details(id),
        }
        self.take_notification_hooks()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::notification_center::Severity;

    fn failure(title: &str) -> Raise {
        Raise::new("app", "Git", Severity::Error, title)
            .action(show_in_output(&ChannelId::new("app:git")))
    }

    #[test]
    fn a_failure_keeps_the_whole_text_and_offers_the_channel() {
        let raise = super::failure(
            "Git",
            &ChannelId::new("app:git"),
            "Pull failed",
            "first\nsecond",
        );
        assert_eq!(
            (raise.summary.as_str(), raise.details.as_str()),
            ("first", "first\nsecond")
        );
        assert_eq!(raise.actions.len(), 1);
    }

    #[test]
    fn ages_read_as_now_minutes_hours_days() {
        assert_eq!(age(0, 30_000), "now");
        assert_eq!(age(0, 120_000), "2m");
        assert_eq!(age(0, 7_300_000), "2h");
        assert_eq!(age(0, 200_000_000), "2d");
    }

    #[test]
    fn output_show_resolves_to_its_channel_and_unknown_ids_are_unavailable() {
        let channel = ChannelId::new("app:git");
        assert_eq!(
            resolve(&show_in_output(&channel)),
            Resolution::Run(Resolved::ShowOutput(channel))
        );
        assert!(matches!(
            resolve(&ActionRef::new("nobody::Home", "x")),
            Resolution::Unavailable(_)
        ));
        assert!(matches!(
            resolve(&ActionRef::new("output::Show", "x")),
            Resolution::Unavailable(_)
        ));
        assert!(matches!(
            resolve(&ActionRef::new("workspace::ToggleOutput", "x")),
            Resolution::Run(Resolved::Keymap(Action::ToggleOutput))
        ));
    }

    #[test]
    fn a_new_notification_takes_the_line_unless_details_are_open() {
        let mut app = AppState::new();
        let first = app.notify(failure("one"));
        assert_eq!(app.attention_current().unwrap().id, first);
        let second = app.notify(failure("two"));
        assert_eq!(app.attention_current().unwrap().id, second);
        app.open_notification_details(second);
        let third = app.notify(failure("three"));
        assert_eq!(app.attention_current().unwrap().id, second);
        assert_ne!(second, third);
        app.close_notification_details();
        app.notify(failure("four"));
        assert_eq!(app.attention_current().unwrap().title, "four");
    }

    #[test]
    fn stepping_walks_the_attention_order_and_wraps() {
        let mut app = AppState::new();
        app.notify(failure("a"));
        app.notify(failure("b"));
        assert_eq!(app.attention_current().unwrap().title, "b");
        app.attention_step(true);
        assert_eq!(app.attention_current().unwrap().title, "a");
        app.attention_step(true);
        assert_eq!(app.attention_current().unwrap().title, "b");
        app.attention_step(false);
        assert_eq!(app.attention_current().unwrap().title, "a");
    }

    #[test]
    fn dismissing_the_shown_notification_moves_the_line_on() {
        let mut app = AppState::new();
        app.notify(failure("a"));
        let b = app.notify(failure("b"));
        app.dismiss_notification(b);
        assert_eq!(app.attention_current().unwrap().title, "a");
        let a = app.attention_current().unwrap().id;
        app.dismiss_notification(a);
        assert!(app.attention_current().is_none());
    }

    #[test]
    fn a_hovered_line_keeps_its_notification() {
        let mut app = AppState::new();
        let first = app.notify(failure("one"));
        app.chrome.notification_ui.line_hovered = true;
        app.notify(failure("two"));
        assert_eq!(app.attention_current().unwrap().id, first);
        app.chrome.notification_ui.line_hovered = false;
        app.notify(failure("three"));
        assert_eq!(app.attention_current().unwrap().title, "three");
    }

    #[test]
    fn scrolling_stays_within_the_rows_and_resets_on_close() {
        let mut app = AppState::new();
        for n in 0..5 {
            app.notify(failure(&format!("n{n}")));
        }
        app.toggle_notifications();
        app.scroll_notifications(99);
        assert_eq!(app.chrome.notification_ui.scroll, 4);
        app.scroll_notifications(-99);
        assert_eq!(app.chrome.notification_ui.scroll, 0);
        app.scroll_notifications(2);
        app.toggle_notifications();
        assert_eq!(app.chrome.notification_ui.scroll, 0);
    }

    fn counter() -> (Handler, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = count.clone();
        let handler: Handler = std::sync::Arc::new(move || {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        (handler, count)
    }

    #[test]
    fn a_handler_action_runs_after_the_update_and_goes_with_its_notification() {
        let mut app = AppState::new();
        let (retry, ran) = counter();
        let id = app.notify_with(failure("a"), vec![("Retry".into(), retry)]);
        let first = app.chrome.notifications.get(id).unwrap().actions[0].clone();
        assert_eq!(
            (first.label.as_str(), first.role),
            ("Retry", crate::domain::action::Role::Default)
        );
        // The Output action stays, after the handler, as a secondary action.
        assert_eq!(app.chrome.notifications.get(id).unwrap().actions.len(), 2);
        let handler = app
            .run_notification_action(id, 0)
            .expect("a handler to run");
        handler();
        assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 1);

        app.dismiss_notification(id);
        assert!(app.chrome.notification_ui.handlers.is_empty());
        assert!(matches!(
            resolve_in(&app.chrome.notification_ui, &first),
            Resolution::Unavailable(_)
        ));
    }

    #[test]
    fn a_repeat_replaces_the_handlers_instead_of_piling_them_up() {
        let mut app = AppState::new();
        let (first, _) = counter();
        let (second, ran) = counter();
        let a = app.notify_with(failure("a"), vec![("Retry".into(), first)]);
        let b = app.notify_with(failure("a"), vec![("Retry".into(), second)]);
        assert_eq!(a, b);
        assert_eq!(app.chrome.notification_ui.handlers.len(), 1);
        app.run_notification_action(a, 0).unwrap()();
        assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn dismissing_tells_the_raiser_once_and_withdrawing_does_not() {
        let mut app = AppState::new();
        let (hook, told) = counter();
        let id = app.notify_owned(failure("a"), Vec::new(), Some(hook));
        app.dismiss_notification(id);
        let hooks = app.take_notification_hooks();
        assert_eq!(hooks.len(), 1);
        hooks[0]();
        assert_eq!(told.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(app.take_notification_hooks().is_empty());

        let (hook, told) = counter();
        let owned = Raise::new("ext.a", "Tools", Severity::Error, "x").key("k");
        app.notify_owned(owned, Vec::new(), Some(hook));
        app.withdraw_notification("ext.a", "k");
        assert!(app.take_notification_hooks().is_empty());
        assert_eq!(told.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(app.chrome.notification_ui.on_dismiss.is_empty());
    }

    #[test]
    fn withdrawing_an_owner_removes_only_its_notifications_and_moves_the_line() {
        let mut app = AppState::new();
        app.notify(failure("app one"));
        let ext = |key: &str| {
            Raise::new("ext.a", "Tools", Severity::Error, format!("ext {key}"))
                .key(key)
                .action(show_in_output(&ChannelId::new("ext:ext.a")))
        };
        app.notify(ext("a"));
        app.notify(ext("b"));
        assert_eq!(app.attention_current().unwrap().title, "ext b");
        app.withdraw_owner("ext.a");
        assert_eq!(app.chrome.notifications.all().len(), 1);
        assert_eq!(app.attention_current().unwrap().title, "app one");
        assert_eq!(app.chrome.notification_ui.shown, None);
    }

    #[test]
    fn closing_from_outside_resets_the_popover() {
        let mut app = AppState::new();
        let id = app.notify(failure("a"));
        app.toggle_notifications();
        app.expand_notification(id);
        app.notification_command(crate::ui::notifications::Command::CloseBell);
        let ui = &app.chrome.notification_ui;
        assert!(!ui.popover_open && ui.expanded.is_none() && ui.scroll == 0);
    }

    #[test]
    fn a_waiting_step_gets_its_actions_in_place() {
        let mut app = AppState::new();
        // A step raised before it can run: its action resolves to nothing, so it is disabled.
        app.notify(
            Raise::new("app", "Git", Severity::Info, "two")
                .key("k2")
                .action(ActionRef::new("git::Later", "Do it").default_action()),
        );
        let first: Handler = std::sync::Arc::new(|| {});
        app.notify_with(
            Raise::new("app", "Git", Severity::Warning, "one").key("k1"),
            vec![("Go".to_owned(), first)],
        );
        // The first raised last, so it is first in order and on the line.
        assert_eq!(app.attention_current().unwrap().title, "one");
        assert_eq!(app.chrome.notifications.all()[1].title, "two");
        assert!(matches!(
            resolve_in(
                &app.chrome.notification_ui,
                &app.chrome.notifications.all()[1].actions[0]
            ),
            Resolution::Unavailable(_)
        ));

        let second: Handler = std::sync::Arc::new(|| {});
        app.enable_notification_actions("app", "k2", vec![("Do it".to_owned(), second)]);
        let n = &app.chrome.notifications.all()[1];
        // Not a repeat: same place, same count, one action that now runs.
        assert_eq!((n.title.as_str(), n.count, n.actions.len()), ("two", 1, 1));
        assert!(matches!(
            resolve_in(&app.chrome.notification_ui, &n.actions[0]),
            Resolution::Run(_)
        ));
        assert_eq!(app.attention_current().unwrap().title, "two");
    }

    #[test]
    fn an_empty_history_has_no_bell_and_no_popover() {
        let mut app = AppState::new();
        assert!(!app.notification_bell_visible());
        app.toggle_notifications();
        assert!(!app.chrome.notification_ui.popover_open);
        assert!(app.notification_popover_frame().is_none());
        app.notify(failure("a"));
        assert!(app.notification_bell_visible());
    }

    #[test]
    fn expanding_a_row_reads_it_and_toggles() {
        let mut app = AppState::new();
        let id = app.notify(failure("a"));
        assert_eq!(app.chrome.notifications.unread_count(), 1);
        app.expand_notification(id);
        assert_eq!(app.chrome.notifications.unread_count(), 0);
        app.expand_notification(id);
        assert_eq!(app.chrome.notification_ui.expanded, None);
    }

    #[test]
    fn running_show_in_output_opens_that_channel() {
        let mut app = AppState::new();
        let id = app.notify(failure("a"));
        app.run_notification_action(id, 0);
        assert_eq!(app.log_panel.channel, Some(ChannelId::new("app:git")));
        assert_eq!(
            app.log_panel_visible(),
            Some(crate::ui::terminal::state::PanelTab::Output)
        );
    }

    #[test]
    fn the_line_folds_when_the_editor_would_get_too_short() {
        let mut app = AppState::new();
        app.notify(failure("a"));
        assert!(app.attention_line_visible());
        app.chrome
            .notifications
            .dismiss(app.attention_current().unwrap().id);
        assert!(!app.attention_line_visible());
    }
}
