//! Bounded cancellable search; all disk operations are injected.
use super::ports::SearchSourcePort;
use super::{FileMatches, Matcher, Request, Results, hash, stream};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_MATCHES: usize = 10_000;
pub const MAX_FILES: usize = 5_000;

/// Publications are cumulative snapshots, safe for a latest-only UI mailbox.
pub fn run(
    source: &dyn SearchSourcePort,
    request: Request,
    cancel: &AtomicBool,
    mut publish: impl FnMut(Results),
) -> Result<(), String> {
    let matcher = Arc::new(Matcher::new(&request.spec)?);
    let buffers = request
        .buffers
        .into_iter()
        .map(|buffer| (source.normalize(&buffer.path), buffer))
        .collect::<HashMap<_, _>>();
    let mut run = Run {
        source,
        matcher: &matcher,
        buffers,
        cancel,
        seen: HashSet::new(),
        results: Results::default(),
        result_bytes: 0,
    };
    let mut last_publish = Instant::now();
    for root in request.roots {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let root = source.normalize(&root);
        if !source.is_directory(&root) {
            record_error(
                &mut run.results,
                format!("{}: folder is unavailable", root.display()),
            );
            continue;
        }
        let walk = source.walk(&root, &request.spec, matcher.clone());
        for entry in walk {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            match run.visit(entry, &root) {
                Visit::Skip => continue,
                Visit::Stop => break,
                Visit::Done => {}
            }
            if last_publish.elapsed() >= Duration::from_millis(60) {
                publish(run.results.clone());
                last_publish = Instant::now();
            }
            if run.results.limit_hit {
                break;
            }
        }
        if run.results.limit_hit {
            break;
        }
    }
    let mut results = run.results;
    results.files.sort_by(|a, b| a.path.cmp(&b.path));
    results.cancelled = cancel.load(Ordering::Relaxed);
    results.complete = true;
    publish(results);
    Ok(())
}

/// What to do after one walked entry.
enum Visit {
    /// Nothing was recorded; go to the next entry.
    Skip,
    /// The entry was searched; publish if it is time.
    Done,
    /// The result limits were reached; leave this folder.
    Stop,
}

/// The state of one search over its folders.
struct Run<'a> {
    source: &'a dyn SearchSourcePort,
    matcher: &'a Matcher,
    buffers: HashMap<std::path::PathBuf, super::BufferSnapshot>,
    cancel: &'a AtomicBool,
    seen: HashSet<std::path::PathBuf>,
    results: Results,
    result_bytes: usize,
}

impl Run<'_> {
    /// Searches one walked entry of `root` and records what it finds.
    fn visit(
        &mut self,
        entry: Result<super::ports::SourceEntry, String>,
        root: &std::path::Path,
    ) -> Visit {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                record_error(&mut self.results, error.to_string());
                return Visit::Skip;
            }
        };
        if !entry.is_file {
            return Visit::Skip;
        }
        let relative = entry.path().strip_prefix(root).unwrap_or(entry.path());
        if !self.matcher.includes(relative) {
            return Visit::Skip;
        }
        let mut path = self.source.normalize(entry.path());
        if !self.seen.insert(path.clone()) {
            return Visit::Skip;
        }
        let remaining = MAX_MATCHES.saturating_sub(self.results.matches);
        let open_buffer = self.buffers.get(&path);
        if let Some(buffer) = open_buffer {
            path = buffer.path.clone();
        }
        let Some((mut matches, content_hash)) = file_matches(
            self.source,
            self.matcher,
            open_buffer,
            &path,
            self.cancel,
            remaining,
            &mut self.results,
        ) else {
            return Visit::Skip;
        };
        if matches.len() > remaining {
            self.results.limit_hit = true;
            matches.truncate(remaining);
        }
        if !matches.is_empty()
            && !accept_matches(
                &mut self.results,
                &mut self.result_bytes,
                (path, root),
                matches,
                content_hash,
            )
        {
            return Visit::Stop;
        }
        Visit::Done
    }
}

/// The matches of one file and its content hash, or `None` after counting why
/// it was skipped.
fn file_matches(
    source: &dyn SearchSourcePort,
    matcher: &Matcher,
    open_buffer: Option<&super::BufferSnapshot>,
    path: &std::path::Path,
    cancel: &AtomicBool,
    remaining: usize,
    results: &mut Results,
) -> Option<(Vec<super::Match>, u64)> {
    if let Some(streamed) = streamed_search(source, matcher, open_buffer, path, cancel, remaining) {
        match streamed {
            Ok(found) => {
                results.searched += 1;
                Some((found.matches, found.content_hash))
            }
            Err(error) => {
                count_skipped(results, error);
                None
            }
        }
    } else {
        let text = read_whole(source, open_buffer, path, results)?;
        results.searched += 1;
        Some((matcher.matches(&text, cancel, remaining + 1), hash(&text)))
    }
}

/// Searches a text too large to hold in pieces: an open document by its pieces,
/// any other file by what `open_large` gives. `None` when the file is held whole.
fn streamed_search(
    source: &dyn SearchSourcePort,
    matcher: &Matcher,
    open_buffer: Option<&super::BufferSnapshot>,
    path: &std::path::Path,
    cancel: &AtomicBool,
    remaining: usize,
) -> Option<Result<stream::Found, String>> {
    match open_buffer {
        Some(buffer) => buffer.pieces.as_ref().map(|pieces| {
            stream::search(matcher, pieces, cancel, remaining + 1)
                .map_err(|error| error.to_string())
        }),
        None => match source.open_large(path) {
            Ok(Some(large)) => Some(
                stream::search(matcher, large.as_ref(), cancel, remaining + 1).map_err(|error| {
                    if error.kind() != std::io::ErrorKind::InvalidData {
                        error.to_string()
                    } else if error.to_string() == "Binary file" {
                        "Binary file".to_owned()
                    } else {
                        "Unsupported text encoding".to_owned()
                    }
                }),
            ),
            Ok(None) => None,
            Err(error) => Some(Err(error)),
        },
    }
}

/// Counts a streamed file that was skipped, or records why it failed.
fn count_skipped(results: &mut Results, error: String) {
    match error.as_str() {
        "Binary file" => {
            results.skipped += 1;
            results.skipped_binary += 1;
        }
        "Unsupported text encoding" => {
            results.skipped += 1;
            results.skipped_encoding += 1;
        }
        _ => record_error(results, error),
    }
}

/// The whole text of a file, or `None` after counting why it was skipped.
fn read_whole(
    source: &dyn SearchSourcePort,
    open_buffer: Option<&super::BufferSnapshot>,
    path: &std::path::Path,
    results: &mut Results,
) -> Option<Arc<String>> {
    let text = if let Some(buffer) = open_buffer {
        buffer.text.clone()
    } else {
        match source.read_text(path) {
            Ok(text) => Arc::new(text),
            Err(error)
                if matches!(
                    error.as_str(),
                    "Binary file" | "Unsupported text encoding" | "File is larger than 4 MiB"
                ) =>
            {
                results.skipped += 1;
                match error.as_str() {
                    "Binary file" => results.skipped_binary += 1,
                    "Unsupported text encoding" => results.skipped_encoding += 1,
                    _ => results.skipped_large += 1,
                }
                return None;
            }
            Err(error) => {
                record_error(results, error);
                return None;
            }
        }
    };
    if text.len() > MAX_FILE_BYTES {
        results.skipped += 1;
        results.skipped_large += 1;
        return None;
    }
    if text.as_bytes().contains(&0) {
        results.skipped += 1;
        results.skipped_binary += 1;
        return None;
    }
    Some(text)
}

/// Adds a file's matches under the match and byte budgets; `false` when a budget ended the search.
fn accept_matches(
    results: &mut Results,
    result_bytes: &mut usize,
    (path, root): (std::path::PathBuf, &std::path::Path),
    mut matches: Vec<super::Match>,
    content_hash: u64,
) -> bool {
    if results.files.len() >= MAX_FILES {
        results.limit_hit = true;
        return false;
    }
    *result_bytes += path.as_os_str().len() + root.as_os_str().len();
    let mut accepted = 0;
    for found in &matches {
        let size = found.preview.len() + 96;
        if *result_bytes + size > 16 * 1024 * 1024 {
            results.limit_hit = true;
            return false;
        }
        *result_bytes += size;
        accepted += 1;
    }
    matches.truncate(accepted);
    if matches.is_empty() {
        return false;
    }
    results.matches += matches.len();
    results.files.push(Arc::new(FileMatches {
        path: path.into(),
        root: root.to_path_buf().into(),
        provider: None,
        matches,
        content_hash,
    }));
    true
}

fn record_error(results: &mut Results, error: String) {
    results.errors += 1;
    if results.first_error.is_none() {
        results.first_error = Some(error);
    }
}
