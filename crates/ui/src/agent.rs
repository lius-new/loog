//! AI Elements that tell what an agent did: each step a line, and behind most
//! lines something that folds open.

use crate::chat::{self, Code};
use crate::core::{part, Behaviour, Id, Node, Ui};
use crate::display::{self, turning, Badge};
use crate::forms::{button, ButtonStyle, Size, Variant};
use crate::effects::{self, Shimmer};
use crate::icons::Icon;
use crate::kit::*;
use crate::motion::{channel, MOVE};
use crate::rich;
use loog_render::desktop::Request;
use loog_render::{Canvas, Color, Font, Rect, Role};

/// Height of a step's line.
pub const ROW: f32 = 28.0;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Status {
    #[default]
    Done,
    Running,
    Error,
    Waiting,
}

impl Status {
    fn said(self) -> &'static str {
        match self {
            Status::Done => "done",
            Status::Running => "running",
            Status::Error => "failed",
            Status::Waiting => "waiting",
        }
    }

    /// The mark of a step that brings none of its own.
    fn icon(self) -> Icon {
        match self {
            Status::Done => Icon::CheckCircle,
            Status::Running => Icon::Dot,
            Status::Error => Icon::Close,
            Status::Waiting => Icon::Circle,
        }
    }

    /// The worst of several: still going, else failed, else waiting, else done.
    pub fn of(all: impl IntoIterator<Item = Status>) -> Status {
        let rank = |s: Status| match s {
            Status::Running => 3,
            Status::Error => 2,
            Status::Waiting => 1,
            Status::Done => 0,
        };
        all.into_iter().max_by_key(|&s| rank(s)).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Default)]
pub struct Line<'a> {
    /// None shows the status instead.
    pub icon: Option<Icon>,
    pub title: &'a str,
    /// Said after the title, more quietly.
    pub note: &'a str,
    pub status: Status,
    /// Open, unless the person chooses otherwise.
    pub open: bool,
}

fn head(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, l: Line<'_>, open: Option<(bool, f32)>) {
    let t = ui.theme;
    let r = Rect::new(at.x, at.y, at.w, ROW);
    let behaviour = if open.is_some() { Behaviour::Press } else { Behaviour::Still };
    let role = if open.is_some() { Role::Button } else { Role::ListItem };
    let mut node = Node::new(id, role, l.title, r, behaviour);
    node.expanded = open.map(|o| o.0);
    node.value = Some(l.status.said().into());
    let look = ui.add(node);
    if open.is_some() && look.glow > 0.0 {
        c.round(r, 6.0, t.muted.fade(look.glow));
    }
    let (mark, words) = lead(ui, r, 20.0, 6.0);
    let (mx, my) = mark.center();
    let ink = match l.status {
        Status::Error => t.destructive,
        // A running title is quieter, so that the shimmer shows on it in the
        // dark theme as well.
        Status::Waiting | Status::Running => t.muted_foreground,
        _ => t.foreground,
    };
    let mark_ink = if l.status == Status::Error { t.destructive } else { t.muted_foreground };
    match (l.icon, l.status) {
        (None, Status::Running) => turning(c, ui, mx, my, 6.0, t.foreground),
        (icon, status) => crate::icons::draw(c, icon.unwrap_or(status.icon()), mx, my, 14.0, mark_ink),
    }
    let chevron_room = if open.is_some() { 20.0 } else { 0.0 };
    let note = if l.note.is_empty() { 0.0 } else { c.text_width(SMALL, l.note) + 8.0 };
    let room = (words.w - chevron_room - note).max(0.0);
    let title = c.text_width(TEXT, l.title).min(room);
    // From the leading edge: title, note, chevron.
    let place = |ui: &Ui, from: f32, w: f32| flip(ui, Rect::new(words.x + from, words.y, w, words.h), words);
    let at = place(ui, 0.0, title);
    if l.status == Status::Running {
        effects::label(c, ui, id, at, TEXT, ink, l.title, Shimmer::default());
    } else {
        label(c, ui, at, TEXT, ink, l.title);
    }
    if note > 0.0 {
        label(c, ui, place(ui, title + 8.0, note - 8.0), SMALL, t.muted_foreground, l.note);
    }
    if let Some((_, p)) = open {
        chevron(c, place(ui, title + note + 4.0, 14.0), 12.0, t.muted_foreground, p);
    }
    ring(c, ui, r, 6.0, look.ring);
}

/// A step with nothing behind it.
pub fn leaf(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, l: Line<'_>) -> f32 {
    head(c, ui, id, at, l, None);
    ROW
}

/// Draws `body` as far open as `p` says, cut off below that, and returns the
/// height it takes. What is closing takes no input.
pub(crate) fn unfold(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    area: Rect,
    open: bool,
    p: f32,
    body: impl FnOnce(&mut Ui, &mut Canvas<'_>, Rect) -> f32,
) -> f32 {
    if p <= 0.0 {
        return 0.0;
    }
    let key = part(id, 1);
    let was = ui.ghost;
    ui.ghost |= !open;
    let mut used = 0.0;
    if p >= 1.0 {
        used = body(ui, c, area);
    } else {
        // How tall it was when last drawn says how far to open.
        let window = Rect::new(area.x - 40.0, area.y, area.w + 80.0, ui.number(key) * p);
        ui.clipped(c, window, |ui, c| c.opacity(p, |c| used = body(ui, c, area)));
    }
    ui.ghost = was;
    if ui.number(key) != used {
        ui.set_number(key, used);
        if p < 1.0 {
            c.animate();
        }
    }
    (used * p).round()
}

/// A step that folds open over what `body` draws into the area it is given,
/// which returns its height.
pub fn fold(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    at: Rect,
    l: Line<'_>,
    body: impl FnOnce(&mut Ui, &mut Canvas<'_>, Rect) -> f32,
) -> f32 {
    // 0: as the pattern wants it; 1 and 2: the person's choice of open or not.
    let choice = part(id, 0);
    let mut open = match ui.number(choice) as u8 {
        1 => true,
        2 => false,
        _ => l.open,
    };
    if ui.fired(id) {
        open = !open;
        ui.set_number(choice, if open { 1.0 } else { 2.0 });
    }
    let p = ui.ease(id, channel::SIZE, f32::from(u8::from(open)), MOVE);
    head(c, ui, id, at, l, Some((open, p)));
    let inside = flip(ui, Rect::new(at.x + 26.0, at.y + ROW, at.w - 26.0, at.h), at);
    let used = unfold(c, ui, id, inside, open, p, |ui, c, r| body(ui, c, Rect::new(r.x, r.y + 4.0, r.w, r.h)) + 8.0);
    if used > 8.0 {
        let guide = flip(ui, Rect::new(at.x + 10.0, at.y + ROW + 2.0, 1.0, used - 6.0), at);
        c.fill(guide, ui.theme.border);
    }
    ROW + used
}

/// Small muted words wrapped under a step. Returns the height.
fn words(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, x: f32, y: f32, w: f32, color: Color, text: &str) -> f32 {
    let mut used = 0.0;
    for (n, line) in text.lines().enumerate() {
        used += rich::paragraph(c, ui, part(id, n), x, y + used, w, SMALL, color, line);
    }
    used
}

/// Badges side by side, wrapping. Returns the height.
pub fn badges(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, x: f32, y: f32, w: f32, all: &[&str]) -> f32 {
    let (mut pen, mut row) = (0.0, 0.0);
    for (i, text) in all.iter().enumerate() {
        let wide = c.text_width(SMALL, text).ceil() + 18.0;
        if pen > 0.0 && pen + wide > w {
            (pen, row) = (0.0, row + 28.0);
        }
        let from = if ui.rtl { x + w - pen } else { x + pen };
        display::badge(c, ui, part(id, i), from, y + row, text, Badge { variant: Variant::Secondary, ..Default::default() });
        pen += wide + 6.0;
    }
    if all.is_empty() { 0.0 } else { row + 22.0 }
}

/// The host an address names, for when it brings no title.
pub fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |r| r.1);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host)
}

// ---- Reasoning, Chain of Thought ---------------------------------------------

/// The agent's thinking: open while it thinks, closed when done. Returns the
/// height.
pub fn reasoning(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, text: &str, running: bool, seconds: f32) -> f32 {
    let t = ui.theme;
    let note = if seconds > 0.0 { format!("{seconds:.0} s") } else { String::new() };
    let l = Line {
        icon: Some(Icon::Sparkle),
        title: if running { "Thinking" } else { "Thought" },
        note: &note,
        status: if running { Status::Running } else { Status::Done },
        open: running,
    };
    // Nothing to open before anything was written.
    if text.is_empty() {
        return leaf(c, ui, id, at, l);
    }
    fold(c, ui, id, at, l, |ui, c, r| words(c, ui, part(id, 2), r.x, r.y, r.w, t.muted_foreground, text))
}

#[derive(Clone, Copy, Default)]
pub struct Thought<'a> {
    pub title: &'a str,
    pub status: Status,
    pub detail: &'a str,
    /// Hosts a search found.
    pub sources: &'a [&'a str],
}

/// A summary that opens into the steps an agent took.
pub fn chain_of_thought(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, title: &str, steps: &[Thought<'_>]) -> f32 {
    let t = ui.theme;
    let status = Status::of(steps.iter().map(|s| s.status));
    let l = Line { icon: Some(Icon::Sparkle), title, note: "", status, open: status == Status::Running };
    fold(c, ui, id, at, l, |ui, c, r| {
        let mut y = r.y;
        for (i, step) in steps.iter().enumerate() {
            let item = part(id, 10 + i);
            let line = Line { title: step.title, status: step.status, ..Default::default() };
            let row = Rect::new(r.x, y, r.w, 0.0);
            y += if step.detail.is_empty() && step.sources.is_empty() {
                leaf(c, ui, item, row, line)
            } else {
                fold(c, ui, item, row, line, |ui, c, r| {
                    let mut used = words(c, ui, part(item, 2), r.x, r.y, r.w, t.muted_foreground, step.detail);
                    if !step.sources.is_empty() {
                        used += 4.0 + badges(c, ui, part(item, 3), r.x, r.y + used + 4.0, r.w, step.sources);
                    }
                    used
                })
            };
        }
        y - r.y
    })
}

// ---- Plan, Task, Queue ----------------------------------------------------------

/// The steps decided on before starting, and how far it has got.
pub fn plan(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, description: &str, steps: &[(&str, Status)]) -> f32 {
    let t = ui.theme;
    let done = steps.iter().filter(|s| s.1 == Status::Done).count();
    let title = format!("Plan: {done}/{} done", steps.len());
    let status = match Status::of(steps.iter().map(|s| s.1)) {
        Status::Waiting => Status::Done,
        status => status,
    };
    let l = Line { icon: Some(Icon::CheckCircle), title: &title, note: "", status, open: true };
    fold(c, ui, id, at, l, |ui, c, r| {
        let mut y = r.y;
        if !description.is_empty() {
            y += words(c, ui, part(id, 2), r.x, y, r.w, t.muted_foreground, description) + 4.0;
        }
        for (i, &(title, status)) in steps.iter().enumerate() {
            let line = Line { title, status, ..Default::default() };
            y += leaf(c, ui, part(id, 10 + i), Rect::new(r.x, y, r.w, 0.0), line);
        }
        y - r.y
    })
}

#[derive(Clone, Copy)]
pub struct Task<'a> {
    /// The title while it runs, once it is done, and if a step failed.
    pub doing: &'a str,
    pub did: &'a str,
    pub failed: &'a str,
    pub working: bool,
    pub steps: &'a [(Icon, &'a str, Status)],
}

/// A piece of work whose steps appear as they are taken.
pub fn task(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, o: Task<'_>) -> f32 {
    let status = if o.working { Status::Running } else { Status::of(o.steps.iter().map(|s| s.2)) };
    let title = match status {
        Status::Running => o.doing,
        Status::Error => o.failed,
        _ => o.did,
    };
    let l = Line { icon: None, title, note: "", status, open: status != Status::Done };
    fold(c, ui, id, at, l, |ui, c, r| {
        let mut y = r.y;
        for (i, &(icon, title, status)) in o.steps.iter().enumerate() {
            let line = Line { icon: Some(icon), title, status, ..Default::default() };
            y += leaf(c, ui, part(id, 10 + i), Rect::new(r.x, y, r.w, 0.0), line);
        }
        y - r.y
    })
}

#[derive(Clone, Copy, Default)]
pub struct Todo<'a> {
    pub title: &'a str,
    pub detail: &'a str,
    pub status: Status,
}

/// The todo list, split into what is left and what is done.
pub fn queue(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, todos: &[Todo<'_>]) -> f32 {
    let t = ui.theme;
    let mut y = at.y;
    for (section, name, finished) in [(0, "To do", false), (1, "Done", true)] {
        let inside: Vec<(usize, &Todo<'_>)> =
            todos.iter().enumerate().filter(|(_, todo)| (todo.status == Status::Done) == finished).collect();
        let note = inside.len().to_string();
        let line = Line { icon: Some(Icon::ChevronsUpDown), title: name, note: &note, status: Status::Done, open: true };
        y += fold(c, ui, part(id, section), Rect::new(at.x, y, at.w, 0.0), line, |ui, c, r| {
            let mut y = r.y;
            for (i, todo) in inside {
                // Its number stays with it as it moves between the sections.
                let item = part(id, 10 + i);
                let line = Line { title: todo.title, status: todo.status, ..Default::default() };
                let row = Rect::new(r.x, y, r.w, 0.0);
                y += if todo.detail.is_empty() {
                    leaf(c, ui, item, row, line)
                } else {
                    fold(c, ui, item, row, line, |ui, c, r| words(c, ui, part(item, 2), r.x, r.y, r.w, t.muted_foreground, todo.detail))
                };
            }
            y - r.y
        });
    }
    y - at.y
}

// ---- Sources ------------------------------------------------------------------

/// The links a reply was built from: `(title, address)`.
pub fn sources(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, links: &[(&str, &str)]) -> f32 {
    let t = ui.theme;
    let title = format!("Used {} sources", links.len());
    let l = Line { icon: Some(Icon::Globe), title: &title, ..Default::default() };
    fold(c, ui, id, at, l, |ui, c, r| {
        for (i, &(title, url)) in links.iter().enumerate() {
            let title = if title.is_empty() { host(url) } else { title };
            let item = part(id, 10 + i);
            if ui.fired(item) {
                c.request(Request::OpenLink(url.to_string()));
            }
            let row = Rect::new(r.x, r.y + i as f32 * 26.0, r.w, 24.0);
            let wide = (c.text_width(TEXT, title) + 24.0).min(row.w);
            let area = flip(ui, Rect::new(row.x, row.y, wide, row.h), row);
            let mut node = Node::new(item, Role::Link, &format!("{title} (opens in the browser)"), area, Behaviour::Press);
            node.value = Some(url.to_string());
            let look = ui.add(node);
            let (mark, words) = lead(ui, area, 14.0, 8.0);
            icon(c, mark, Icon::External, 12.0, t.muted_foreground);
            label(c, ui, words, TEXT, t.foreground, title);
            if look.glow > 0.0 {
                c.fill(Rect::new(words.x, row.y + 21.0, words.w, 1.0), t.foreground.fade(look.glow));
            }
            ring(c, ui, area, 4.0, look.ring);
        }
        links.len() as f32 * 26.0
    })
}

// ---- Stack Trace ---------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct Frame<'a> {
    pub call: &'a str,
    /// File and line.
    pub place: &'a str,
    /// Code of a dependency, folded away.
    pub library: bool,
}

/// A failed call with its frames. Returns the height, and the frame of your own
/// code that was pressed.
pub fn stack_trace(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    at: Rect,
    title: &str,
    error: &str,
    frames: &[Frame<'_>],
) -> (f32, Option<usize>) {
    let t = ui.theme;
    let mut pressed = None;
    let l = Line { icon: Some(Icon::Alert), title, status: Status::Error, ..Default::default() };
    let h = fold(c, ui, id, at, l, |ui, c, r| {
        let mut y = r.y + words(c, ui, part(id, 2), r.x, r.y, r.w, t.destructive, error) + 6.0;
        for (i, frame) in frames.iter().enumerate().filter(|f| !f.1.library) {
            let item = part(id, 100 + i);
            if ui.fired(item) {
                pressed = Some(i);
            }
            let text = format!("at {}  {}", frame.call, frame.place);
            let wide = c.font(Font::MONO, |c| c.text_width(SMALL, &text)).min(r.w);
            let area = flip(ui, Rect::new(r.x, y, wide + 4.0, 22.0), r);
            let look = ui.add(Node::new(item, Role::Link, &text, area, Behaviour::Press));
            c.font(Font::MONO, |c| label(c, ui, area, SMALL, t.foreground, &text));
            if look.glow > 0.0 {
                c.fill(Rect::new(area.x, y + 19.0, wide, 1.0), t.foreground.fade(look.glow));
            }
            ring(c, ui, area, 4.0, look.ring);
            y += 22.0;
        }
        let theirs = frames.iter().filter(|f| f.library).count();
        if theirs > 0 {
            let title = format!("{theirs} frames in dependencies");
            let line = Line { icon: Some(Icon::Folder), title: &title, ..Default::default() };
            y += fold(c, ui, part(id, 3), Rect::new(r.x, y, r.w, 0.0), line, |ui, c, r| {
                let mut used = 0.0;
                for (i, frame) in frames.iter().enumerate().filter(|f| f.1.library) {
                    let text = format!("at {}  {}", frame.call, frame.place);
                    let row = Rect::new(r.x, r.y + used, r.w, 20.0);
                    c.font(Font::MONO, |c| label(c, ui, row, SMALL, t.muted_foreground, &text));
                    ui.add(Node::new(part(id, 200 + i), Role::Text, &text, row, Behaviour::Still));
                    used += 20.0;
                }
                used
            });
        }
        y - r.y
    });
    (h, pressed)
}

// ---- Subagent, Terminal, Test Results ---------------------------------------------

#[derive(Clone, Copy)]
pub struct Subagent<'a> {
    pub name: &'a str,
    /// What it was asked to do.
    pub task: &'a str,
    pub model: &'a str,
    pub tools: &'a [&'a str],
    pub seconds: f32,
    pub calls: &'a [(Icon, &'a str, Status)],
    /// What it found, once it has finished.
    pub result: &'a str,
    pub running: bool,
}

/// Work handed to another agent, with its calls and what it found.
pub fn subagent(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, o: Subagent<'_>) -> f32 {
    let t = ui.theme;
    let status = if o.running { Status::Running } else { Status::of(o.calls.iter().map(|s| s.2)) };
    let verb = match status {
        Status::Running => "Running",
        Status::Error => "Failed:",
        _ => "Ran",
    };
    let title = format!("{verb} {}", o.name);
    let note = if o.seconds > 0.0 { format!("{:.0} s", o.seconds) } else { String::new() };
    let l = Line { icon: Some(Icon::Bot), title: &title, note: &note, status, open: o.running };
    fold(c, ui, id, at, l, |ui, c, r| {
        let mut y = r.y + words(c, ui, part(id, 2), r.x, r.y, r.w, t.muted_foreground, o.task) + 6.0;
        let mut tags = vec![o.model];
        tags.extend_from_slice(o.tools);
        y += badges(c, ui, part(id, 3), r.x, y, r.w, &tags) + 6.0;
        for (i, &(icon, title, status)) in o.calls.iter().enumerate() {
            let line = Line { icon: Some(icon), title, status, ..Default::default() };
            y += leaf(c, ui, part(id, 10 + i), Rect::new(r.x, y, r.w, 0.0), line);
        }
        if !o.result.is_empty() {
            y += 4.0;
            y += rich::markdown(c, ui, part(id, 4), r.x, y, r.w, o.result);
        }
        y - r.y
    })
}

/// A command and its output; `exit` is none while it runs.
pub fn terminal(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, command: &str, output: &str, exit: Option<i32>) -> f32 {
    let (title, status) = match exit {
        None => (format!("Running {command}"), Status::Running),
        Some(0) => (format!("Ran {command}"), Status::Done),
        Some(code) => (format!("{command} exited with {code}"), Status::Error),
    };
    let l = Line { icon: Some(Icon::Terminal), title: &title, status, ..Default::default() };
    if output.is_empty() {
        return leaf(c, ui, id, at, l);
    }
    // It opens when the first output arrives, and then stays as it is left.
    if exit.is_none() && ui.number(part(id, 0)) == 0.0 {
        ui.set_number(part(id, 0), 1.0);
    }
    fold(c, ui, id, at, l, |ui, c, r| {
        let o = Code { title: "Output", source: output, first_line: 0, highlight: &[], diff: false, most: 8 };
        chat::code_block(c, ui, part(id, 2), Rect::new(r.x, r.y, r.w, 0.0), o)
    })
}

#[derive(Clone, Copy)]
pub struct Test<'a> {
    pub name: &'a str,
    /// Empty when it passed.
    pub error: &'a str,
}

#[derive(Clone, Copy)]
pub struct Suite<'a> {
    pub file: &'a str,
    pub tests: &'a [Test<'a>],
}

/// A test run, by suite; suites with failures are open.
pub fn test_results(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, suites: &[Suite<'_>]) -> f32 {
    let t = ui.theme;
    let failed = suites.iter().flat_map(|s| s.tests).filter(|t| !t.error.is_empty()).count();
    let passed = suites.iter().map(|s| s.tests.len()).sum::<usize>() - failed;
    let status = if failed > 0 { Status::Error } else { Status::Done };
    let note = format!("{passed} passed, {failed} failed");
    let title = if failed > 0 { "Tests failed" } else { "Tests passed" };
    let l = Line { icon: None, title, note: &note, status, open: failed > 0 };
    fold(c, ui, id, at, l, |ui, c, r| {
        let mut y = r.y;
        for (s, suite) in suites.iter().enumerate() {
            let item = part(id, 10 + s);
            let failures = suite.tests.iter().filter(|t| !t.error.is_empty()).count();
            let note = format!("{}/{}", suite.tests.len() - failures, suite.tests.len());
            let status = if failures > 0 { Status::Error } else { Status::Done };
            let line = Line { icon: None, title: suite.file, note: &note, status, open: failures > 0 };
            y += fold(c, ui, item, Rect::new(r.x, y, r.w, 0.0), line, |ui, c, r| {
                let mut y = r.y;
                for (i, test) in suite.tests.iter().enumerate() {
                    let case = part(item, 10 + i);
                    let row = Rect::new(r.x, y, r.w, 0.0);
                    y += if test.error.is_empty() {
                        leaf(c, ui, case, row, Line { title: test.name, ..Default::default() })
                    } else {
                        let line = Line { title: test.name, status: Status::Error, open: true, ..Default::default() };
                        fold(c, ui, case, row, line, |ui, c, r| {
                            c.font(Font::MONO, |c| words(c, ui, part(case, 2), r.x, r.y, r.w, t.destructive, test.error))
                        })
                    };
                }
                y - r.y
            });
        }
        y - r.y
    })
}

// ---- Tool, Confirmation -----------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ToolState {
    Running,
    /// Waiting for a yes or a no.
    Asking,
    Done,
    Failed,
    Denied,
}

#[derive(Clone, Copy)]
pub struct Tool<'a> {
    /// What it does, as in "node -v".
    pub what: &'a str,
    pub input: &'a str,
    pub output: &'a str,
    pub state: ToolState,
}

/// A question before something runs. Returns the height and the answer.
pub fn confirmation(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, title: &str, detail: &str) -> (f32, Option<bool>) {
    let t = ui.theme;
    let (deny, approve) = (part(id, 1), part(id, 2));
    let r = Rect::new(at.x, at.y, at.w, 60.0);
    let mut node = Node::new(id, Role::Group, title, r, Behaviour::Still);
    node.value = Some(detail.into());
    ui.add(node);
    c.outline(r, t.radius, 1.0, t.background, t.border);
    let (mark, rest) = lead(ui, r.inset(12.0), 20.0, 10.0);
    icon(c, mark, Icon::Wrench, 16.0, t.foreground);
    let words = flip(ui, Rect::new(rest.x, r.y + 9.0, rest.w - 170.0, 22.0), rest);
    label(c, ui, words, TEXT, t.foreground, title);
    let under = Rect::new(words.x, r.y + 32.0, words.w, 18.0);
    c.font(Font::MONO, |c| label(c, ui, under, SMALL, t.muted_foreground, detail));
    let style = |variant| ButtonStyle { size: Size::Sm, variant, ..Default::default() };
    let at_deny = flip(ui, Rect::new(rest.x + rest.w - 156.0, r.y + 15.0, 72.0, 30.0), rest);
    let at_approve = flip(ui, Rect::new(rest.x + rest.w - 76.0, r.y + 15.0, 76.0, 30.0), rest);
    let no = button(c, ui, deny, at_deny, "Deny", style(Variant::Outline));
    let yes = button(c, ui, approve, at_approve, "Approve", style(Variant::Default));
    let answer = if yes { Some(true) } else { no.then_some(false) };
    (60.0, answer)
}

/// A tool call from input to output. Returns the height, and the answer if it
/// was asking.
pub fn tool(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, o: Tool<'_>) -> (f32, Option<bool>) {
    let t = ui.theme;
    if o.state == ToolState::Asking {
        return confirmation(c, ui, part(id, 3), at, &format!("Allow running {}?", o.what), o.input);
    }
    let (title, status) = match o.state {
        ToolState::Running => (format!("Running {}", o.what), Status::Running),
        ToolState::Done => (format!("Ran {}", o.what), Status::Done),
        ToolState::Failed => (format!("Running {} failed", o.what), Status::Error),
        ToolState::Denied => (format!("Denied {}", o.what), Status::Waiting),
        ToolState::Asking => unreachable!(),
    };
    let l = Line { icon: Some(Icon::Wrench), title: &title, status, ..Default::default() };
    // Nothing to open until there is output.
    if o.output.is_empty() {
        return (leaf(c, ui, id, at, l), None);
    }
    let h = fold(c, ui, id, at, l, |ui, c, r| {
        let mut y = r.y;
        if !o.input.is_empty() {
            y += c.font(Font::MONO, |c| words(c, ui, part(id, 2), r.x, y, r.w, t.muted_foreground, o.input)) + 6.0;
        }
        let name = if o.state == ToolState::Failed { "Error" } else { "Output" };
        let code = Code { title: name, source: o.output, first_line: 0, highlight: &[], diff: false, most: 8 };
        y += chat::code_block(c, ui, part(id, 4), Rect::new(r.x, y, r.w, 0.0), code);
        y - r.y
    });
    (h, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worst_status_wins() {
        use Status::{Done, Error, Running, Waiting};
        assert_eq!(Status::of([Done, Error, Running]), Running);
        assert_eq!(Status::of([Waiting, Error, Done]), Error);
        assert_eq!(Status::of([Done, Waiting]), Waiting);
        assert_eq!(Status::of([]), Done);
    }

    #[test]
    fn an_address_is_named_by_its_host() {
        assert_eq!(host("https://www.example.com/a?b#c"), "example.com");
        assert_eq!(host("nextjs.org"), "nextjs.org");
    }
}
