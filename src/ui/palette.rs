//! A list to choose from by typing: commands, or the files of the folder.

use super::kit::Field;
use loog_extension_host::{PaletteChoice, PaletteMode};
use crate::features::keys::actions::Action;
use std::path::{Path, PathBuf};

/// Folders that are never worth listing.
const SKIPPED: [&str; 4] = [".git", "target", "node_modules", ".next"];
const MOST_FILES: usize = 20_000;

#[derive(Clone)]
pub(crate) enum Choice {
    Run(Action),
    Open(PathBuf),
    /// A display language by tag; none is the application's own text.
    Language(Option<String>),
    /// A place in the active file.
    Offset(usize),
    /// A place in another file, as a server or a diagnostic names it.
    Location(PathBuf, crate::features::language_service::reply::Span),
    Path(PathBuf, std::ops::Range<usize>),
    /// One of the code actions on offer.
    Action(usize),
    /// A font for the setting named.
    Family(&'static str, String),
    Branch { name: String, remote: bool },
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
    pub(crate) detail: String,
    pub(crate) does: Does,
}

/// A list an extension opened and answers for.
pub(crate) struct Session {
    pub(crate) owner: String,
    pub(crate) generation: u64,
    pub(crate) id: u64,
    pub(crate) mode: PaletteMode,
    /// Short labels before the field, such as the steps taken.
    pub(crate) tags: Vec<String>,
    /// What the session is doing, when it is not idle.
    pub(crate) note: Option<String>,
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
    pub(crate) selected: usize,
    /// The first row in view.
    pub(crate) top: usize,
    pub(crate) placeholder: String,
    pub(crate) session: Option<Session>,
}

impl Palette {
    pub(crate) fn new(items: Vec<Item>, placeholder: &'static str) -> Palette {
        let shown = (0..items.len()).collect();
        Palette {
            field: Field::default(),
            items,
            shown,
            selected: 0,
            top: 0,
            placeholder: placeholder.to_owned(),
            session: None,
        }
    }

    /// Call after the text of the field changed.
    pub(crate) fn filter(&mut self) {
        // What is typed into a list that does not filter is the answer itself.
        if self.session.as_ref().is_some_and(|session| !session.filters()) {
            return;
        }
        let query = self.field.text().to_lowercase();
        let mut scored: Vec<(usize, usize)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let title = score(&item.title.to_lowercase(), &query);
                let detail = score(&item.detail.to_lowercase(), &query).map(|s| s + 1000);
                title.into_iter().chain(detail).min().map(|s| (s, index))
            })
            .collect();
        scored.sort_unstable();
        self.shown = scored.into_iter().map(|(_, index)| index).collect();
        self.selected = 0;
        self.top = 0;
    }

    pub(crate) fn step(&mut self, by: isize) {
        // The first move in a browsing list only chooses the row already marked.
        if let Some(session) = self.session.as_mut().filter(|session| session.inactive) {
            session.inactive = false;
            return;
        }
        if !self.shown.is_empty() {
            let count = self.shown.len() as isize;
            self.selected = (self.selected as isize + by).rem_euclid(count) as usize;
        }
    }

    pub(crate) fn choice(&self, row: usize) -> Option<Choice> {
        self.shown.get(row).map(|&index| self.items[index].choice.clone())
    }
}

/// How well `query` matches, lower being better: the letters in order, counting
/// what lies between them.
fn score(text: &str, query: &str) -> Option<usize> {
    if query.is_empty() {
        return Some(0);
    }
    if let Some(at) = text.find(query) {
        return Some(at);
    }
    let mut rest = text.char_indices();
    let mut gaps = 0;
    let mut previous = None;
    for wanted in query.chars().filter(|c| !c.is_whitespace()) {
        let (at, _) = rest.find(|&(_, c)| c == wanted)?;
        gaps += previous.map_or(at, |p| at - p - 1);
        previous = Some(at);
    }
    Some(100 + gaps)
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
            items.push(Item { title: name, detail, shortcut: String::new(), choice: Choice::Open(path) });
        }
    }
    items.sort_by(|a, b| (&a.detail, &a.title).cmp(&(&b.detail, &b.title)));
    items
}

#[cfg(test)]
mod tests {
    use super::score;

    #[test]
    fn closer_matches_rank_first() {
        assert!(score("save all", "save") < score("select all", "sal"));
        assert_eq!(score("abc", "d"), None);
        assert!(score("split right", "spr").is_some());
    }
}
