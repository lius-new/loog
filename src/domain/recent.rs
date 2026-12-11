//! The recent list: what the welcome screen and the project menu offer for reopening
//! something the person worked on before.
//!
//! An entry is opaque data. The application stores and shows its words and icon and
//! never interprets what it points to; the actions an entry carries say what happens
//! when it is chosen or removed. Local folders are entries the application registers
//! for itself, through the same list as an extension's.
//!
//! The list is one most-recently-used order across every owner. It holds no closure
//! and no service handle, so it can be compared, tested and written to disk.
use serde::{Deserialize, Serialize};

use crate::domain::action::{ActionRef, clip};

/// Entries in the whole list.
pub const MAX_ENTRIES: usize = 16;
/// Entries one extension may have in the list.
pub const MAX_PER_EXTENSION: usize = 8;
/// Longest key, in bytes.
pub const MAX_KEY: usize = 128;
pub const MAX_LABEL: usize = 120;
pub const MAX_DETAIL: usize = 200;
pub const MAX_ICON: usize = 256;
/// Longest extension id or package version kept with an entry, in bytes.
pub const MAX_OWNER: usize = 256;

/// The id of the action that opens a local folder; its `args` are the folder path.
pub const OPEN_FOLDER: &str = "workspace::OpenRecentFolder";
/// The id of the action that asks an extension to open one of its own entries; its
/// `args` are the entry's key. It runs only in the owner of the entry.
pub const OPEN_EXTENSION_ENTRY: &str = "extension::OpenRecent";

/// Who registered an entry, and so who handles it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Owner {
    Application,
    /// An extension, by package id.
    Extension(String),
}

/// An entry's identity: unique in the list.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RecentId {
    pub owner: Owner,
    pub key: String,
}

impl RecentId {
    pub fn new(owner: Owner, key: impl Into<String>) -> Self {
        Self {
            owner,
            key: key.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentEntry {
    pub owner: Owner,
    /// Scoped to the owner; at most [`MAX_KEY`] bytes.
    pub key: String,
    /// One line.
    pub label: String,
    /// An optional second line.
    pub detail: Option<String>,
    /// An icon string: a registered name or `svg-path:<w>x<h>:<data>`.
    pub icon: Option<String>,
    /// What choosing the entry runs.
    pub activate: ActionRef,
    /// What removing it runs; none means the list forgets the entry.
    pub remove: Option<ActionRef>,
    /// A logical clock: larger is more recent. Set by the list.
    pub last_used: u64,
    /// The version of the extension package that registered it; none for the application.
    pub version: Option<String>,
}

/// Why an entry was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    EmptyKey,
    KeyTooLong,
    TextHasLineBreak,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::EmptyKey => "a recent entry key is 1 to 128 bytes",
            Self::KeyTooLong => "a recent entry key is 1 to 128 bytes",
            Self::TextHasLineBreak => "a recent entry label and detail are one line",
        })
    }
}

impl RecentEntry {
    /// An entry for `owner`. Over-long text is cut, never rejected; an empty or over-long
    /// key, or a line break in the label or detail, is refused.
    pub fn new(
        owner: Owner,
        key: impl Into<String>,
        label: impl AsRef<str>,
    ) -> Result<Self, Refusal> {
        let key = key.into();
        if key.is_empty() {
            return Err(Refusal::EmptyKey);
        }
        if key.len() > MAX_KEY {
            return Err(Refusal::KeyTooLong);
        }
        if label.as_ref().contains(['\n', '\r']) {
            return Err(Refusal::TextHasLineBreak);
        }
        let (activate, version) = default_activation(&owner, &key);
        Ok(Self {
            owner,
            key,
            label: clip(label.as_ref(), MAX_LABEL),
            detail: None,
            icon: None,
            activate,
            remove: None,
            last_used: 0,
            version,
        })
    }

    /// A local folder, registered by the application. `key` is the folder path.
    pub fn application_folder(path: &str, label: &str, detail: Option<&str>) -> Option<Self> {
        let mut entry = Self::new(Owner::Application, path, label).ok()?;
        entry.detail = detail.map(|text| clip(text, MAX_DETAIL));
        entry.icon = Some("folder".to_owned());
        Some(entry)
    }

    pub fn with_detail(mut self, detail: impl AsRef<str>) -> Result<Self, Refusal> {
        if detail.as_ref().contains(['\n', '\r']) {
            return Err(Refusal::TextHasLineBreak);
        }
        self.detail = Some(clip(detail.as_ref(), MAX_DETAIL));
        Ok(self)
    }

    pub fn with_icon(mut self, icon: impl AsRef<str>) -> Self {
        self.icon = Some(clip(icon.as_ref(), MAX_ICON));
        self
    }

    pub fn with_version(mut self, version: impl AsRef<str>) -> Self {
        self.version = Some(clip(version.as_ref(), MAX_OWNER));
        self
    }

    pub fn id(&self) -> RecentId {
        RecentId::new(self.owner.clone(), self.key.clone())
    }
}

/// What choosing an entry runs unless its registrant says otherwise, and the package version
/// an extension's entry is tied to.
fn default_activation(owner: &Owner, key: &str) -> (ActionRef, Option<String>) {
    match owner {
        Owner::Application => (
            ActionRef::new(OPEN_FOLDER, "Open")
                .with_args(key.as_bytes())
                .default_action(),
            None,
        ),
        Owner::Extension(_) => (
            ActionRef::new(OPEN_EXTENSION_ENTRY, "Open")
                .with_args(key.as_bytes())
                .default_action(),
            None,
        ),
    }
}

/// Most recent first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecentList {
    entries: Vec<RecentEntry>,
}

impl RecentList {
    pub fn entries(&self) -> &[RecentEntry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, id: &RecentId) -> Option<&RecentEntry> {
        self.entries
            .iter()
            .find(|entry| entry.owner == id.owner && entry.key == id.key)
    }

    pub fn contains(&self, id: &RecentId) -> bool {
        self.get(id).is_some()
    }

    /// Entries of `owner`, most recent first.
    pub fn of<'a>(&'a self, owner: &'a Owner) -> impl Iterator<Item = &'a RecentEntry> {
        self.entries
            .iter()
            .filter(move |entry| &entry.owner == owner)
    }

    fn next_tick(&self) -> u64 {
        self.entries
            .iter()
            .map(|entry| entry.last_used)
            .max()
            .map_or(1, |tick| tick.saturating_add(1))
    }

    /// Put `entry` first, replacing the entry with its identity. When the list or the
    /// extension's share is full, its least recently used entry leaves first.
    pub fn remember(&mut self, mut entry: RecentEntry) {
        let tick = self.next_tick();
        entry.last_used = tick;
        self.entries
            .retain(|held| !(held.owner == entry.owner && held.key == entry.key));
        if let Owner::Extension(_) = &entry.owner {
            while self.of(&entry.owner).count() >= MAX_PER_EXTENSION {
                match self
                    .entries
                    .iter()
                    .rposition(|held| held.owner == entry.owner)
                {
                    Some(index) => {
                        self.entries.remove(index);
                    }
                    None => break,
                }
            }
        }
        self.entries.insert(0, entry);
        self.entries.truncate(MAX_ENTRIES);
    }

    /// Add `entry` after the others, as the oldest. Does nothing when the list is full or the
    /// identity is already there.
    pub fn push_back(&mut self, mut entry: RecentEntry) {
        if self.entries.len() >= MAX_ENTRIES || self.contains(&entry.id()) {
            return;
        }
        entry.last_used = self
            .entries
            .iter()
            .map(|e| e.last_used)
            .min()
            .unwrap_or(1)
            .saturating_sub(1);
        self.entries.push(entry);
    }

    /// Take the entry off the list and hand it back.
    pub fn forget(&mut self, id: &RecentId) -> Option<RecentEntry> {
        let index = self
            .entries
            .iter()
            .position(|entry| entry.owner == id.owner && entry.key == id.key)?;
        Some(self.entries.remove(index))
    }

    /// Keep the entries `keep` accepts. Returns how many were dropped.
    pub fn retain(&mut self, mut keep: impl FnMut(&RecentEntry) -> bool) -> usize {
        let before = self.entries.len();
        self.entries.retain(|entry| keep(entry));
        before - self.entries.len()
    }

    /// Change entries in place, for example to follow a renamed folder. Identity may change;
    /// when two entries end up with one identity, the more recent one is kept.
    pub fn edit(&mut self, mut change: impl FnMut(&mut RecentEntry)) {
        for entry in &mut self.entries {
            change(entry);
        }
        let mut seen = std::collections::HashSet::new();
        self.entries.retain(|entry| seen.insert(entry.id()));
    }

    /// Replace the entries of `owner` with `entries`, given most recent first. The other
    /// owners' entries and the order of the whole list are kept as far as the bounds allow.
    pub fn replace_owner(&mut self, owner: &Owner, entries: Vec<RecentEntry>) {
        self.entries.retain(|entry| &entry.owner != owner);
        for entry in entries.into_iter().rev() {
            self.remember(entry);
        }
    }

    /// The serializable form: identity, words and icon, in list order. Actions are not
    /// stored; they are rebuilt from the owner and key.
    pub fn to_stored(&self) -> Vec<StoredEntry> {
        self.entries
            .iter()
            .map(|entry| StoredEntry {
                owner: entry.owner.clone(),
                key: entry.key.clone(),
                label: entry.label.clone(),
                detail: entry.detail.clone(),
                icon: entry.icon.clone(),
                last_used: entry.last_used,
                version: entry.version.clone(),
            })
            .collect()
    }

    /// Read stored entries in list order. An entry that is not valid is dropped on its
    /// own; the others are kept, within the list's bounds.
    pub fn from_stored(stored: Vec<StoredEntry>) -> Self {
        let mut entries: Vec<RecentEntry> = Vec::new();
        for item in stored {
            let Ok(mut entry) = RecentEntry::new(item.owner, item.key, &item.label) else {
                continue;
            };
            if item
                .detail
                .as_deref()
                .is_some_and(|text| text.contains(['\n', '\r']))
            {
                continue;
            }
            entry.detail = item.detail.map(|text| clip(&text, MAX_DETAIL));
            entry.icon = item.icon.map(|text| clip(&text, MAX_ICON));
            entry.last_used = item.last_used;
            entry.version = item.version.map(|text| clip(&text, MAX_OWNER));
            if entries.iter().any(|held| held.id() == entry.id()) {
                continue;
            }
            if let Owner::Extension(_) = &entry.owner
                && entries
                    .iter()
                    .filter(|held| held.owner == entry.owner)
                    .count()
                    >= MAX_PER_EXTENSION
            {
                continue;
            }
            entries.push(entry);
            if entries.len() == MAX_ENTRIES {
                break;
            }
        }
        Self { entries }
    }
}

/// An entry as it is written to the session file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredEntry {
    pub owner: Owner,
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub last_used: u64,
    #[serde(default)]
    pub version: Option<String>,
}

#[cfg(test)]
mod tests {
    use crate::domain::recent::*;

    fn folder(name: &str) -> RecentEntry {
        RecentEntry::application_folder(name, name, None).unwrap()
    }

    fn extension(id: &str, key: &str) -> RecentEntry {
        RecentEntry::new(Owner::Extension(id.into()), key, key).unwrap()
    }

    fn keys(list: &RecentList) -> Vec<&str> {
        list.entries().iter().map(|e| e.key.as_str()).collect()
    }

    #[test]
    fn remembering_moves_an_entry_to_the_front_and_keeps_one_per_identity() {
        let mut list = RecentList::default();
        list.remember(folder("a"));
        list.remember(folder("b"));
        list.remember(folder("a"));
        assert_eq!(keys(&list), ["a", "b"]);
        assert!(list.entries()[0].last_used > list.entries()[1].last_used);
    }

    #[test]
    fn two_owners_may_use_one_key() {
        let mut list = RecentList::default();
        list.remember(extension("one", "k"));
        list.remember(extension("two", "k"));
        list.remember(folder("k"));
        assert_eq!(list.len(), 3);
    }

    #[test]
    fn the_list_is_bounded_and_the_least_recent_entry_leaves_first() {
        let mut list = RecentList::default();
        for index in 0..MAX_ENTRIES + 3 {
            list.remember(folder(&format!("w{index}")));
        }
        list.remember(folder("w5"));
        assert_eq!(list.len(), MAX_ENTRIES);
        assert_eq!(list.entries()[0].key, "w5");
        assert_eq!(list.entries()[1].key, format!("w{}", MAX_ENTRIES + 2));
    }

    #[test]
    fn an_extension_keeps_at_most_its_share() {
        let mut list = RecentList::default();
        list.remember(folder("local"));
        for index in 0..MAX_PER_EXTENSION + 2 {
            list.remember(extension("ext", &format!("k{index}")));
        }
        let own = Owner::Extension("ext".into());
        assert_eq!(list.of(&own).count(), MAX_PER_EXTENSION);
        assert!(list.of(&own).all(|e| e.key != "k0" && e.key != "k1"));
        assert!(list.contains(&RecentId::new(Owner::Application, "local")));
    }

    #[test]
    fn keys_and_text_are_checked_and_long_text_is_cut() {
        assert_eq!(
            RecentEntry::new(Owner::Application, "", "x"),
            Err(Refusal::EmptyKey)
        );
        assert_eq!(
            RecentEntry::new(Owner::Application, "k".repeat(MAX_KEY + 1), "x"),
            Err(Refusal::KeyTooLong)
        );
        assert_eq!(
            RecentEntry::new(Owner::Application, "k", "two\nlines"),
            Err(Refusal::TextHasLineBreak)
        );
        let entry = RecentEntry::new(Owner::Application, "k", "界".repeat(100)).unwrap();
        assert!(entry.label.len() <= MAX_LABEL);
        assert!(entry.label.ends_with('…'));
        let entry = entry.with_detail("d".repeat(500)).unwrap();
        assert!(entry.detail.unwrap().len() <= MAX_DETAIL);
    }

    #[test]
    fn the_default_actions_name_the_owner_and_carry_the_key() {
        let local = folder("ws");
        assert_eq!(local.activate.id, OPEN_FOLDER);
        assert_eq!(local.activate.args, b"ws");
        let remote = extension("ext", "host-1");
        assert_eq!(remote.activate.id, OPEN_EXTENSION_ENTRY);
        assert_eq!(remote.activate.args, b"host-1");
        assert!(remote.remove.is_none());
    }

    #[test]
    fn forget_retain_and_edit_change_the_list() {
        let mut list = RecentList::default();
        for name in ["a", "b", "c"] {
            list.remember(folder(name));
        }
        assert!(
            list.forget(&RecentId::new(Owner::Application, "b"))
                .is_some()
        );
        assert!(
            list.forget(&RecentId::new(Owner::Application, "b"))
                .is_none()
        );
        assert_eq!(list.retain(|entry| entry.key != "a"), 1);
        assert_eq!(keys(&list), ["c"]);

        list.remember(folder("d"));
        list.edit(|entry| entry.key = "same".into());
        assert_eq!(keys(&list), ["same"], "equal identities collapse to one");
    }

    #[test]
    fn replacing_an_owner_keeps_the_others() {
        let mut list = RecentList::default();
        list.remember(extension("ext", "old"));
        list.remember(folder("local"));
        list.replace_owner(
            &Owner::Extension("ext".into()),
            vec![extension("ext", "first"), extension("ext", "second")],
        );
        assert_eq!(list.len(), 3);
        assert!(list.contains(&RecentId::new(Owner::Application, "local")));
        assert!(!list.contains(&RecentId::new(Owner::Extension("ext".into()), "old")));
    }

    #[test]
    fn stored_entries_round_trip_and_rebuild_their_actions() {
        let mut list = RecentList::default();
        list.remember(
            extension("ext", "remote")
                .with_detail("a host")
                .unwrap()
                .with_icon("svg-path:8x8:M0 0")
                .with_version("1.2.0"),
        );
        list.remember(folder("local"));
        let json = serde_json::to_string(&list.to_stored()).unwrap();
        let restored =
            RecentList::from_stored(serde_json::from_str::<Vec<StoredEntry>>(&json).unwrap());
        assert_eq!(restored, list);
        assert_eq!(restored.entries()[1].activate.id, OPEN_EXTENSION_ENTRY);
    }

    #[test]
    fn a_bad_stored_entry_is_dropped_on_its_own() {
        let good = |key: &str| StoredEntry {
            owner: Owner::Application,
            key: key.into(),
            label: key.into(),
            detail: None,
            icon: None,
            last_used: 1,
            version: None,
        };
        let mut bad_key = good("");
        bad_key.label = "x".into();
        let mut bad_text = good("t");
        bad_text.detail = Some("two\nlines".into());
        let restored =
            RecentList::from_stored(vec![good("a"), bad_key, bad_text, good("a"), good("b")]);
        assert_eq!(keys(&restored), ["a", "b"]);
    }
}
