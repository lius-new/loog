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
    let mut seen = HashSet::new();
    let mut results = Results::default();
    let mut result_bytes = 0;
    let mut last_publish = Instant::now();
    for root in request.roots {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let root = source.normalize(&root);
        if !source.is_directory(&root) {
            record_error(
                &mut results,
                format!("{}: folder is unavailable", root.display()),
            );
            continue;
        }
        let walk = source.walk(&root, &request.spec, matcher.clone());
        for entry in walk {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    record_error(&mut results, error.to_string());
                    continue;
                }
            };
            if !entry.is_file {
                continue;
            }
            let relative = entry.path().strip_prefix(&root).unwrap_or(entry.path());
            if !matcher.includes(relative) {
                continue;
            }
            let mut path = source.normalize(entry.path());
            if !seen.insert(path.clone()) {
                continue;
            }
            let remaining = MAX_MATCHES.saturating_sub(results.matches);
            let open_buffer = buffers.get(&path);
            if let Some(buffer) = open_buffer {
                path = buffer.path.clone();
            }
            let Some((mut matches, content_hash)) = file_matches(
                source,
                &matcher,
                open_buffer,
                &path,
                cancel,
                remaining,
                &mut results,
            ) else {
                continue;
            };
            if matches.len() > remaining {
                results.limit_hit = true;
                matches.truncate(remaining);
            }
            if !matches.is_empty()
                && !accept_matches(
                    &mut results,
                    &mut result_bytes,
                    (path, &root),
                    matches,
                    content_hash,
                )
            {
                break;
            }
            if last_publish.elapsed() >= Duration::from_millis(60) {
                publish(results.clone());
                last_publish = Instant::now();
            }
            if results.limit_hit {
                break;
            }
        }
        if results.limit_hit {
            break;
        }
    }
    results.files.sort_by(|a, b| a.path.cmp(&b.path));
    results.cancelled = cancel.load(Ordering::Relaxed);
    results.complete = true;
    publish(results);
    Ok(())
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
