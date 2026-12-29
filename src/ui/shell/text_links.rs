//! Links by pointer: with Ctrl held, a file or folder path in the text that
//! names something, or a word a server can find the definition of, is
//! underlined, and a click on it goes there.

use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use super::language::Question;
use super::*;
use crate::features::language_service::reply;
use crate::features::providers::Feature;

/// The word under the pointer and what it leads to.
pub(crate) struct Link {
    pub(super) pane: PaneId,
    pub(super) file: FileId,
    pub(super) version: u64,
    /// The text to underline: the whole path, or the word.
    pub(super) shown: Range<usize>,
    /// A server's answer is still awaited, and nothing is underlined yet.
    pub(super) asked: Option<Question>,
}

/// What a path in the text names.
#[derive(Debug, PartialEq)]
enum Found {
    File { path: PathBuf, line: Option<u32>, column: u32 },
    Folder(PathBuf),
}

impl Shell {
    fn link_held(&self) -> bool {
        loog_render::platform::win32::modifiers_held().ctrl || cfg!(test) && self.ctrl_held
    }

    /// The path under `offset` of the file in `pane`, if it names something.
    fn path_under(&self, pane: PaneId, offset: usize) -> Option<(Range<usize>, Found)> {
        let editor = self.workspace.editor(pane)?;
        let text = editor.buffer().text();
        let word = editor.word_range(offset);
        if word.is_empty() || !word.contains(&offset) {
            return None;
        }
        // COMPAT(native-word-paths): This resolver reads native files. Provided
        // resources require provider path resolution; keep native probing local
        // until that consumer migrates. No removal version is scheduled.
        let file = self.workspace.pane_document(pane)?;
        let beside = self.workspace.core.documents.get(&file)?.meta.resource.local_path()?.parent();
        path_at(&text, &word, beside, &self.explorer.roots())
    }

    /// Follows the pointer: looks at the word under it while Ctrl is held, and
    /// forgets it when either is gone. Returns whether the underline changed.
    pub(super) fn watch_link(&mut self, over: Option<(PaneId, usize)>) -> bool {
        let over = over.filter(|_| self.link_held());
        let Some((pane, offset)) = over else {
            return self.link.take().is_some();
        };
        if self.link.as_ref().is_some_and(|link| link.pane == pane && link.shown.contains(&offset)) {
            return false;
        }
        let had = self.link.take().is_some();
        let Some(file) = self.workspace.pane_document(pane) else { return had };
        let Some(editor) = self.workspace.editor(pane) else { return had };
        let version = editor.buffer().version();
        let word = editor.word_range(offset);
        if word.is_empty() || !word.contains(&offset) {
            return had;
        }
        if let Some((shown, _)) = self.path_under(pane, offset) {
            self.link = Some(Link { pane, file, version, shown, asked: None });
            return true;
        }
        let asked = self.question(Feature::Definition, pane, offset, serde_json::json!({}));
        if asked.is_some() {
            self.link = Some(Link { pane, file, version, shown: word, asked });
        }
        had
    }

    pub(super) fn poll_link(&mut self) -> bool {
        let Some(question) = self.link.as_ref().and_then(|link| link.asked.as_ref()) else { return false };
        let progress = question.handle.poll();
        if !progress.finished {
            return false;
        }
        let found = progress
            .usable(Feature::Definition)
            .iter()
            .any(|part| !reply::locations(&part.value, part.encoding).is_empty());
        if !found {
            self.link = None;
            return false;
        }
        if let Some(link) = &mut self.link {
            link.asked = None;
        }
        true
    }

    /// What is underlined in `pane`.
    pub(super) fn link_in(&self, pane: PaneId) -> Option<Range<usize>> {
        let link = self.link.as_ref().filter(|link| link.pane == pane && link.asked.is_none())?;
        let same = self.workspace.pane_document(pane) == Some(link.file)
            && self.workspace.editor(pane).is_some_and(|editor| editor.buffer().version() == link.version);
        same.then(|| link.shown.clone())
    }

    /// Ctrl+click on the text: a path is opened, anything else is asked of the
    /// servers as Go to Definition.
    pub(super) fn follow_link(&mut self, pane: PaneId, offset: usize) {
        self.link = None;
        match self.path_under(pane, offset) {
            Some((_, Found::Folder(path))) => self.run(Command::RevealInTree(path)),
            Some((_, Found::File { path, line: None, .. })) => self.jump(path, |_| 0..0),
            Some((_, Found::File { path, line: Some(line), column })) => {
                self.jump(path, move |text| {
                    let at = byte_at(text, line, column);
                    at..at
                })
            }
            None => self.go_to_definition(),
        }
    }
}

/// The byte offset of a line and a column counted in characters, both from one.
fn byte_at(text: &str, line: u32, column: u32) -> usize {
    let mut start = 0;
    for (number, content) in (1..).zip(text.split_inclusive('\n')) {
        if number == line {
            let within = content.trim_end_matches(['\r', '\n']);
            let along = within.char_indices().nth(column.saturating_sub(1) as usize);
            return start + along.map_or(within.len(), |(at, _)| at);
        }
        start += content.len();
    }
    text.len()
}

/// The path around `word` in `text`, if it names a file or folder: the text it
/// spans, and where to go. A relative path is looked for beside the document,
/// then in each workspace folder; `:line` and `:line:column` may follow a file.
fn path_at(
    text: &str,
    word: &Range<usize>,
    directory: Option<&Path>,
    roots: &[PathBuf],
) -> Option<(Range<usize>, Found)> {
    let span = path_span(text, word)?;
    let (spec, line, column) = split_position(&text[span.clone()]);
    if spec.is_empty() || spec.contains("://") || !spec.contains(['/', '\\', '.']) {
        return None;
    }
    let path = resolve(Path::new(spec), directory, roots)?;
    if path.is_dir() {
        return Some((span, Found::Folder(path)));
    }
    Some((span, Found::File { path, line, column: column.unwrap_or(1) }))
}

/// The run of path characters around `word`, without the punctuation of the
/// sentence or code it sits in.
fn path_span(text: &str, word: &Range<usize>) -> Option<Range<usize>> {
    let is_path = |c: char| {
        !c.is_whitespace()
            && !matches!(
                c,
                '"' | '\''
                    | '`'
                    | '<'
                    | '>'
                    | '('
                    | ')'
                    | '['
                    | ']'
                    | '{'
                    | '}'
                    | '|'
                    | ','
                    | ';'
                    | '*'
                    | '?'
                    | '='
            )
    };
    let start = text.get(..word.start)?;
    let after = text.get(word.end..)?;
    let from = start
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_path(*c))
        .last()
        .map_or(word.start, |(at, _)| at);
    let to = word.end
        + after
            .char_indices()
            .take_while(|(_, c)| is_path(*c))
            .last()
            .map_or(0, |(at, c)| at + c.len_utf8());
    let mut span = from..to;
    while span.end > word.end && text[span.clone()].ends_with(['.', ':', '!']) {
        span.end -= 1;
    }
    (span.start < span.end).then_some(span)
}

/// `path`, `path:line` or `path:line:column`, taken apart. A drive letter's
/// colon is not a position.
fn split_position(spec: &str) -> (&str, Option<u32>, Option<u32>) {
    fn number(rest: &str) -> Option<(&str, u32)> {
        let (head, digits) = rest.rsplit_once(':')?;
        (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
            .then(|| digits.parse().ok().map(|n| (head, n)))
            .flatten()
    }
    let Some((head, last)) = number(spec) else {
        return (spec, None, None);
    };
    match number(head) {
        Some((path, line)) => (path, Some(line), Some(last)),
        None => (head, Some(last), None),
    }
}

/// The file or folder `path` names, if there is one.
fn resolve(path: &Path, directory: Option<&Path>, roots: &[PathBuf]) -> Option<PathBuf> {
    if path.is_absolute() {
        return path.exists().then(|| normalize(path));
    }
    directory
        .into_iter()
        .chain(roots.iter().map(PathBuf::as_path))
        .map(|base| base.join(path))
        .find(|candidate| candidate.exists())
        .map(|found| normalize(&found))
}

/// `path` without `.` and `..` parts, so the same file is not opened twice
/// under two spellings.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span_of(text: &str, word: &str) -> String {
        let at = text.find(word).unwrap();
        let span = path_span(text, &(at..at + word.len())).unwrap();
        text[span].to_owned()
    }

    #[test]
    fn a_path_is_the_run_of_path_characters_around_the_word() {
        assert_eq!(
            span_of("see ./src/app/mod.rs for it", "app"),
            "./src/app/mod.rs"
        );
        // A space ends the path: quote-free paths with spaces are not guessed at.
        assert_eq!(span_of(r#"open("../a b/c.txt")"#, "c"), "b/c.txt");
        assert_eq!(
            span_of("in C:\\dir\\file.rs:12:3.", "file"),
            "C:\\dir\\file.rs:12:3"
        );
        assert_eq!(span_of("mod.rs, then", "mod"), "mod.rs");
    }

    #[test]
    fn a_position_after_the_path_is_split_off_but_a_drive_letter_is_not() {
        assert_eq!(split_position("a/b.rs"), ("a/b.rs", None, None));
        assert_eq!(split_position("a/b.rs:12"), ("a/b.rs", Some(12), None));
        assert_eq!(split_position("a/b.rs:12:3"), ("a/b.rs", Some(12), Some(3)));
        assert_eq!(split_position("C:\\a\\b.rs"), ("C:\\a\\b.rs", None, None));
        assert_eq!(
            split_position("C:\\a\\b.rs:7"),
            ("C:\\a\\b.rs", Some(7), None)
        );
    }

    #[test]
    fn dots_in_a_path_are_resolved_away() {
        assert_eq!(
            normalize(Path::new("a/./b/../c.rs")),
            PathBuf::from("a").join("c.rs")
        );
    }

    #[test]
    fn a_path_that_names_a_file_or_folder_is_a_link() {
        let dir = std::env::temp_dir().join(format!("loog-link-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("note.txt"), "x").unwrap();
        let text = "see sub/note.txt:4:2 and sub/missing.txt and ./sub/ and sub";
        let word = |w: &str| {
            let at = text.find(w).unwrap();
            at..at + w.len()
        };
        let (shown, found) = path_at(text, &word("note"), Some(&dir), &[]).unwrap();
        assert_eq!(&text[shown], "sub/note.txt:4:2");
        assert_eq!(found, Found::File { path: dir.join("sub").join("note.txt"), line: Some(4), column: 2 });
        assert_eq!(byte_at("a\r\n\u{4e2d}bc\r\n", 2, 2), 6);
        // Found in a workspace folder when not beside the document.
        assert!(path_at(text, &word("note"), None, std::slice::from_ref(&dir)).is_some());
        assert!(path_at(text, &word("missing"), Some(&dir), &[]).is_none());
        // A folder is a link to show in the Explorer.
        let at = text.find("./sub/").unwrap() + 3;
        let (_, found) = path_at(text, &(at..at + 3), Some(&dir), &[]).unwrap();
        assert!(matches!(found, Found::Folder(path) if path == dir.join("sub")));
        // A word with no separator or extension is left to the language server.
        assert!(path_at("sub", &(0..3), Some(&dir), &[]).is_none());
        // An absolute path needs no base.
        let absolute = format!("{}", dir.join("sub").join("note.txt").display());
        assert!(
            path_at(
                &absolute,
                &(absolute.len() - 6..absolute.len() - 2),
                None,
                &[]
            )
            .is_some()
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
