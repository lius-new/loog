//! The structure of the file in front: the Outline section under the file tree,
//! the one holding the caret marked, and the symbols around the caret after the
//! file's path in the title bar.

use super::super::icons;
use super::super::theme::c;
use super::draw::chevron;
use super::search_panel::tool_button;
use super::*;
use crate::features::highlighting::HighlightId;
use crate::features::language_service::reply;
use crate::features::localization::tr;
use crate::features::outline::{self, Kind, Outline, Row};
use crate::features::providers::{Failure, Feature};
use loog_render::Font;
use loog_ui::core::{id, Ui};
use loog_ui::effects::ScrollFade;
use loog_ui::thread::tree_rows_guided;
use loog_ui::display::{fold_progress, folding_within, section_bar, separator};
use loog_ui::kit::Mark;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) const HEAD: f32 = 24.0;
/// The file tree never shrinks below this while sections are open.
pub(super) const MIN_TREE: f32 = 88.0;
pub(super) const MIN_BODY: f32 = 66.0;
/// How long typing pauses before the structure is read again.
const REST: Duration = Duration::from_millis(300);
/// Servers may still be starting when a file opens; ask again a few times.
const RETRY: Duration = Duration::from_millis(1200);
const RETRIES: u8 = 4;
const POLL: Duration = Duration::from_millis(30);
/// The room the arrow of a row takes before its symbol's icon.
const ARROW: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutlineHit {
    Head,
    Area,
    Row(usize),
    Fold(usize),
    ExpandAll,
    CollapseAll,
    Sort,
    Split,
}

#[derive(Default, PartialEq, Eq)]
enum Status {
    /// The tab in front is not a text document.
    #[default]
    NoDocument,
    Loading,
    Ready,
    Unavailable(String),
}

pub(crate) struct OutlineState {
    pub(crate) open: bool,
    /// Share of the sidebar's height the open section takes.
    pub(crate) share: f32,
    pub(super) scroll: f32,
    sorted: bool,
    collapsed: HashSet<String>,
    pub(super) tree: Arc<Outline>,
    status: Status,
    /// The document the tree is of, and its version.
    seen: Option<(FileId, u64)>,
    /// When to read it again.
    wait: Option<Instant>,
    asked: Option<super::language::Question>,
    retries: u8,
    /// Key of the node holding the caret, as far as it shows.
    current: Option<String>,
    /// Key of a node to bring into sight once.
    reveal: Option<String>,
    /// The branch on its way open or shut.
    turning: Option<(String, bool)>,
}

impl Default for OutlineState {
    fn default() -> Self {
        Self {
            open: false,
            share: 1.0 / 3.0,
            scroll: 0.0,
            sorted: false,
            collapsed: HashSet::new(),
            tree: Arc::default(),
            status: Status::default(),
            seen: None,
            wait: None,
            asked: None,
            retries: 0,
            current: None,
            reveal: None,
            turning: None,
        }
    }
}

impl OutlineState {
    /// Forgets the document, keeping how the section is set.
    fn forget(&mut self) {
        *self = Self { open: self.open, share: self.share, sorted: self.sorted, ..Self::default() };
    }

    /// When the window wants to be woken for it.
    pub(super) fn due(&self) -> Option<Duration> {
        if self.asked.is_some() {
            return Some(POLL);
        }
        self.wait.map(|at| at.saturating_duration_since(Instant::now()))
    }

    fn settle(&mut self) {
        if let Some((key, true)) = self.turning.take() {
            self.collapsed.insert(key);
        }
    }

    fn toggle(&mut self, node: usize) {
        self.settle();
        let Some(key) = self.tree.node(node).map(|node| node.key.clone()) else { return };
        let closing = !self.collapsed.remove(&key);
        self.turning = Some((key, closing));
    }

    fn follow(&mut self, caret: usize) {
        let key = self
            .tree
            .containing(caret)
            .map(|node| self.tree.visible_stand_in(node, &self.collapsed))
            .and_then(|node| self.tree.node(node))
            .map(|node| node.key.clone());
        if key != self.current {
            self.reveal = key.clone();
            self.current = key;
        }
    }

    fn read(&mut self, tree: Outline) {
        self.tree = Arc::new(tree);
        self.status = Status::Ready;
        self.wait = None;
        // The mark is found again in the new tree.
        self.current = None;
        self.turning = None;
    }

    fn unavailable(&mut self, reason: Option<String>) {
        if self.tree.is_empty() {
            let reason = reason.unwrap_or_else(|| tr("No structure is available for this file.").to_owned());
            self.status = Status::Unavailable(reason);
        }
    }
}

impl Shell {
    /// How much of a sidebar `height` tall the Search and Outline sections
    /// take, their bars included. A short one squeezes them before the tree.
    pub(super) fn section_heights(&mut self, height: f32) -> (f32, f32) {
        let body = |open: bool, share: f32| if open { (height * share - HEAD).max(MIN_BODY) } else { 0.0 };
        let searching = self.side == Side::Search;
        let room = (height - MIN_TREE - 2.0 * HEAD).max(0.0);
        let wanted = body(searching, self.search.share) + body(self.outline.open, self.outline.share);
        let scale = if wanted > room { room / wanted } else { 1.0 };
        let mut taken = |name: &str, open: bool, share: f32| {
            let p = loog_ui::display::opened(&mut self.controls.ui, id(name), open);
            let whole = (height * share - HEAD).max(MIN_BODY);
            HEAD + (whole * if open { scale } else { 1.0 }.min(1.0) * p).floor()
        };
        let search = taken("search-open", searching, self.search.share);
        let outline = taken("outline-open", self.outline.open, self.outline.share);
        (search, outline)
    }

    pub(super) fn open_outline(&mut self) {
        self.sidebar = true;
        self.outline.open = true;
    }

    /// The divider above the open section follows the pointer.
    pub(super) fn drag_outline(&mut self, y: f32) {
        let area = self.free.files;
        if area.h > 0.0 {
            self.outline.share = ((area.y + area.h - y) / area.h).clamp((HEAD + MIN_BODY) / area.h, 0.8);
        }
    }

    pub(super) fn scroll_outline(&mut self, by: f32) -> bool {
        let next = (self.outline.scroll + by * ROW_H * 3.0).max(0.0);
        // The list holds it to its length when it is drawn.
        std::mem::replace(&mut self.outline.scroll, next) != next
    }

    pub(super) fn press_outline(&mut self, hit: OutlineHit) {
        match hit {
            OutlineHit::Head => self.outline.open = !self.outline.open,
            OutlineHit::Area => {}
            OutlineHit::Split => self.drag = Some(Drag::OutlineSplit),
            OutlineHit::Fold(node) => self.outline.toggle(node),
            OutlineHit::Row(node) => {
                let Some(at) = self.outline.tree.node(node).map(|node| node.select.start) else { return };
                self.select_range(at..at);
                self.focus = Focus::Text;
            }
            OutlineHit::ExpandAll => {
                self.outline.turning = None;
                self.outline.collapsed.clear();
                self.outline.current = None;
            }
            OutlineHit::CollapseAll => {
                self.outline.turning = None;
                self.outline.collapsed = self.outline.tree.branch_keys();
                self.outline.current = None;
            }
            OutlineHit::Sort => {
                self.outline.sorted = !self.outline.sorted;
                self.outline.reveal = self.outline.current.clone();
            }
        }
    }

    /// Brings the Outline to the symbol with `key`.
    pub(super) fn reveal_symbol(&mut self, key: String) {
        self.open_outline();
        self.outline.reveal = Some(key);
    }

    /// The symbols around the caret that have a name, outermost first. Empty
    /// until the structure of the file in front is known.
    pub(super) fn symbol_trail(&self) -> Vec<usize> {
        let pane = self.workspace.active_pane();
        let file = self.workspace.pane_document(pane);
        let known = self.outline.status == Status::Ready && self.outline.seen.map(|(file, _)| file) == file;
        let Some(editor) = self.workspace.editor(pane).filter(|_| known) else { return Vec::new() };
        let tree = &self.outline.tree;
        let mut nodes = Vec::new();
        let mut at = tree.containing(editor.cursor());
        while let Some(index) = at {
            let Some(node) = tree.node(index) else { break };
            if !symbol_name(&node.name).is_empty() {
                nodes.push(index);
            }
            at = node.parent;
        }
        nodes.reverse();
        nodes
    }

    /// Keeps the tree in step with the document in front and the caret.
    pub(super) fn follow_document(&mut self) {
        let pane = self.workspace.active_pane();
        let front = self.workspace.pane_document(pane).and_then(|file| {
            let document = self.workspace.core.documents.get(&file)?;
            let readable = document.is_text() && !document.buffer.is_file_backed();
            let caret = self.workspace.editor(pane)?.cursor();
            readable.then(|| ((file, document.buffer.version()), caret))
        });
        let Some((stamp, caret)) = front else {
            if self.outline.status != Status::NoDocument {
                self.outline.forget();
            }
            return;
        };
        if self.outline.seen != Some(stamp) {
            let same = self.outline.seen.is_some_and(|(file, _)| file == stamp.0);
            if !same {
                self.outline.forget();
                self.outline.status = Status::Loading;
            }
            self.outline.seen = Some(stamp);
            self.outline.asked = None;
            self.outline.retries = 0;
            // A tree of the text before is not marked against the text now.
            self.outline.wait = same.then(|| Instant::now() + REST);
            if !same {
                self.read_outline();
            }
        }
        if self.outline.wait.is_none() && self.outline.asked.is_none() {
            self.outline.follow(caret);
        }
    }

    fn read_outline(&mut self) {
        self.outline.wait = None;
        let pane = self.workspace.active_pane();
        let Some(file) = self.workspace.pane_document(pane) else { return };
        let Some(document) = self.workspace.core.documents.get(&file) else { return };
        if self.outline.seen != Some((file, document.buffer.version())) {
            return;
        }
        if document.meta.lang.definition().name.as_ref() == "markdown" {
            let items = outline::markdown::items(document.buffer.text());
            self.outline.read(Outline::new(items));
            return;
        }
        let caret = self.workspace.editor(pane).map_or(0, |editor| editor.cursor());
        self.outline.asked = self.question_with(Feature::DocumentSymbol, pane, caret, |spec| spec);
        if self.outline.asked.is_none() {
            self.outline.unavailable(None);
        }
    }

    /// Takes the servers' answer when it is complete.
    pub(super) fn poll_outline(&mut self) -> bool {
        if self.outline.wait.is_some_and(|at| at <= Instant::now()) {
            self.read_outline();
            return true;
        }
        let Some(question) = &self.outline.asked else { return false };
        let progress = question.handle.poll();
        if !progress.finished {
            return false;
        }
        let Some(question) = self.outline.asked.take() else { return false };
        let Some(text) = self.still(&question) else { return false };
        let mut symbols = Vec::new();
        for part in progress.usable(Feature::DocumentSymbol) {
            symbols.extend(reply::symbols(&part.value, part.encoding));
        }
        if !symbols.is_empty() || progress.failure.is_none() {
            self.outline.read(Outline::new(outline::lsp::items(&symbols, &text)));
        } else if self.outline.retries < RETRIES {
            self.outline.retries += 1;
            self.outline.wait = Some(Instant::now() + RETRY);
        } else {
            let reason = match progress.failure {
                Some(Failure::Failed(reason)) => Some(format!("{}: {reason}", tr("The language server failed"))),
                _ => None,
            };
            self.outline.unavailable(reason);
        }
        true
    }

    /// The section's bar at the top of `area`, and what is under it when open.
    pub(super) fn draw_outline_section(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        let open = self.outline.open;
        if open {
            self.follow_document();
        }
        separator(canvas, &mut self.controls.ui, id("outline-rule"), Rect::new(area.x, area.y, area.w, 1.0));
        let buttons = open && area.w >= 200.0 && !self.outline.tree.is_empty();
        let target = Rect::new(area.x, area.y, area.w - if buttons { 86.0 } else { 0.0 }, HEAD);
        let bar = id("outline-section");
        section_bar(canvas, &mut self.controls.ui, bar, target, tr("Outline"), "", UI_SIZE, open);
        self.hits.push(target, Hit::Outline(OutlineHit::Head));
        if buttons {
            let tools = [
                (icondata::VsExpandAll, tr("Expand All"), false, OutlineHit::ExpandAll),
                (icondata::VsCollapseAll, tr("Collapse All"), false, OutlineHit::CollapseAll),
                (icondata::VsSortPrecedence, tr("Sort Alphabetically"), self.outline.sorted, OutlineHit::Sort),
            ];
            for (index, (icon, label, on, hit)) in tools.into_iter().enumerate() {
                let r = Rect::new(area.x + area.w - 82.0 + index as f32 * 26.0, area.y + 2.0, 22.0, 20.0);
                tool_button(canvas, &mut self.controls.ui, &mut self.hits, r, icon, label, on, Hit::Outline(hit));
            }
        }
        if area.h <= HEAD {
            return;
        }
        let taken = self.hits.len();
        let was = self.controls.ui.look_only(!open);
        let body = Rect::new(area.x, area.y + HEAD, area.w, area.h - HEAD);
        if open {
            // The divider above the section is dragged to size it.
            self.hits.push(Rect::new(area.x, area.y - 3.0, area.w, 6.0), Hit::Outline(OutlineHit::Split));
        }
        let held = self.hits.len();
        self.hits.push(body, Hit::Outline(OutlineHit::Area));
        canvas.clip(body, |canvas| self.draw_outline_body(canvas, body));
        self.controls.ui.look_only(was);
        if open {
            self.hits.cut_below(held, area.y + area.h);
        } else {
            self.hits.truncate(taken);
        }
    }

    fn draw_outline_body(&mut self, canvas: &mut Canvas<'_>, list: Rect) {
        let markdown = self.outline.seen.is_some_and(|(file, _)| {
            let document = self.workspace.core.documents.get(&file);
            document.is_some_and(|document| document.meta.lang.definition().name.as_ref() == "markdown")
        });
        let tree = self.outline.tree.clone();
        let message = match &self.outline.status {
            Status::NoDocument => Some(tr("Open a text file to see its structure.").to_owned()),
            Status::Loading if tree.is_empty() => Some(tr("Reading structure…").to_owned()),
            Status::Unavailable(reason) if tree.is_empty() => Some(reason.clone()),
            _ if tree.is_empty() && markdown => Some(tr("No headings in this file.").to_owned()),
            _ if tree.is_empty() => Some(tr("No symbols found in this file.").to_owned()),
            _ => None,
        };
        if let Some(message) = message {
            let words = Rect::new(list.x + 12.0, list.y + 8.0, (list.w - 24.0).max(0.0), (list.h - 8.0).max(0.0));
            canvas.paragraph(words, 12.0, c().text_dim, Default::default(), &message);
            return;
        }

        // A branch opening or shutting shows part of the way.
        let turning = self.outline.turning.clone().map(|(key, closing)| {
            let name = id(&format!("outline fold {closing} {key}"));
            let p = fold_progress(&mut self.controls.ui, name, closing);
            (key, closing, p)
        });
        let turning = match turning {
            Some((_, closing, p)) if p == if closing { 0.0 } else { 1.0 } => {
                self.outline.settle();
                None
            }
            turning => turning,
        };
        let rows: Vec<Row> = tree.rows(&self.outline.collapsed, self.outline.sorted);
        let key_of = |row: &Row| tree.node(row.node).map(|node| node.key.as_str());
        // Where what is turning starts, and how many rows it holds.
        let turning = turning.and_then(|(key, _, p)| {
            let at = rows.iter().position(|row| key_of(row) == Some(key.as_str()))?;
            let inside = rows[at + 1..].iter().take_while(|row| row.depth > rows[at].depth).count();
            Some((at + 1, inside, p))
        });

        let length = rows.len() as f32 * ROW_H;
        if let Some(sought) = self.outline.reveal.take() {
            if let Some(at) = rows.iter().position(|row| key_of(row) == Some(sought.as_str())) {
                // Held ancestors cover one row each above the revealed row.
                let top = at as f32 * ROW_H;
                let covered = f32::from(rows[at].depth) * ROW_H;
                if top - covered < self.outline.scroll {
                    self.outline.scroll = (top - covered).max(0.0);
                } else if top + ROW_H > self.outline.scroll + list.h {
                    self.outline.scroll = top + ROW_H - list.h;
                }
            }
        }
        self.outline.scroll = self.outline.scroll.clamp(0.0, (length - list.h).max(0.0));
        let scrolled = self.outline.scroll;
        let fade = self.controls.ui.edge_fade(ScrollFade::BOTH, scrolled, length, list.h);
        let pinned = super::sticky::pinned_of(
            rows.len(),
            |at| usize::from(rows[at].depth),
            |at| rows[at].expanded,
            scrolled,
            ROW_H,
        );
        let held = pinned.iter().map(|(_, top)| top + ROW_H).fold(0.0, f32::max);
        let under = Rect::new(list.x, list.y + held, list.w, (list.h - held).max(0.0));
        let current = self.outline.current.clone();
        let collapsed = self.outline.collapsed.clone();
        let mark_of = |index: usize| (current.is_some() && key_of(&rows[index]) == current.as_deref()).then_some(Mark::Current);
        let branch_of = |index: usize| {
            let node = tree.node(rows[index].node);
            let faint = node.is_some_and(|node| node.deprecated);
            loog_ui::thread::Branch {
                depth: usize::from(rows[index].depth),
                name: node.map_or("", |node| node.name.as_str()),
                color: if faint { c().text_faint } else { c().text },
                letter: None,
                lead: ARROW,
                detail: node.and_then(|node| node.detail.as_deref()).unwrap_or(""),
            }
        };
        let icon_of = |canvas: &mut Canvas<'_>, ui: &mut Ui, index: usize, x: f32, y: f32| {
            let row = &rows[index];
            let Some(node) = tree.node(row.node) else { return };
            if row.has_children {
                let open = !collapsed.contains(&node.key);
                chevron(canvas, ui, &format!("outline {}", node.key), x, y, open);
            }
            kind_badge(canvas, node.kind, x + ARROW, y);
        };
        let guides = |_, _| Some(c().border);
        let name = id("outline");
        let mut shown = Vec::new();
        let mut draw = |canvas: &mut Canvas<'_>, below: f32| {
            let area = Rect::new(list.x, list.y, list.w, list.h + below);
            let (ui, scroll) = (&mut self.controls.ui, &mut self.outline.scroll);
            shown = tree_rows_guided(canvas, ui, name, area, ROW_H, rows.len(), scroll, mark_of, branch_of, icon_of, guides);
        };
        canvas.clip_fade(under, fade, |canvas| match turning {
            Some((first, inside, p)) => {
                folding_within(canvas, list, list.y + first as f32 * ROW_H - scrolled, inside as f32 * ROW_H, p, draw);
            }
            None => draw(canvas, 0.0),
        });
        let taken = self.hits.len();
        let press = |hits: &mut Hits<Hit>, index: usize, at: Rect, seen: Rect| {
            let row = &rows[index];
            hits.push(seen, Hit::Outline(OutlineHit::Row(row.node)));
            if row.has_children {
                let arrow = Rect::new(at.x + 18.0 + f32::from(row.depth) * 12.0, seen.y, ARROW, seen.h);
                hits.push(arrow, Hit::Outline(OutlineHit::Fold(row.node)));
            }
        };
        for row in shown {
            let mut seen = row.seen;
            if let Some((first, inside, p)) = turning {
                if row.index >= first + inside {
                    seen.y -= inside as f32 * ROW_H * (1.0 - p);
                } else if row.index >= first {
                    continue;
                }
            }
            press(&mut self.hits, row.index, row.at, seen);
        }
        // The branches held at the top, the outer ones over the inner.
        for (level, &(index, top)) in pinned.iter().enumerate().rev() {
            let name = id(&format!("outline pinned {level}"));
            let at = Rect::new(list.x, list.y + top, list.w, ROW_H);
            let seen = Rect::new(at.x, at.y.max(list.y), at.w, (at.y + at.h - at.y.max(list.y)).max(0.0));
            canvas.clip(list, |canvas| {
                canvas.fill(at, c().sidebar);
                let ui = &mut self.controls.ui;
                tree_rows_guided(canvas, ui, name, at, ROW_H, 1, &mut 0.0, |_| mark_of(index), |_| branch_of(index), |canvas, ui, _, x, y| {
                    icon_of(canvas, ui, index, x, y)
                }, guides);
            });
            press(&mut self.hits, index, at, seen);
        }
        self.hits.cut_below(taken, list.y + list.h);
        self.outline.scroll = self.controls.bar(canvas, "bar outline", list, length, scrolled);
    }
}

/// A symbol's name is its first line; a long signature has one.
pub(super) fn symbol_name(name: &str) -> &str {
    name.lines().next().unwrap_or_default().trim()
}

/// A symbol's icon, tinted as its kind is in the code; a heading's level.
pub(super) fn kind_badge(canvas: &mut Canvas<'_>, kind: Kind, x: f32, y: f32) {
    if let Kind::Heading(level) = kind {
        let tag = format!("H{level}");
        let wide = canvas.text_width(10.0, &tag);
        let line = Rect::new(x - wide * 0.5, y - 8.0, wide, 16.0);
        let ink = c().syntax_color(HighlightId::KEYWORD);
        canvas.font(Font::BOLD, |canvas| canvas.text(line.x, super::super::kit::text_top(line, 10.0), 10.0, ink, &tag));
        return;
    }
    use HighlightId as H;
    let (icon, class) = match kind {
        Kind::Class => (icondata::VsSymbolClass, H::TYPE),
        Kind::Struct => (icondata::VsSymbolStructure, H::TYPE),
        Kind::Interface => (icondata::VsSymbolInterface, H::TYPE_BUILTIN),
        Kind::Enum => (icondata::VsSymbolEnum, H::TYPE),
        Kind::TypeParameter => (icondata::VsSymbolParameter, H::TYPE),
        Kind::Method | Kind::Constructor => (icondata::VsSymbolMethod, H::FUNCTION_METHOD),
        Kind::Function => (icondata::VsSymbolMethod, H::FUNCTION),
        Kind::Event => (icondata::VsSymbolEvent, H::FUNCTION),
        Kind::Operator => (icondata::VsSymbolOperator, H::OPERATOR),
        Kind::Field => (icondata::VsSymbolField, H::PROPERTY),
        Kind::Property => (icondata::VsSymbolProperty, H::PROPERTY),
        Kind::Variable => (icondata::VsSymbolVariable, H::VARIABLE),
        Kind::Key => (icondata::VsSymbolKey, H::PROPERTY),
        Kind::Constant | Kind::Boolean | Kind::Null => (icondata::VsSymbolConstant, H::CONSTANT),
        Kind::EnumMember => (icondata::VsSymbolEnumMember, H::CONSTANT),
        Kind::Module | Kind::Namespace | Kind::Package => (icondata::VsSymbolNamespace, H::MODULE),
        Kind::File => (icondata::VsSymbolFile, H::MODULE),
        Kind::String => (icondata::VsSymbolString, H::STRING),
        Kind::Number => (icondata::VsSymbolNumeric, H::NUMBER),
        Kind::Array | Kind::Object => (icondata::VsSymbolArray, H::TYPE),
        Kind::Heading(_) => (icondata::VsSymbolMisc, H::KEYWORD),
    };
    icons::draw(canvas, icon, x, y, 14.0, c().syntax_color(class));
}
