use std::path::PathBuf;

use super::error::{GitError, GitErrorKind, GitResult};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnifiedDiff<P = PathBuf> {
    pub files: Vec<FileDiff<P>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileDiff<P = PathBuf> {
    pub old_path: Option<P>,
    pub new_path: Option<P>,
    pub hunks: Vec<DiffHunk>,
    pub binary: bool,
    /// Decoded comparison: raw-byte hunk application is unavailable.
    pub encoded: bool,
    pub format_change: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffHunk {
    pub old_start: usize,
    pub old_lines: usize,
    pub new_start: usize,
    pub new_lines: usize,
    pub header: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffLine {
    Context(String),
    Addition(String),
    Deletion(String),
    NoNewline,
}

pub fn parse_unified(input: &str) -> GitResult<UnifiedDiff> {
    parse_unified_with(input, |value| Ok(super::parser::bytes_to_path(value)))
}

/// What one line of a unified diff means, in the order the lines come.
pub enum DiffEvent<P> {
    /// A new file starts; the events up to the next `File` describe it.
    File,
    OldPath(Option<P>),
    NewPath(Option<P>),
    Binary,
    /// A hunk header; its `lines` are empty and follow as `Line` events.
    Hunk(DiffHunk),
    Line(DiffLine),
}

type DiffPathParser<P> = dyn FnMut(&[u8]) -> GitResult<P>;

/// Reads a unified diff a line at a time, so a file never has to be held whole.
pub struct DiffParser<P> {
    path: Box<DiffPathParser<P>>,
    in_file: bool,
    in_hunk: bool,
    /// The bytes of a line that has not ended yet.
    carry: Vec<u8>,
    /// Whether some line was not valid UTF-8 and was read with replacement characters.
    pub lossy: bool,
}

impl DiffParser<PathBuf> {
    pub fn new() -> Self {
        Self::with_path(|value| Ok(super::parser::bytes_to_path(value)))
    }
}

impl<P> DiffParser<P> {
    pub fn with_path(path: impl FnMut(&[u8]) -> GitResult<P> + 'static) -> Self {
        Self {
            path: Box::new(path),
            in_file: false,
            in_hunk: false,
            carry: Vec::new(),
            lossy: false,
        }
    }

    /// Reads `bytes`, which may end in the middle of a line.
    pub fn feed(&mut self, bytes: &[u8], emit: &mut dyn FnMut(DiffEvent<P>)) -> GitResult<()> {
        let mut rest = bytes;
        while let Some(end) = rest.iter().position(|&byte| byte == b'\n') {
            let (line, tail) = rest.split_at(end);
            rest = &tail[1..];
            if self.carry.is_empty() {
                self.bytes_line(line, emit)?;
            } else {
                self.carry.extend_from_slice(line);
                let whole = std::mem::take(&mut self.carry);
                self.bytes_line(&whole, emit)?;
            }
        }
        self.carry.extend_from_slice(rest);
        Ok(())
    }

    /// The end of the input.
    pub fn finish(&mut self, emit: &mut dyn FnMut(DiffEvent<P>)) -> GitResult<()> {
        if !self.carry.is_empty() {
            let whole = std::mem::take(&mut self.carry);
            self.bytes_line(&whole, emit)?;
        }
        Ok(())
    }

    fn bytes_line(&mut self, line: &[u8], emit: &mut dyn FnMut(DiffEvent<P>)) -> GitResult<()> {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        match std::str::from_utf8(line) {
            Ok(line) => self.line(line, emit),
            Err(_) => {
                self.lossy = true;
                self.line(&String::from_utf8_lossy(line), emit)
            }
        }
    }

    fn line(&mut self, line: &str, emit: &mut dyn FnMut(DiffEvent<P>)) -> GitResult<()> {
        if line.starts_with("diff --git ") {
            self.in_hunk = false;
            self.in_file = true;
            emit(DiffEvent::File);
        } else if let Some(name) = line.strip_prefix("--- ") {
            let value = parse_diff_path(name, &mut self.path)?;
            self.ensure_file(emit);
            emit(DiffEvent::OldPath(value));
        } else if let Some(name) = line.strip_prefix("+++ ") {
            let value = parse_diff_path(name, &mut self.path)?;
            self.ensure_file(emit);
            emit(DiffEvent::NewPath(value));
        } else if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
            self.ensure_file(emit);
            emit(DiffEvent::Binary);
        } else if line.starts_with("@@ ") {
            let hunk = parse_hunk_header(line)?;
            self.ensure_file(emit);
            self.in_hunk = true;
            emit(DiffEvent::Hunk(hunk));
        } else if self.in_hunk {
            emit(DiffEvent::Line(match line.as_bytes().first() {
                Some(b'+') => DiffLine::Addition(line[1..].to_owned()),
                Some(b'-') => DiffLine::Deletion(line[1..].to_owned()),
                Some(b' ') => DiffLine::Context(line[1..].to_owned()),
                Some(b'\\') => DiffLine::NoNewline,
                _ => DiffLine::Context(line.to_owned()),
            }));
        }
        Ok(())
    }

    fn ensure_file(&mut self, emit: &mut dyn FnMut(DiffEvent<P>)) {
        if !self.in_file {
            self.in_file = true;
            emit(DiffEvent::File);
        }
    }
}

fn parse_unified_with<P: Default + 'static>(
    input: &str,
    path: impl FnMut(&[u8]) -> GitResult<P> + 'static,
) -> GitResult<UnifiedDiff<P>> {
    let mut result = UnifiedDiff::<P>::default();
    let mut parser = DiffParser::with_path(path);
    let mut collect = |event: DiffEvent<P>| match event {
        DiffEvent::File => result.files.push(FileDiff::default()),
        DiffEvent::OldPath(value) => result.files.last_mut().unwrap().old_path = value,
        DiffEvent::NewPath(value) => result.files.last_mut().unwrap().new_path = value,
        DiffEvent::Binary => result.files.last_mut().unwrap().binary = true,
        DiffEvent::Hunk(hunk) => result.files.last_mut().unwrap().hunks.push(hunk),
        DiffEvent::Line(line) => result
            .files
            .last_mut()
            .unwrap()
            .hunks
            .last_mut()
            .unwrap()
            .lines
            .push(line),
    };
    parser.feed(input.as_bytes(), &mut collect)?;
    parser.finish(&mut collect)?;
    Ok(result)
}

/// One hunk of a raw diff: its ranges and its exact text, header included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawHunk {
    pub old_start: usize,
    pub old_lines: usize,
    pub new_start: usize,
    pub new_lines: usize,
    pub text: String,
}

/// A single-file raw diff: the file header and its hunks, with line endings
/// kept byte for byte so a hunk can be applied back as a patch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawFileDiff {
    pub header: String,
    pub hunks: Vec<RawHunk>,
}

impl RawFileDiff {
    /// A patch of `hunk` alone, or `None` for diffs whose header does more
    /// than change lines (creating, deleting or renaming the file).
    pub fn patch(&self, hunk: &RawHunk) -> Option<String> {
        let plain = !self.header.lines().any(|line| {
            [
                "new file mode",
                "deleted file mode",
                "rename from",
                "copy from",
                "Binary files",
                "GIT binary patch",
            ]
            .iter()
            .any(|prefix| line.starts_with(prefix))
        });
        plain.then(|| format!("{}{}", self.header, hunk.text))
    }
}

/// `hunk` with only some of its changed lines, as a hunk of its own: a removal
/// left out stays as context and an addition left out goes. `keep` is asked
/// with whether the line is an added one and its place among those.
pub fn part_of_hunk(hunk: &RawHunk, keep: impl Fn(bool, usize) -> bool) -> RawHunk {
    const NO_END: char = '\\';
    let mut lines = hunk.text.split_inclusive('\n').skip(1).peekable();
    let (mut removed, mut added) = (0, 0);
    let adds_follow = (0..hunk.new_lines).any(|at| keep(true, at));
    let (mut body, mut old, mut new) = (String::new(), 0, 0);
    while let Some(line) = lines.next() {
        // The marker that a line has no line end belongs to that line.
        let marker = lines.next_if(|next| next.starts_with(NO_END)).unwrap_or_default();
        let rest = &line[1.min(line.len())..];
        if line.starts_with('-') {
            if keep(false, removed) {
                body.extend([line, marker]);
                old += 1;
            } else if !marker.is_empty() && adds_follow {
                // Lines go after it now, so it gains its line end.
                body.extend(["-", rest, marker, "+", rest]);
                (old, new) = (old + 1, new + 1);
            } else {
                body.extend([" ", rest, marker]);
                (old, new) = (old + 1, new + 1);
            }
            removed += 1;
        } else if line.starts_with('+') {
            if keep(true, added) {
                body.extend([line, marker]);
                new += 1;
            }
            added += 1;
        }
    }
    // Where a side has no lines, the number is the line before it.
    let old_start = hunk.old_start;
    let new_start = match (old, new) {
        (0, _) => old_start + 1,
        (_, 0) => old_start - 1,
        _ => old_start,
    };
    RawHunk {
        old_start,
        old_lines: old,
        new_start,
        new_lines: new,
        text: format!("@@ -{old_start},{old} +{new_start},{new} @@\n{body}"),
    }
}

pub fn split_raw_diff(input: &str) -> GitResult<RawFileDiff> {
    let mut result = RawFileDiff::default();
    for line in input.split_inclusive('\n') {
        if line.starts_with("@@ ") {
            let hunk = parse_hunk_header(line.trim_end())?;
            result.hunks.push(RawHunk {
                old_start: hunk.old_start,
                old_lines: hunk.old_lines,
                new_start: hunk.new_start,
                new_lines: hunk.new_lines,
                text: line.to_owned(),
            });
        } else if let Some(hunk) = result.hunks.last_mut() {
            hunk.text.push_str(line);
        } else {
            result.header.push_str(line);
        }
    }
    Ok(result)
}

fn parse_diff_path<P>(
    value: &str,
    path: &mut impl FnMut(&[u8]) -> GitResult<P>,
) -> GitResult<Option<P>> {
    let value = unquote_name(value)?;
    if value == b"/dev/null" {
        Ok(None)
    } else {
        Ok(Some(path(
            value
                .strip_prefix(b"a/")
                .or_else(|| value.strip_prefix(b"b/"))
                .unwrap_or(&value),
        )?))
    }
}

fn unquote_name(value: &str) -> GitResult<Vec<u8>> {
    if !value.starts_with('"') {
        return Ok(value
            .split('\t')
            .next()
            .unwrap_or(value)
            .as_bytes()
            .to_vec());
    }
    let invalid = || GitError::new(GitErrorKind::InvalidOutput, "Invalid quoted Git filename");
    let input = value.as_bytes();
    let mut output = Vec::new();
    let mut index = 1;
    while let Some(&byte) = input.get(index) {
        index += 1;
        match byte {
            b'"' => {
                return if index == input.len() || input[index] == b'\t' {
                    Ok(output)
                } else {
                    Err(invalid())
                };
            }
            b'\\' => {
                let escaped = *input.get(index).ok_or_else(invalid)?;
                index += 1;
                output.push(match escaped {
                    b'\\' | b'"' => escaped,
                    b'a' => 7,
                    b'b' => 8,
                    b'f' => 12,
                    b'n' => 10,
                    b'r' => 13,
                    b't' => 9,
                    b'v' => 11,
                    b'0'..=b'3' => {
                        let digits = input.get(index..index + 2).ok_or_else(invalid)?;
                        if !digits.iter().all(|byte| (b'0'..=b'7').contains(byte)) {
                            return Err(invalid());
                        }
                        index += 2;
                        (escaped - b'0') * 64 + (digits[0] - b'0') * 8 + (digits[1] - b'0')
                    }
                    _ => return Err(invalid()),
                });
            }
            _ => output.push(byte),
        }
    }
    Err(invalid())
}

fn parse_hunk_header(value: &str) -> GitResult<DiffHunk> {
    let end = value[3..]
        .find(" @@")
        .map(|offset| offset + 3)
        .ok_or_else(|| GitError::new(GitErrorKind::InvalidOutput, "Invalid diff hunk header."))?;
    let range = &value[3..end];
    let mut parts = range.split_whitespace();
    let (old_start, old_lines) = parse_range(parts.next(), '-')?;
    let (new_start, new_lines) = parse_range(parts.next(), '+')?;
    Ok(DiffHunk {
        old_start,
        old_lines,
        new_start,
        new_lines,
        header: value[end + 3..].trim().to_owned(),
        lines: Vec::new(),
    })
}

fn parse_range(value: Option<&str>, prefix: char) -> GitResult<(usize, usize)> {
    let value = value
        .and_then(|value| value.strip_prefix(prefix))
        .ok_or_else(|| GitError::new(GitErrorKind::InvalidOutput, "Invalid diff range."))?;
    let mut values = value.split(',');
    let start = values
        .next()
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| GitError::new(GitErrorKind::InvalidOutput, "Invalid diff range start."))?;
    let count = values
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1);
    Ok((start, count))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_names_decode_octal_escapes_to_raw_bytes() {
        assert_eq!(unquote_name("\"a/\\377\"").unwrap(), b"a/\xff");
    }

    #[test]
    fn parses_file_and_hunk_ranges() {
        let diff = parse_unified(
            "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,3 @@ heading\n same\n-old\n+new\n+more\n",
        )
        .unwrap();
        assert_eq!(diff.files.len(), 1);
        assert_eq!(diff.files[0].new_path, Some(PathBuf::from("a.txt")));
        assert_eq!(diff.files[0].hunks[0].new_lines, 3);
    }

    #[test]
    fn raw_hunks_keep_their_bytes_and_refuse_file_level_changes() {
        let raw = "diff --git a/a.txt b/a.txt\r\nindex 1..2 100644\n--- a/a.txt\n+++ b/a.txt\n\
@@ -2 +2 @@ ctx\n-old\r\n+new\r\n@@ -5,0 +6,2 @@\n+x\n+y\n\\ No newline at end of file\n";
        let diff = split_raw_diff(raw).unwrap();
        assert_eq!(diff.hunks.len(), 2);
        assert_eq!((diff.hunks[0].old_start, diff.hunks[0].old_lines), (2, 1));
        assert_eq!((diff.hunks[1].new_start, diff.hunks[1].new_lines), (6, 2));
        let patch = diff.patch(&diff.hunks[0]).unwrap();
        assert!(patch.ends_with("@@ -2 +2 @@ ctx\n-old\r\n+new\r\n"));
        assert!(
            diff.hunks[1]
                .text
                .ends_with("\\ No newline at end of file\n")
        );

        let created = split_raw_diff(
            "diff --git a/n b/n\nnew file mode 100644\n--- /dev/null\n+++ b/n\n@@ -0,0 +1 @@\n+n\n",
        )
        .unwrap();
        assert_eq!(created.patch(&created.hunks[0]), None);
    }
}
