//! An interactive rebase, edited where the commits are listed: newest on top
//! like the rest of the history, reordered by dragging or with Alt and the
//! arrows, each with what is to be done to it.

use std::path::PathBuf;

use super::history_detail::wrap;
use super::super::icons;
use super::super::kit::{text_top, Field};
use super::*;
use crate::domain::notification_center::Severity;
use crate::features::git::types::{RebaseAction, RebaseStep, ResetMode};
use crate::features::localization::{tr, tr_with};
use loog_render::{Key, Modifiers};
use loog_ui::forms::Variant;

/// About what a note takes, for keeping the focused row in sight.
const NOTE_H: f32 = 20.0;
const ROW: f32 = 28.0;
/// The room of the grip and of the button that picks what is done.
const GRIP_W: f32 = 24.0;
const ACTION_W: f32 = 86.0;

const ACTIONS: [(RebaseAction, &str, char); 5] = [
    (RebaseAction::Pick, "pick", 'p'),
    (RebaseAction::Reword, "reword", 'r'),
    (RebaseAction::Squash, "squash", 's'),
    (RebaseAction::Fixup, "fixup", 'f'),
    (RebaseAction::Drop, "drop", 'd'),
];

pub(super) struct Todo {
    root: PathBuf,
    /// The commit rebased onto; none when the run reaches the root.
    base: Option<String>,
    /// Oldest first, as Git takes them.
    steps: Vec<RebaseStep>,
    focused: usize,
    /// The focused commit's new subject is being typed.
    pub(super) editing: bool,
    pub(super) input: Field,
    scroll: f32,
    /// How far the list reaches, as last drawn.
    tall: f32,
    /// Whether the tools had room to say how many commits there will be.
    counted: bool,
    pushed: bool,
}

/// How many commits the rebase makes of how many.
fn counts_of(from: usize, to: usize) -> String {
    tr_with("{from} commits become {to}", &[("from", &from.to_string()), ("to", &to.to_string())])
}

impl Todo {
    /// A commit folded into the one before needs one that is kept.
    fn valid(&self) -> bool {
        let first = self.steps.iter().find(|step| step.action != RebaseAction::Drop);
        !matches!(first.map(|step| step.action), Some(RebaseAction::Squash | RebaseAction::Fixup))
    }

    fn becomes(&self) -> usize {
        let kept = |step: &&RebaseStep| matches!(step.action, RebaseAction::Pick | RebaseAction::Reword);
        self.steps.iter().filter(kept).count()
    }

    /// Moves a commit; `to` is where it ends up.
    fn reorder(&mut self, from: usize, to: usize) {
        if from < self.steps.len() && to < self.steps.len() && from != to {
            let step = self.steps.remove(from);
            self.steps.insert(to, step);
            self.focused = to;
        }
    }

    /// Takes the typed subject, keeping the rest of the message.
    fn finish_editing(&mut self) {
        if !std::mem::take(&mut self.editing) {
            return;
        }
        let subject = self.input.text().trim().to_owned();
        let step = &mut self.steps[self.focused];
        if !subject.is_empty() {
            let body = step.message.split_once('\n').map(|(_, body)| body.to_owned());
            step.message = match body {
                Some(body) => format!("{subject}\n{body}"),
                None => subject,
            };
        }
    }

    fn subject(step: &RebaseStep) -> &str {
        step.message.lines().next().unwrap_or_default()
    }
}

impl Shell {
    /// Lists the commits from `oid` to the branch's tip to be rearranged.
    pub(super) fn open_todo(&mut self, oid: String) {
        let Some(repository) = self.git.repository() else { return };
        let root = repository.worktree_root.clone();
        let (upstream, ahead) = (repository.upstream.is_some(), repository.ahead as usize);
        let read = crate::infrastructure::git::service().and_then(|service| service.backend().straight_run(&root, &oid));
        let (base, run) = match read {
            Ok(found) => found,
            Err(error) => return self.tell(Severity::Warning, error.user_message()),
        };
        let steps: Vec<RebaseStep> = run
            .into_iter()
            .map(|(oid, message)| RebaseStep { oid, action: RebaseAction::Pick, message })
            .collect();
        let pushed = upstream && ahead < steps.len();
        self.show_dock(super::dock::Dock::Commits);
        self.todo = Some(Todo {
            root,
            base,
            steps,
            focused: 0,
            editing: false,
            input: Field::default(),
            scroll: 0.0,
            tall: 0.0,
            counted: false,
            pushed,
        });
        self.focus = Focus::Todo;
    }

    /// Whether the history's list is taken by a rebase being arranged.
    pub(super) fn arranging(&self) -> bool {
        let shown = self.git.repository().map(|r| &r.worktree_root);
        self.todo.as_ref().is_some_and(|todo| Some(&todo.root) == shown)
    }

    pub(super) fn set_todo_action(&mut self, at: usize, action: RebaseAction) {
        let Some(todo) = &mut self.todo else { return };
        todo.finish_editing();
        let Some(step) = todo.steps.get_mut(at) else { return };
        step.action = action;
        todo.focused = at;
        if action == RebaseAction::Reword {
            todo.editing = true;
            todo.input.set(Todo::subject(&todo.steps[at]));
        }
        self.focus = Focus::Todo;
    }

    /// A press on a commit's row, which picks it up.
    pub(super) fn press_todo(&mut self, at: usize) {
        let Some(todo) = &mut self.todo else { return };
        if todo.editing && todo.focused == at {
            return;
        }
        todo.finish_editing();
        todo.focused = at;
        if todo.steps.get(at).is_some_and(|step| step.action == RebaseAction::Reword) {
            todo.editing = true;
            todo.input.set(Todo::subject(&todo.steps[at]));
        }
        self.focus = Focus::Todo;
        self.drag = Some(Drag::Todo(at));
    }

    /// Carries the held commit over another's row.
    pub(super) fn drag_todo(&mut self, from: usize, to: usize) -> bool {
        let Some(todo) = &mut self.todo else { return false };
        if from == to || to >= todo.steps.len() {
            return false;
        }
        todo.finish_editing();
        todo.reorder(from, to);
        self.drag = Some(Drag::Todo(to));
        true
    }

    pub(super) fn todo_menu(&mut self, at: usize, below: Rect) {
        let Some(step) = self.todo.as_ref().and_then(|todo| todo.steps.get(at)) else { return };
        let rows = ACTIONS
            .iter()
            .map(|(action, name, _)| {
                let command = Command::Git(self.in_shown(git_panel::GitAct::TodoAction(at, *action)));
                MenuItem::new(*name, command).checked(step.action == *action)
            })
            .collect();
        self.popup = Some(menus::list_menu(below.x, below.y + below.h + 2.0, rows));
    }

    /// The keys of the list. Up is towards the newer commits.
    pub(super) fn todo_key(&mut self, key: Key, mods: Modifiers) -> bool {
        let Some(todo) = &mut self.todo else { return false };
        if todo.editing {
            match key {
                Key::Enter => todo.finish_editing(),
                Key::Escape => todo.editing = false,
                _ => return false,
            }
            return true;
        }
        let last = todo.steps.len().saturating_sub(1);
        let to = match key {
            Key::Up => (todo.focused + 1).min(last),
            Key::Down => todo.focused.saturating_sub(1),
            Key::Enter if mods.ctrl => {
                self.start_todo();
                return true;
            }
            Key::Escape => {
                self.close_todo();
                return true;
            }
            _ => return false,
        };
        if mods.alt {
            todo.reorder(todo.focused, to);
        } else {
            todo.focused = to;
        }
        // The focused row is kept in sight.
        let shown = (last - todo.focused) as f32 * ROW;
        let room = (self.history.body.h - 2.0 * NOTE_H).max(ROW);
        todo.scroll = todo.scroll.min(shown).max(shown + ROW - room).max(0.0);
        true
    }

    /// A letter of an action sets it on the focused commit.
    pub(super) fn todo_letter(&mut self, c: char) -> bool {
        let Some(todo) = self.todo.as_ref().filter(|todo| !todo.editing) else { return false };
        let at = todo.focused;
        let found = ACTIONS.iter().find(|(_, _, letter)| *letter == c.to_ascii_lowercase());
        if let Some(&(action, ..)) = found {
            self.set_todo_action(at, action);
        }
        true
    }

    pub(super) fn todo_wheel(&mut self, down: f32) -> bool {
        let Some(todo) = &mut self.todo else { return false };
        let most = (todo.tall - ROW * 2.0).max(0.0);
        let next = (todo.scroll + down * ROW * 3.0).clamp(0.0, most);
        std::mem::replace(&mut todo.scroll, next) != next
    }

    pub(super) fn close_todo(&mut self) {
        self.todo = None;
        self.focus = Focus::Text;
    }

    pub(super) fn start_todo(&mut self) {
        let Some(todo) = &mut self.todo else { return };
        todo.finish_editing();
        if !todo.valid() {
            return;
        }
        let (root, base, steps) = (todo.root.clone(), todo.base.clone(), todo.steps.clone());
        self.choose_repository(&root);
        if self.unsaved_in_repository("Save or revert the open editor changes before rebasing") {
            return;
        }
        let done = tr_with("Rebased {count} commits", &[("count", &steps.len().to_string())]);
        self.git.run_undoable(self.waker.clone(), done, move |git, root| {
            super::super::git::moving_head(git, root, ResetMode::Keep, None, || {
                git.rebase_interactive(root, base.as_deref(), &steps)
            })
        });
        self.close_todo();
    }

    /// Shows the focused commit beside the list.
    pub(super) fn pick_arranged(&mut self) {
        let Some(todo) = &self.todo else { return };
        let Some(step) = todo.steps.get(todo.focused) else { return };
        self.history.pick(todo.root.clone(), step.oid.clone(), self.waker.clone());
    }

    /// What is being rebased, and the buttons that start it or leave it.
    pub(super) fn draw_todo_tools(&mut self, canvas: &mut Canvas<'_>, tools: Rect) {
        let Some(todo) = &self.todo else { return };
        let (valid, count, becomes) = (todo.valid(), todo.steps.len(), todo.becomes());
        let onto = match &todo.base {
            Some(base) => tr_with("Rebasing onto {commit}", &[("commit", &base.chars().take(7).collect::<String>())]),
            None => tr("Rebasing from the root").to_owned(),
        };
        let mut right = tools.x + tools.w - 6.0;
        for (label, variant, hit) in [
            (tr("Start Rebase"), if valid { Variant::Default } else { Variant::Secondary }, Hit::TodoStart),
            (tr("Cancel"), Variant::Secondary, Hit::TodoCancel),
        ] {
            let wide = canvas.text_width(UI_SIZE, label) + 18.0;
            right -= wide;
            self.control(canvas, Rect::new(right, tools.y + 3.0, wide, tools.h - 6.0), label, variant, hit);
            right -= 6.0;
        }
        let words = (right - tools.x - 8.0).max(0.0);
        canvas.text_fit(tools.x + 4.0, text_top(tools, UI_SIZE), words, UI_SIZE, c().text_bright, &onto);
        let past = tools.x + 16.0 + canvas.text_width(UI_SIZE, &onto);
        let counts = counts_of(count, becomes);
        let counted = past + canvas.text_width(12.0, &counts) <= right;
        if counted {
            canvas.text(past, text_top(tools, 12.0), 12.0, c().text_dim, &counts);
        }
        if let Some(todo) = &mut self.todo {
            todo.counted = counted;
        }
    }

    /// The commits as they are to be, and under them those the rebase leaves.
    pub(super) fn draw_todo(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        let Some(todo) = &self.todo else { return };
        self.hits.push(area, Hit::TodoArea);
        let (valid, count) = (todo.valid(), todo.steps.len());
        let mut notes = Vec::new();
        let counts = counts_of(count, todo.becomes());
        if !todo.counted {
            notes.push((counts.as_str(), c().text_dim));
        }
        if !valid {
            notes.push((tr("The oldest commit kept has nothing below it to fold into."), c().error));
        }
        if todo.pushed {
            notes.push((tr("Some are already on the remote: pushing afterwards needs force with lease."), c().warning));
        }
        if !self.git.entries.is_empty() {
            notes.push((tr("Uncommitted changes are set aside and come back afterwards."), c().warning));
        }
        let mut top = area.y + 4.0;
        for (note, ink) in notes {
            for line in wrap(canvas, note, (area.w - 24.0).max(1.0)) {
                canvas.text_fit(area.x + 12.0, top, area.w - 24.0, 11.0, ink, &line);
                top += 16.0;
            }
            top += 4.0;
        }

        let below = todo.base.as_deref().map_or_else(Vec::new, |base| self.history.from(base));
        let tall = (count + below.len()) as f32 * ROW;
        let rows = Rect::new(area.x, top, area.w, (area.y + area.h - top).max(0.0));
        let scroll = todo.scroll;
        canvas.clip(rows, |canvas| {
            for (at, (oid, subject)) in below.iter().enumerate() {
                let y = rows.y + (count + at) as f32 * ROW - scroll;
                if y + ROW < rows.y || y > rows.y + rows.h {
                    continue;
                }
                let mut end = rows.x + rows.w - 12.0;
                end -= canvas.text_width(11.0, oid);
                canvas.text(end, y + 7.0, 11.0, c().text_faint, oid);
                let x = rows.x + 18.0 + GRIP_W + ACTION_W;
                canvas.text_fit(x, y + 6.0, (end - 12.0 - x).max(0.0), UI_SIZE, c().text_faint, subject);
            }
        });
        if let Some(todo) = &mut self.todo {
            todo.tall = tall;
        }
        let focused_list = self.focus == Focus::Todo;
        canvas.clip(rows, |canvas| {
            for (shown, at) in (0..count).rev().enumerate() {
                let Some(todo) = &self.todo else { return };
                let Some(step) = todo.steps.get(at) else { break };
                let y = rows.y + shown as f32 * ROW - todo.scroll;
                if y + ROW < rows.y || y > rows.y + rows.h {
                    continue;
                }
                let row = Rect::new(rows.x, y, rows.w, ROW);
                let (action, oid) = (step.action, step.oid.chars().take(7).collect::<String>());
                let subject = Todo::subject(step).to_owned();
                let focused = todo.focused == at;
                let editing = focused && todo.editing;
                if focused {
                    canvas.fill(row, c().surface);
                }
                // Only what is in sight answers the pointer.
                let held = Rect::new(row.x, y.max(rows.y), row.w, (y + ROW).min(rows.y + rows.h) - y.max(rows.y));
                self.hits.push(held, Hit::TodoRow(at));
                let (cx, cy) = (row.x + 6.0 + GRIP_W * 0.5, y + ROW * 0.5);
                icons::draw(canvas, icondata::VsGripper, cx, cy, 13.0, c().text_faint);
                let folded = matches!(action, RebaseAction::Squash | RebaseAction::Fixup);
                let name = ACTIONS.iter().find(|(one, ..)| *one == action).map_or("pick", |(_, name, _)| name);
                let button = Rect::new(row.x + 8.0 + GRIP_W, y + 3.0, ACTION_W, ROW - 6.0);
                self.control(canvas, button, name, Variant::Secondary, Hit::TodoAction(at));
                let chevron = button.x + button.w - 11.0;
                icons::draw(canvas, icondata::VsChevronDown, chevron, cy, 11.0, c().text_dim);
                let mut end = row.x + row.w - 12.0;
                end -= canvas.text_width(11.0, &oid);
                canvas.text(end, y + 7.0, 11.0, c().text_faint, &oid);
                end -= 12.0;
                if folded {
                    let note = tr("into the one below");
                    end -= canvas.text_width(11.0, note);
                    canvas.text(end, y + 7.0, 11.0, c().text_faint, note);
                    end -= 12.0;
                }
                let x = button.x + button.w + if folded { 24.0 } else { 10.0 };
                let room = (end - x).max(0.0);
                if editing {
                    if let Some(todo) = &self.todo {
                        let field = Rect::new(x - 6.0, y + 2.0, room, ROW - 4.0);
                        panels::draw_field(canvas, &mut self.controls.ui, &todo.input, field, "", focused_list);
                    }
                } else {
                    let ink = match action {
                        RebaseAction::Drop => c().text_faint,
                        _ if folded => c().text_dim,
                        _ => c().text,
                    };
                    canvas.text_fit(x, y + 6.0, room, UI_SIZE, ink, &subject);
                    if action == RebaseAction::Drop {
                        let wide = canvas.text_width(UI_SIZE, &subject).min(room);
                        canvas.fill(Rect::new(x, cy, wide, 1.0), c().text_faint);
                    }
                }
            }
        });
    }
}
