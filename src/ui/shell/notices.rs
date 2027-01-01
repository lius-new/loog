//! Notifications: the bell at the right end of the status bar, the history it
//! opens and the line above the status bar for what needs an answer. The data
//! and its rules are `domain::notification_center`; see
//! `docs/architecture/notifications.md`.

use super::controls::{link, marked_face, quiet, styled_face};
use super::git_panel::GitAct;
use crate::features::git::types::PullMode;
use super::{dock::Dock, Command, Hit, Shell, Sync};
use crate::app::notifications::{Handler, Notice};
use crate::domain::action::{ActionRef, Role as ActionRole};
use crate::domain::notification_center::{
    Notification, NotificationCenter, Progress, Raise, ReadState, Severity,
};
use crate::features::keys::actions::Action;
use crate::features::localization::{tr, tr_with};
use crate::features::output::ChannelId;
use crate::ui::icons;
use crate::ui::kit::text_top;
use crate::ui::theme::{c, STATUS_H, TITLE_H};
use loog_render::{Canvas, Color, Font, Key, Rect, Role};
use loog_ui::core::{id, part, Behaviour, Node, Ui};
use loog_ui::motion::{channel, MOVE};
use loog_ui::surfaces::floating_panel;
use loog_ui::display::{accordion_item, item_height};
use loog_ui::forms::{mark_button, ButtonStyle, Size};
use std::collections::HashMap;

/// Height of the line above the status bar.
pub(super) const LINE_H: f32 = 28.0;
/// Room the bell takes at the right end of the status bar.
pub(super) const BELL_W: f32 = 28.0;
const PANEL_W: f32 = 380.0;
const HEADER_H: f32 = 32.0;
const ROW_H: f32 = 32.0;
const PAD: f32 = 12.0;
const GAP: f32 = 10.0;
const TEXT: f32 = 12.0;
const SMALL: f32 = 11.0;
const DETAIL_LINES: usize = 6;
const DETAIL_STEP: f32 = 16.0;

/// What a press on a notification surface asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoticeHit {
    Bell,
    /// Blank parts of the history and of the line, which take the press.
    Panel,
    Line,
    Close,
    Row(u64),
    Run(u64, usize),
    Copy(u64),
    Dismiss(u64),
    Details(u64),
    HideDetails,
    Step(bool),
}

#[derive(Default)]
pub(crate) struct Notices {
    pub(crate) center: NotificationCenter,
    /// What actions of the form `notification::<id>::<n>` run.
    handlers: HashMap<String, Handler>,
    /// What to tell the raiser of a notification the person dismisses.
    on_dismiss: HashMap<u64, Handler>,
    pub(crate) open: bool,
    /// The row open in the history.
    pub(crate) expanded: Option<u64>,
    /// The panel is on screen, open or on its way out.
    drawn: bool,
    /// What the line showed last, with the ones it counted, for it to leave
    /// with.
    said: Option<(Notification, Vec<u64>)>,
    /// The notification the line shows, while it still needs an answer.
    shown: Option<u64>,
    /// `Details` of the line is open; the line stays on its notification.
    details_open: bool,
    scroll: f32,
    /// Where the history and the line were drawn last.
    panel: Option<Rect>,
    line: Option<Rect>,
}

/// What an action does.
enum Resolved {
    Output(ChannelId),
    Keymap(Action),
    Git(Sync),
    /// Takes back the operation of this number.
    Undo(u64),
    /// A way round a refused pull or push, in the repository at the path.
    WayRound(GitAct),
    Handler(Handler),
}

/// What `way` asks for: the way, and on the next line its repository.
fn way_round(way: &str) -> Option<GitAct> {
    let (way, root) = way.split_once('\n')?;
    let act = match way {
        "aside" => GitAct::PullAside,
        "merge" => GitAct::Pull(PullMode::Merge),
        "rebase" => GitAct::Pull(PullMode::Rebase),
        "force" => GitAct::AskForcePush,
        "pull-push" => GitAct::PullThenPush,
        _ => return None,
    };
    Some(GitAct::In(root.into(), Box::new(act)))
}

impl Notices {
    /// Resolves by namespace; `None` is an action that cannot run any more.
    fn resolve(&self, action: &ActionRef) -> Option<Resolved> {
        match action.namespace() {
            "notification" => self.handlers.get(&action.id).cloned().map(Resolved::Handler),
            "output" => std::str::from_utf8(&action.args)
                .ok()
                .filter(|channel| !channel.is_empty())
                .map(|channel| Resolved::Output(ChannelId::new(channel))),
            "git" => match action.args.as_slice() {
                b"fetch" => Some(Resolved::Git(Sync::Fetch)),
                b"pull" => Some(Resolved::Git(Sync::Pull)),
                b"push" => Some(Resolved::Git(Sync::Push)),
                args => {
                    let args = std::str::from_utf8(args).ok()?;
                    match args.strip_prefix("way ") {
                        Some(way) => way_round(way).map(Resolved::WayRound),
                        None => args.strip_prefix("undo ")?.parse().ok().map(Resolved::Undo),
                    }
                }
            },
            _ => Action::from_name(&action.id).ok().map(Resolved::Keymap),
        }
    }

    /// The notification on the line.
    pub(crate) fn current(&self) -> Option<&Notification> {
        self.shown
            .and_then(|id| self.center.get(id))
            .filter(|n| n.needs_answer())
            .or_else(|| self.center.attention().next())
    }

    /// Raises a notification whose first actions run application code. A new
    /// one that needs an answer takes the line, unless its details are open or
    /// the pointer is on it.
    fn raise(
        &mut self,
        raise: Raise,
        handlers: Vec<(String, Handler)>,
        dismissed: Option<Handler>,
        held: bool,
    ) {
        let others = raise.actions.clone();
        let now = now_ms();
        let number = self.center.raise(raise, now);
        let prefix = format!("notification::{number}::");
        self.handlers.retain(|key, _| !key.starts_with(&prefix));
        if !handlers.is_empty() {
            let mut actions = Vec::new();
            for (n, (label, handler)) in handlers.into_iter().enumerate() {
                let key = format!("{prefix}{n}");
                self.handlers.insert(key.clone(), handler);
                let action = ActionRef::new(key, label);
                actions.push(if n == 0 { action.default_action() } else { action });
            }
            actions.extend(others.into_iter().map(|mut action| {
                action.role = ActionRole::Secondary;
                action
            }));
            self.center.set_actions(number, actions);
        }
        if let Some(dismissed) = dismissed {
            self.on_dismiss.insert(number, dismissed);
        }
        let waits = self.center.get(number).is_some_and(Notification::needs_answer);
        if waits && !self.details_open && !held {
            self.shown = Some(number);
        }
        self.settle();
    }

    /// Lets go of what belonged to notifications that are gone.
    fn settle(&mut self) {
        let center = &self.center;
        self.on_dismiss.retain(|id, _| center.get(*id).is_some());
        self.handlers.retain(|key, _| {
            let number = key.split("::").nth(1).and_then(|n| n.parse().ok());
            number.is_some_and(|number| center.get(number).is_some())
        });
        if self.shown.is_some_and(|id| center.get(id).is_none()) {
            (self.shown, self.details_open) = (None, false);
        }
        if self.expanded.is_some_and(|id| center.get(id).is_none()) {
            self.expanded = None;
        }
        if center.all().is_empty() {
            self.open = false;
        }
    }

    /// Removes it, and returns what its raiser wants to be told.
    fn dismiss(&mut self, number: u64) -> Option<Handler> {
        let told = self.center.dismiss(number).then(|| self.on_dismiss.remove(&number)).flatten();
        self.settle();
        told
    }

    pub(crate) fn close(&mut self) {
        // What was open in it stays until it has gone, so that it leaves as it was.
        self.open = false;
    }

    /// With nothing in the history there is nothing to open.
    pub(crate) fn toggle(&mut self) {
        if self.open || self.center.all().is_empty() {
            self.close();
        } else {
            self.open = true;
        }
    }

    fn step(&mut self, forward: bool) {
        let ids: Vec<u64> = self.center.attention().map(|n| n.id).collect();
        let Some(current) = self.current().map(|n| n.id) else { return };
        let at = ids.iter().position(|id| *id == current).unwrap_or(0);
        let next = ids[(at + if forward { 1 } else { ids.len() - 1 }) % ids.len()];
        (self.shown, self.details_open) = (Some(next), false);
        self.center.mark_read(next);
    }

    pub(crate) fn covers(&self, x: f32, y: f32) -> bool {
        let on = |area: Option<Rect>| area.is_some_and(|r| r.contains(x, y));
        self.open && on(self.panel)
    }

    pub(crate) fn scroll_by(&mut self, by: f32) {
        self.scroll = (self.scroll + by).max(0.0);
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn age(last: u64, now: u64) -> String {
    let seconds = now.saturating_sub(last) / 1000;
    match seconds {
        0..=59 => tr("now").to_owned(),
        60..=3599 => format!("{}m", seconds / 60),
        3600..=86_399 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86_400),
    }
}

fn mark(severity: Severity) -> (icondata::Icon, Color) {
    match severity {
        Severity::Info => (icondata::VsInfo, c().accent),
        Severity::Success => (icondata::VsPass, c().git.added),
        Severity::Warning => (icondata::VsWarning, c().warning),
        Severity::Error => (icondata::VsError, c().error),
    }
}

fn title_with_count(n: &Notification) -> String {
    match n.count {
        0 | 1 => n.title.clone(),
        count if count > 99 => format!("{} ×99+", n.title),
        count => format!("{} ×{count}", n.title),
    }
}

/// How tall what a row unfolds is.
fn body_height(n: &Notification) -> f32 {
    let mut height = 30.0;
    if !n.summary.is_empty() {
        height += DETAIL_STEP + 2.0;
    }
    if n.progress.is_some() {
        height += 12.0;
    }
    let lines = n.details.lines().take(DETAIL_LINES).count();
    if lines > 0 {
        height += lines as f32 * DETAIL_STEP + 10.0;
    }
    height
}

fn action_style(index: usize, enabled: bool) -> ButtonStyle {
    match index {
        _ if !enabled => ButtonStyle { size: Size::Xs, disabled: true, ..quiet() },
        0 => link(),
        _ => ButtonStyle { size: Size::Xs, ink: Some(c().text_soft), ..quiet() },
    }
}

/// A button of words as wide as they are, pressing which is `hit`.
fn words(
    canvas: &mut Canvas<'_>,
    ui: &mut Ui,
    hits: &mut Vec<(Rect, NoticeHit)>,
    area: Rect,
    label: &str,
    style: ButtonStyle,
    hit: NoticeHit,
) {
    let off = style.disabled;
    styled_face(canvas, ui, area, label, style);
    if !off {
        hits.push((area, hit));
    }
}

fn words_width(canvas: &mut Canvas<'_>, label: &str) -> f32 {
    canvas.text_width(TEXT, label) + 14.0
}

/// One row of the history, opened in place when it is the expanded one.
fn draw_row(
    canvas: &mut Canvas<'_>,
    ui: &mut Ui,
    notices: &Notices,
    hits: &mut Vec<(Rect, NoticeHit)>,
    row: Rect,
    n: &Notification,
    now: u64,
) {
    let expanded = notices.expanded == Some(n.id);
    let head = Rect::new(row.x, row.y, row.w, ROW_H);
    hits.push((head, NoticeHit::Row(n.id)));
    let body = body_height(n);
    let name = part(id("notice"), n.id as usize);
    let taken = hits.len();
    accordion_item(canvas, ui, name, head, &n.title, expanded, body, |canvas, _, words| {
        draw_title(canvas, words, n, now);
    }, |canvas, ui, area| {
        draw_body(canvas, ui, notices, hits, area, n);
    });
    // What is unfolding or folding takes presses only as far as it shows.
    if expanded {
        let bottom = row.y + row.h;
        let body_hits = hits.split_off(taken);
        hits.extend(body_hits.into_iter().filter(|(at, _)| at.y < bottom));
    } else {
        hits.truncate(taken);
    }
}

fn draw_title(canvas: &mut Canvas<'_>, head: Rect, n: &Notification, now: u64) {
    let (icon, tint) = mark(n.severity);
    icons::draw(canvas, icon, head.x + PAD + 7.0, head.y + ROW_H * 0.5, 13.0, tint);
    let age = format!("{} · {}", n.source, age(n.last, now));
    let age_width = canvas.text_width(SMALL, &age).min(head.w * 0.4);
    let age_left = head.x + head.w - 6.0 - age_width;
    canvas.text_fit(age_left, text_top(head, SMALL), age_width + 2.0, SMALL, c().text_dim, &age);
    let unread = n.state == ReadState::Unread;
    let left = head.x + PAD + 22.0;
    let font = if unread { Font::BOLD } else { Font::default() };
    let ink = if unread { c().text } else { c().text_soft };
    let room = (age_left - GAP - left).max(0.0);
    let title = title_with_count(n);
    canvas.font(font, |canvas| canvas.text_fit(left, text_top(head, TEXT), room, TEXT, ink, &title));
}

fn draw_body(
    canvas: &mut Canvas<'_>,
    ui: &mut Ui,
    notices: &Notices,
    hits: &mut Vec<(Rect, NoticeHit)>,
    area: Rect,
    n: &Notification,
) {
    let left = area.x + PAD + 22.0;
    let right = area.x + area.w - PAD;
    let mut y = area.y;
    if !n.summary.is_empty() {
        let line = n.summary.lines().next().unwrap_or_default();
        canvas.text_fit(left, y + 1.0, right - left, TEXT, c().text_muted, line);
        y += DETAIL_STEP + 2.0;
    }
    if let Some(progress) = n.progress {
        let bar = Rect::new(left, y, right - left, 8.0);
        let name = part(id("notice progress"), n.id as usize);
        match progress {
            Progress::Percent(value) => {
                loog_ui::display::progress(canvas, ui, name, bar, &n.title, f32::from(value.min(100)))
            }
            Progress::Indeterminate => {
                loog_ui::display::turning(canvas, ui, left + 5.0, y + 4.0, 4.0, c().accent)
            }
        }
        y += 12.0;
    }
    let lines: Vec<&str> = n.details.lines().take(DETAIL_LINES).collect();
    if !lines.is_empty() {
        let block = Rect::new(left, y, right - left, lines.len() as f32 * DETAIL_STEP + 6.0);
        canvas.round(block, 4.0, c().bg);
        for (at, line) in lines.iter().enumerate() {
            let top = block.y + 4.0 + at as f32 * DETAIL_STEP;
            canvas.text_fit(block.x + 6.0, top, block.w - 12.0, SMALL, c().text_soft, line);
        }
    }

    let bottom = area.y + area.h - 28.0;
    let mut x = left - 7.0;
    for (index, action) in n.actions.iter().enumerate() {
        let wide = words_width(canvas, &action.label);
        let style = action_style(index, notices.resolve(action).is_some());
        let area = Rect::new(x, bottom, wide, 22.0);
        words(canvas, ui, hits, area, &action.label, style, NoticeHit::Run(n.id, index));
        x += wide + 2.0;
    }
    if !n.details.is_empty() {
        let area = Rect::new(x, bottom, words_width(canvas, tr("Copy")), 22.0);
        words(canvas, ui, hits, area, tr("Copy"), action_style(1, true), NoticeHit::Copy(n.id));
    }
    let wide = words_width(canvas, tr("Dismiss"));
    let area = Rect::new(right - wide + 7.0, bottom, wide, 22.0);
    let style = ButtonStyle { size: Size::Xs, ink: Some(c().text_muted), ..quiet() };
    words(canvas, ui, hits, area, tr("Dismiss"), style, NoticeHit::Dismiss(n.id));
}

impl Shell {
    pub(super) fn raise_notice(
        &mut self,
        raise: Raise,
        handlers: Vec<(String, Handler)>,
        dismissed: Option<Handler>,
    ) {
        let (x, y) = self.pointer;
        let held = self.notices.line.is_some_and(|line| line.contains(x, y));
        self.notices.raise(raise, handlers, dismissed, held);
    }

    /// Tells the person how something they asked for went, when nothing on
    /// screen shows it.
    pub(super) fn tell(&mut self, severity: Severity, text: impl Into<String>) {
        let text = text.into();
        let title = text.lines().next().unwrap_or_default().to_owned();
        let raise = Raise::new("app", "Loog", severity, title).details(text);
        self.raise_notice(raise, Vec::new(), None);
    }

    /// Writes a failure to the Output channel `source` and raises a
    /// notification with the same text.
    pub(super) fn report_failure(
        &mut self,
        source: &str,
        label: &str,
        title: &str,
        text: String,
        action: Option<ActionRef>,
    ) {
        let mut raise = crate::app::notifications::reported(source, label, title, text);
        if let Some(action) = action {
            raise.actions.insert(0, action.default_action());
        }
        self.raise_notice(raise, Vec::new(), None);
    }

    /// What extensions and services had to tell or take back.
    pub(super) fn take_notices(&mut self, asked: Vec<Notice>) {
        for one in asked {
            match one {
                Notice::Raise { raise, handlers, dismissed } => {
                    self.raise_notice(raise, handlers, dismissed)
                }
                Notice::Withdraw { owner, key } => {
                    self.notices.center.withdraw(&owner, &key);
                }
                Notice::Clear(owner) => {
                    let keys: Vec<String> = self
                        .notices
                        .center
                        .all()
                        .iter()
                        .filter(|n| n.owner == owner)
                        .filter_map(|n| n.key.clone())
                        .collect();
                    for key in keys {
                        self.notices.center.withdraw(&owner, &key);
                    }
                }
            }
        }
        self.notices.settle();
    }

    fn run_notice_action(&mut self, number: u64, index: usize) {
        let Some(action) = self.notices.center.get(number).and_then(|n| n.actions.get(index)) else {
            return;
        };
        let Some(resolved) = self.notices.resolve(action) else { return };
        self.notices.center.mark_read(number);
        match resolved {
            Resolved::Output(channel) => {
                self.dock.show_channel(channel);
                self.show_dock(Dock::Output);
            }
            Resolved::Keymap(action) => self.run(Command::Do(action)),
            // What was answered goes; a failure of the new run raises its own.
            Resolved::Git(what) => {
                self.notices.dismiss(number);
                self.git_sync(what);
            }
            Resolved::Handler(handler) => handler(),
            Resolved::Undo(id) => self.git_act(super::git_panel::GitAct::UndoOperation(id)),
            Resolved::WayRound(act) => {
                self.notices.dismiss(number);
                self.git_act(act);
            }
        }
    }

    fn dismiss_notice(&mut self, number: u64) {
        if let Some(told) = self.notices.dismiss(number) {
            told();
        }
    }

    pub(super) fn notice_hit(&mut self, hit: NoticeHit) {
        let notices = &mut self.notices;
        match hit {
            NoticeHit::Bell => notices.toggle(),
            NoticeHit::Close => notices.close(),
            NoticeHit::Panel | NoticeHit::Line => {}
            NoticeHit::Row(number) => {
                notices.expanded = (notices.expanded != Some(number)).then_some(number);
                notices.details_open = false;
                if notices.expanded.is_some() {
                    notices.center.mark_read(number);
                }
            }
            NoticeHit::Run(number, index) => self.run_notice_action(number, index),
            NoticeHit::Copy(number) => {
                self.copied = notices.center.get(number).map(|n| n.details.clone());
            }
            NoticeHit::Dismiss(number) => self.dismiss_notice(number),
            // The same row, opened in the history.
            NoticeHit::Details(number) => {
                (notices.open, notices.expanded, notices.shown) = (true, Some(number), Some(number));
                (notices.details_open, notices.scroll) = (true, 0.0);
                notices.center.mark_read(number);
            }
            NoticeHit::HideDetails => notices.close(),
            NoticeHit::Step(forward) => notices.step(forward),
        }
    }

    /// The notification keys of the key map.
    pub(super) fn notice_action(&mut self, action: Action) {
        match action {
            Action::ToggleNotifications => self.notices.toggle(),
            Action::NextNotification => self.notices.step(true),
            Action::PreviousNotification => self.notices.step(false),
            Action::DismissNotification => {
                if let Some(number) = self.notices.current().map(|n| n.id) {
                    self.dismiss_notice(number);
                }
            }
            Action::RunNotification => {
                let first = self.notices.current().and_then(|n| {
                    let at = n.actions.iter().position(|a| a.role == ActionRole::Default);
                    at.or((!n.actions.is_empty()).then_some(0)).map(|at| (n.id, at))
                });
                if let Some((number, index)) = first {
                    self.run_notice_action(number, index);
                }
            }
            _ => {}
        }
    }

    /// Escape closes the history.
    pub(super) fn notice_key(&mut self, key: Key) -> bool {
        let closes = key == Key::Escape && self.notices.open;
        if closes {
            self.notices.close();
        }
        closes
    }

    /// The bell, which is there while the history has something in it. Returns
    /// the room it took.
    pub(super) fn draw_bell(&mut self, canvas: &mut Canvas<'_>, status: Rect) -> f32 {
        if self.notices.center.all().is_empty() {
            return 0.0;
        }
        let area = Rect::new(status.x + status.w - BELL_W, status.y, BELL_W, status.h);
        let unread = self.notices.center.unread_count();
        let ink = if self.notices.center.has_unread_error() {
            c().error
        } else if unread > 0 || self.notices.open {
            c().accent
        } else {
            c().text_muted
        };
        let label = (unread > 0).then(|| if unread > 9 { "9+".to_owned() } else { unread.to_string() });
        let style = ButtonStyle { mark: Some(area.w), icon_ink: Some(ink), ..quiet() };
        marked_face(canvas, &mut self.controls.ui, area, "", style, &|canvas, x, y, ink| {
            icons::draw(canvas, icondata::VsBell, x - 3.0, y, 14.0, ink);
            if let Some(label) = &label {
                canvas.font(Font::BOLD, |canvas| canvas.text_fit(x + 3.0, area.y + 2.0, 12.0, 9.0, ink, label));
            }
        });
        let name = tr_with("{count} unread", &[("count", &unread.to_string())]);
        let button = part(id("notification bell"), 0);
        loog_ui::surfaces::tooltip(
            canvas,
            &mut self.controls.ui,
            button,
            area,
            loog_ui::overlay::Side::Top,
            tr("Notifications"),
            "",
        );
        self.controls.ui.add(Node::new(button, Role::Group, &name, area, Behaviour::Still));
        self.hits.push(area, Hit::Notice(NoticeHit::Bell));
        BELL_W
    }

    /// The line above the status bar, over the bottom of the content so that
    /// nothing moves when it comes and goes.
    pub(super) fn draw_notice_line(&mut self, canvas: &mut Canvas<'_>) {
        self.notices.line = None;
        let current = self.notices.current().cloned();
        let open = current.is_some();
        if let Some(n) = current {
            let ids = self.notices.center.attention().map(|n| n.id).collect();
            self.notices.said = Some((n, ids));
        }
        let p = self.controls.ui.fade(id("notification line shown"), channel::SHOW, open, MOVE);
        if !open && p <= 0.0 {
            self.notices.said = None;
        }
        let Some((n, ids)) = self.notices.said.clone() else { return };
        let bar = Rect::new(0.0, self.window.1 - STATUS_H - LINE_H, self.window.0, LINE_H);
        self.notices.line = open.then_some(bar);
        // While it goes it is only looked at.
        let taken = self.hits.len();
        let was = self.controls.ui.look_only(!open);
        // It rises from behind the status bar, and goes back there.
        canvas.clip(bar, |canvas| {
        loog_ui::kit::settle(canvas, p, -LINE_H, |canvas| {
        canvas.fill(bar, c().sidebar);
        loog_ui::display::rule(canvas, Rect::new(bar.x, bar.y, bar.w, 1.0), c().border);
        let block = Node::new(id("notification line"), Role::Group, &n.title, bar, Behaviour::Block);
        self.controls.ui.add(block);
        self.hits.push(bar, Hit::Notice(NoticeHit::Line));
        let mut hits = Vec::new();
        let ui = &mut self.controls.ui;
        let middle = bar.y + bar.h * 0.5;
        let spot = |x: f32| Rect::new(x, bar.y + 4.0, 20.0, 20.0);

        // From the right: close, the counter and its arrows, Details, the actions.
        let mut right = bar.w - PAD - 20.0;
        let close = spot(right);
        mark_button(canvas, ui, part(id("notice line"), 1), close, tr("Dismiss notification"), false, |canvas, x, y, ink| {
            icons::draw(canvas, icondata::VsClose, x, y, 13.0, ink);
        });
        hits.push((close, NoticeHit::Dismiss(n.id)));
        right -= GAP;
        if ids.len() > 1 {
            let place = ids.iter().position(|id| *id == n.id).unwrap_or(0) + 1;
            let label = format!("{place}/{}", ids.len());
            for (forward, icon, name) in [
                (true, icondata::VsChevronRight, tr("Next notification")),
                (false, icondata::VsChevronLeft, tr("Previous notification")),
            ] {
                right -= 20.0;
                let area = spot(right);
                let button = part(id("notice line"), 2 + usize::from(forward));
                mark_button(canvas, ui, button, area, name, false, |canvas, x, y, ink| {
                    icons::draw(canvas, icon, x, y, 13.0, ink);
                });
                hits.push((area, NoticeHit::Step(forward)));
                if forward {
                    let wide = canvas.text_width(TEXT, &label);
                    right -= wide + 4.0;
                    canvas.text(right, text_top(bar, TEXT), TEXT, c().text_muted, &label);
                    right -= 4.0;
                }
            }
            right -= GAP;
        }
        if !n.details.is_empty() {
            let (label, hit) = if self.notices.details_open {
                (tr("Hide"), NoticeHit::HideDetails)
            } else {
                (tr("Details"), NoticeHit::Details(n.id))
            };
            let wide = words_width(canvas, label);
            right -= wide;
            words(canvas, ui, &mut hits, Rect::new(right, bar.y + 3.0, wide, 22.0), label, action_style(1, true), hit);
        }
        for (index, action) in n.actions.iter().enumerate().rev() {
            let wide = words_width(canvas, &action.label);
            right -= wide + 2.0;
            let style = action_style(index, self.notices.resolve(action).is_some());
            let area = Rect::new(right, bar.y + 3.0, wide, 22.0);
            words(canvas, ui, &mut hits, area, &action.label, style, NoticeHit::Run(n.id, index));
        }
        right -= GAP;

        let (icon, tint) = mark(n.severity);
        icons::draw(canvas, icon, bar.x + PAD + 7.0, middle, 13.0, tint);
        let left = bar.x + PAD + 22.0;
        let title = title_with_count(&n);
        let room = (right - left).max(0.0);
        let wide = canvas.font(Font::BOLD, |canvas| {
            let wide = canvas.text_width(TEXT, &title).min(room);
            canvas.text_fit(left, text_top(bar, TEXT), wide + 1.0, TEXT, c().text, &title);
            wide
        });
        let after = left + wide + GAP;
        if !n.summary.is_empty() && after < right - 24.0 {
            let line = n.summary.lines().next().unwrap_or_default();
            canvas.text_fit(after, text_top(bar, TEXT), right - after, TEXT, c().text_muted, line);
        }
        for (area, hit) in hits {
            self.hits.push(area, Hit::Notice(hit));
        }
        });
        });
        self.controls.ui.look_only(was);
        if !open {
            self.hits.truncate(taken);
        }
    }

    /// The history, above the bell.
    pub(super) fn draw_notices(&mut self, canvas: &mut Canvas<'_>) {
        self.notices.panel = None;
        let open = self.notices.open;
        // Shut and gone, there is nothing to lay out.
        if !open && !self.notices.drawn {
            return;
        }
        self.notices.drawn = true;
        let now = now_ms();
        let items = self.notices.center.all().to_vec();
        let expanded = self.notices.expanded;
        let ui = &mut self.controls.ui;
        let heights: Vec<f32> = items
            .iter()
            .map(|n| item_height(ui, part(id("notice"), n.id as usize), expanded == Some(n.id), ROW_H, body_height(n)))
            .collect();
        let length: f32 = heights.iter().sum();
        let room = (self.window.1 - TITLE_H - STATUS_H - 16.0 - HEADER_H).max(ROW_H);
        let view_height = length.min(room);
        let wide = PANEL_W.min(self.window.0 - 16.0);
        let area = Rect::new(
            self.window.0 - 8.0 - wide,
            self.window.1 - STATUS_H - 5.0 - view_height - HEADER_H,
            wide,
            view_height + HEADER_H + 1.0,
        );
        self.notices.panel = open.then_some(area);
        self.notices.scroll = self.notices.scroll.clamp(0.0, (length - view_height).max(0.0));
        let view = Rect::new(area.x + 1.0, area.y + HEADER_H, area.w - 2.0, view_height);

        let ui = &mut self.controls.ui;
        let Some(p) = floating_panel(canvas, ui, id("notifications"), area, open) else {
            let notices = &mut self.notices;
            (notices.drawn, notices.expanded, notices.scroll, notices.details_open) = (false, None, 0.0, false);
            return;
        };
        // While it goes it is only looked at.
        let taken = self.hits.len();
        let was = self.controls.ui.look_only(!open);
        loog_ui::kit::settle(canvas, p, 6.0, |canvas| {
        let block = Node::new(id("notifications"), Role::Group, tr("Notifications"), area, Behaviour::Block);
        self.controls.ui.add(block);
        self.hits.push(area, Hit::Notice(NoticeHit::Panel));
        let header = Rect::new(area.x, area.y, area.w, HEADER_H);
        canvas.font(Font::BOLD, |canvas| {
            canvas.text_fit(area.x + PAD, text_top(header, TEXT), area.w - 60.0, TEXT, c().text, tr("Notifications"));
        });
        let close = Rect::new(area.x + area.w - PAD - 18.0, area.y + 6.0, 20.0, 20.0);
        mark_button(canvas, &mut self.controls.ui, id("notifications close"), close, tr("Close notifications"), false, |canvas, x, y, ink| {
            icons::draw(canvas, icondata::VsClose, x, y, 13.0, ink);
        });
        self.hits.push(close, Hit::Notice(NoticeHit::Close));

        let mut ui = std::mem::take(&mut self.controls.ui);
        let mut hits = Vec::new();
        let notices = &self.notices;
        ui.clipped(canvas, view, |ui, canvas| {
            let mut y = view.y - notices.scroll;
            for (n, height) in items.iter().zip(heights.iter().copied()) {
                if y + height > view.y && y < view.y + view.h {
                    let row = Rect::new(view.x, y, view.w, height);
                    draw_row(canvas, ui, notices, &mut hits, row, n, now);
                }
                y += height;
            }
        });
        self.controls.ui = ui;
        for (at, hit) in hits {
            let top = at.y.max(view.y);
            let bottom = (at.y + at.h).min(view.y + view.h);
            if bottom > top {
                self.hits.push(Rect::new(at.x, top, at.w, bottom - top), Hit::Notice(hit));
            }
        }
        let scroll = self.notices.scroll;
        self.notices.scroll = self.controls.bar(canvas, "bar notifications", view, length, scroll);
        });
        self.controls.ui.look_only(was);
        if !open {
            self.hits.truncate(taken);
        }
    }
}
