//! A list to choose from by typing: commands, or the files of the folder.

use std::borrow::Cow;

use super::kit::Field;
use crate::features::localization::tr;
use crate::features::palette::{self as catalog, Hit, Listed};
use loog_extension_host::{PaletteChoice, PaletteMode};
use crate::features::keys::actions::Action;
use std::path::{Path, PathBuf};

/// Folders that are never worth listing.
const SKIPPED: [&str; 4] = [".git", "target", "node_modules", ".next"];
const MOST_FILES: usize = 20_000;

#[derive(Clone)]
pub(crate) enum Choice {
    Run(Action),
    /// An open tab to bring to the front.
    Tab(crate::domain::identity::PaneId, crate::domain::identity::ViewId),
    Open(PathBuf),
    Recent(crate::domain::recent::RecentId),
    /// A display language by tag; none is the application's own text.
    Language(Option<String>),
    /// A place in the active file.
    Offset(usize),
    /// A place in another file, as a server or a diagnostic names it.
    Location(PathBuf, crate::features::language_service::reply::Span),
    Path(PathBuf, std::ops::Range<usize>),
    /// One of the code actions on offer.
    Action(usize),
    Branch { name: String, remote: bool },
    /// A repository of the workspace, by the root of its working tree.
    Repository(PathBuf),
    /// A command of an extension.
    Extension(String),
    Theme(crate::features::settings::theme_id::ThemeId),
    /// A row an extension added to the command list.
    Row(Does),
    /// A choice of the session an extension opened.
    Picked(String),
}

/// What a row an extension added stands for.
#[derive(Clone)]
pub(crate) enum Does {
    Published { owner: String, generation: u64, id: String },
    /// Kept for an extension that is not running.
    Retained { owner: String, id: String },
    Runnable { owner: String, generation: u64, set: String, id: String },
}

pub(crate) struct ExtensionRow {
    pub(crate) title: String,
    pub(crate) category: String,
    pub(crate) detail: String,
    pub(crate) does: Does,
}

/// Lines, headers among them, the list shows at once.
pub(crate) const LINES: usize = 12;
const RECENT_LIMIT: usize = 8;

/// A list an extension opened and answers for.
pub(crate) struct Session {
    pub(crate) owner: String,
    pub(crate) generation: u64,
    pub(crate) id: u64,
    pub(crate) mode: PaletteMode,
    /// Short labels before the field, such as the steps taken.
    pub(crate) tags: Vec<String>,
    /// What the session says it is doing.
    pub(crate) note: Option<String>,
    pub(crate) activity: loog_extension_host::PaletteActivity,
    /// What the extension was last told is typed.
    pub(crate) reported: String,
    /// A browsing list has no row chosen until the person moves to one.
    pub(crate) inactive: bool,
    /// What the extension said of each row, in the order of the items.
    pub(crate) choices: Vec<PaletteChoice>,
}

impl Session {
    pub(crate) fn identity(&self) -> (String, u64, u64) {
        (self.owner.clone(), self.generation, self.id)
    }

    /// Whether what is typed narrows the list, rather than being the answer.
    pub(crate) fn filters(&self) -> bool {
        self.mode == PaletteMode::Choose
    }
}

pub(crate) struct Item {
    pub(crate) title: String,
    /// The group the row is listed under; empty for none.
    pub(crate) category: String,
    /// Shown faintly after the title, and matched too.
    pub(crate) detail: String,
    pub(crate) shortcut: String,
    pub(crate) choice: Choice,
}

pub(crate) struct Palette {
    pub(crate) field: Field,
    pub(crate) items: Vec<Item>,
    /// The items that match, best first.
    pub(crate) shown: Vec<usize>,
    /// The characters of each shown title the query spelled.
    pub(crate) matched: Vec<Vec<usize>>,
    pub(crate) selected: usize,
    /// The first row in view.
    pub(crate) top: usize,
    pub(crate) placeholder: String,
    pub(crate) session: Option<Session>,
    /// Ids of the commands run lately, the latest first. Empty in other lists.
    pub(crate) recent: Vec<String>,
    /// Whether what is chosen here is remembered as recent.
    pub(crate) records: bool,
}

impl Listed for Item {
    fn id(&self) -> Cow<'_, str> {
        Cow::Owned(format!("{}/{}", self.category, self.title))
    }

    fn title(&self) -> &str {
        &self.title
    }

    fn category(&self) -> &str {
        &self.category
    }

    fn description(&self) -> &str {
        &self.detail
    }
}

impl Palette {
    pub(crate) fn new(items: Vec<Item>, placeholder: &'static str) -> Palette {
        let mut palette = Palette {
            field: Field::default(),
            items,
            shown: Vec::new(),
            matched: Vec::new(),
            selected: 0,
            top: 0,
            placeholder: placeholder.to_owned(),
            session: None,
            recent: Vec::new(),
            records: false,
        };
        palette.search();
        palette
    }

    /// The command list, which keeps what was run lately at its head.
    pub(crate) fn commands(items: Vec<Item>, placeholder: &'static str, recent: &[String]) -> Palette {
        let mut palette = Palette::new(items, placeholder);
        palette.recent = recent.to_vec();
        palette.records = true;
        palette.search();
        palette
    }

    /// Call after the text of the field changed.
    pub(crate) fn filter(&mut self) {
        // What is typed into a list that does not filter is the answer itself,
        // and a browsing session orders its own rows.
        if self.session.as_ref().is_some_and(|session| !session.filters()) {
            return;
        }
        self.search();
    }

    /// Lists what matches the field, from the top.
    pub(crate) fn search(&mut self) {
        let browsing = self.session.as_ref().is_some_and(|session| session.mode == PaletteMode::Browse);
        let hits = if browsing {
            (0..self.items.len()).map(|index| Hit { index, positions: Vec::new() }).collect()
        } else {
            catalog::search(&self.items, self.field.text(), &self.recent)
        };
        (self.shown, self.matched) = hits.into_iter().map(|hit| (hit.index, hit.positions)).unzip();
        self.selected = 0;
        self.top = 0;
    }

    /// The group a row is listed under.
    fn group(&self, row: usize) -> &str {
        let item = &self.items[self.shown[row]];
        let lately = !self.recent.is_empty()
            && self.field.text().trim().is_empty()
            && self.recent.iter().any(|id| *id == item.id());
        if lately { tr("Recent") } else { &item.category }
    }

    /// The name above a row, when it begins a group. Matches of a typed query
    /// are named only once they come from more than one group.
    pub(crate) fn header(&self, row: usize) -> Option<&str> {
        let name = self.group(row);
        if name.is_empty() || row > 0 && self.group(row - 1) == name {
            return None;
        }
        let browsing = self.session.as_ref().is_some_and(|session| session.mode == PaletteMode::Browse);
        let grouped = browsing
            || self.field.text().trim().is_empty()
            || (1..self.shown.len()).any(|row| self.group(row) != self.group(0));
        grouped.then_some(name)
    }

    /// How many rows fit from `top`, their headers counted.
    pub(crate) fn rows_from(&self, top: usize) -> usize {
        let mut lines = 0;
        (top..self.shown.len())
            .take_while(|&row| {
                lines += 1 + usize::from(self.header(row).is_some());
                lines <= LINES
            })
            .count()
    }

    /// The furthest the list scrolls: the last row at its foot.
    pub(crate) fn last_top(&self) -> usize {
        let mut top = self.shown.len().saturating_sub(LINES);
        while top + self.rows_from(top) < self.shown.len() {
            top += 1;
        }
        top
    }

    /// Scrolls no further than it takes to show the chosen row.
    pub(crate) fn follow(&mut self) {
        self.top = self.top.min(self.selected).min(self.last_top());
        while self.selected >= self.top + self.rows_from(self.top).max(1) {
            self.top += 1;
        }
    }

    /// The wheel moves the list; the chosen row stays the one it was.
    pub(crate) fn scroll(&mut self, rows: isize) {
        self.top = (self.top as isize + rows).clamp(0, self.last_top() as isize) as usize;
    }

    /// One step wraps around the ends; a page stops at them.
    pub(crate) fn step(&mut self, by: isize) {
        let count = self.shown.len() as isize;
        if count == 0 {
            return;
        }
        let mut selected = self.selected as isize;
        // With no row chosen the first step lands on the first or last.
        if let Some(session) = self.session.as_mut().filter(|session| session.inactive) {
            session.inactive = false;
            selected = if by == 1 { count - 1 } else { 0 };
        }
        self.selected = if by.abs() == 1 {
            (selected + by).rem_euclid(count)
        } else {
            (selected + by).clamp(0, count - 1)
        } as usize;
        self.follow();
    }

    /// The pointer moved onto `row`, which chooses it.
    pub(crate) fn hover(&mut self, row: usize) {
        if row < self.shown.len() {
            self.selected = row;
            if let Some(session) = &mut self.session {
                session.inactive = false;
            }
        }
    }

    /// Takes the name of the chosen row into the field.
    pub(crate) fn complete(&mut self) {
        let Some(&index) = self.shown.get(self.selected) else { return };
        let title = self.items[index].title.clone();
        self.field.set(&title);
        self.filter();
    }

    /// Remembers the row as run lately.
    pub(crate) fn remember(&self, row: usize, recent: &mut Vec<String>) {
        if !self.records {
            return;
        }
        let Some(&index) = self.shown.get(row) else { return };
        let id = self.items[index].id().into_owned();
        recent.retain(|other| *other != id);
        recent.insert(0, id);
        recent.truncate(RECENT_LIMIT);
    }

    pub(crate) fn choice(&self, row: usize) -> Option<Choice> {
        self.shown.get(row).map(|&index| self.items[index].choice.clone())
    }
}

/// Every file below `root`, named relative to it.
pub(crate) fn files(root: &Path) -> Vec<Item> {
    let mut items = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if !SKIPPED.contains(&name.as_str()) {
                    folders.push(path);
                }
                continue;
            }
            if items.len() >= MOST_FILES {
                return items;
            }
            let detail = path
                .strip_prefix(root)
                .ok()
                .and_then(Path::parent)
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            items.push(Item { title: name, category: String::new(), detail, shortcut: String::new(), choice: Choice::Open(path) });
        }
    }
    items.sort_by(|a, b| (&a.detail, &a.title).cmp(&(&b.detail, &b.title)));
    items
}
