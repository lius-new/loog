//! Blame of the files open in the editor. It is read in the background and
//! kept so that the line the caret is on can name the commit that last
//! changed it.

use std::path::PathBuf;
use std::sync::Arc;

use super::BlameLine;

/// What a blame was read for. Another head or another saved text is another
/// blame, so a result is only shown for the key it was asked with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlameKey {
    pub path: PathBuf,
    /// The commit HEAD was at; a new commit changes who last touched a line.
    pub head: Option<String>,
    /// Which lifetime and which text of the document was on disk.
    pub revision: (u64, u64),
}

/// How many files keep their blame; the newest are kept.
const CACHED_FILES: usize = 8;

#[derive(Clone, Debug, Default)]
pub struct BlameCache {
    /// Oldest first, one entry per path.
    files: Vec<(BlameKey, Arc<[BlameLine]>)>,
    pending: Vec<BlameKey>,
}

impl BlameCache {
    /// The blame read for exactly `key`: one entry per line of the file.
    pub fn lines(&self, key: &BlameKey) -> Option<&Arc<[BlameLine]>> {
        self.files
            .iter()
            .find(|(known, _)| known == key)
            .map(|(_, lines)| lines)
    }

    /// Claims reading `key`. False, changing nothing, when it is already read
    /// or somebody is reading it.
    pub fn begin(&mut self, key: &BlameKey) -> bool {
        if self.lines(key).is_some() || self.pending.contains(key) {
            return false;
        }
        self.pending.push(key.clone());
        true
    }

    /// Stores what was read for `key`. A file Git cannot blame is stored as no
    /// lines, so it is not asked again until its key changes.
    pub fn finish(&mut self, key: BlameKey, lines: Vec<BlameLine>) {
        self.pending.retain(|pending| pending != &key);
        self.files.retain(|(known, _)| known.path != key.path);
        if self.files.len() >= CACHED_FILES {
            self.files.remove(0);
        }
        self.files.push((key, lines.into()));
    }
}

/// Git blames lines that are not committed yet on the all-zero commit.
pub fn is_uncommitted(line: &BlameLine) -> bool {
    line.oid.bytes().all(|byte| byte == b'0')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(path: &str, version: u64) -> BlameKey {
        BlameKey {
            path: PathBuf::from(path),
            head: Some("abc".into()),
            revision: (1, version),
        }
    }

    fn line(oid: &str) -> BlameLine {
        BlameLine {
            oid: oid.into(),
            original_line: 1,
            final_line: 1,
            author: "Li Na".into(),
            author_time: 0,
            summary: "subject".into(),
        }
    }

    #[test]
    fn a_key_is_read_once_and_found_only_by_its_own_key() {
        let mut cache = BlameCache::default();
        let first = key("a.rs", 1);
        assert!(cache.begin(&first));
        assert!(!cache.begin(&first), "already being read");
        cache.finish(first.clone(), vec![line("1234")]);
        assert!(!cache.begin(&first), "already read");
        assert_eq!(cache.lines(&first).map(|lines| lines.len()), Some(1));
        assert!(cache.lines(&key("a.rs", 2)).is_none());
        assert!(cache.begin(&key("a.rs", 2)));
    }

    #[test]
    fn a_new_blame_of_a_file_replaces_the_old_one() {
        let mut cache = BlameCache::default();
        cache.finish(key("a.rs", 1), vec![line("1234")]);
        cache.finish(key("a.rs", 2), vec![line("5678"), line("5678")]);
        assert!(cache.lines(&key("a.rs", 1)).is_none());
        assert_eq!(
            cache.lines(&key("a.rs", 2)).map(|lines| lines.len()),
            Some(2)
        );
    }

    #[test]
    fn only_the_newest_files_are_kept() {
        let mut cache = BlameCache::default();
        for n in 0..=CACHED_FILES {
            cache.finish(key(&format!("{n}.rs"), 1), vec![line("1234")]);
        }
        assert!(cache.lines(&key("0.rs", 1)).is_none());
        assert!(cache.lines(&key("1.rs", 1)).is_some());
        assert!(
            cache
                .lines(&key(&format!("{CACHED_FILES}.rs"), 1))
                .is_some()
        );
    }

    #[test]
    fn the_all_zero_commit_is_not_committed_yet() {
        assert!(is_uncommitted(&line(
            "0000000000000000000000000000000000000000"
        )));
        assert!(!is_uncommitted(&line(
            "0000000000000000000000000000000000000a00"
        )));
    }
}
