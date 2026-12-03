//! Writing links. The only place that knows the scheme's spelling and escaping.

use super::{OpenTarget, Place, Resource, SCHEME, View, percent};
use std::path::Path;

fn push(query: &mut Vec<String>, key: &str, value: &str) {
    query.push(format!("{key}={}", percent::encode(value)));
}

fn finish(route: &str, query: Vec<String>) -> String {
    if query.is_empty() {
        format!("{SCHEME}://{route}")
    } else {
        format!("{SCHEME}://{route}?{}", query.join("&"))
    }
}

fn place(query: &mut Vec<String>, place: &Place) {
    push(query, "line", &place.line.to_string());
    for (key, value) in [
        ("column", place.column),
        ("endLine", place.end_line),
        ("endColumn", place.end_column),
    ] {
        if let Some(value) = value {
            push(query, key, &value.to_string());
        }
    }
}

fn common(query: &mut Vec<String>, target: &OpenTarget) {
    if let Some(value) = &target.place {
        place(query, value);
    }
    match target.view {
        Some(View::Text) => push(query, "view", "text"),
        Some(View::Preview) => push(query, "view", "preview"),
        None => {}
    }
    if let Some(value) = &target.target {
        push(query, "target", value);
    }
}

/// The link that opens `path`, with the place, view and target of `target`.
pub fn open_url(path: &Path, target: &OpenTarget) -> String {
    let mut query = Vec::new();
    push(&mut query, "path", &path.to_string_lossy());
    common(&mut query, target);
    finish("open", query)
}

/// The link for a file a provider owns.
pub fn resource_url(target: &OpenTarget) -> Option<String> {
    let Resource::Provided {
        provider,
        instance,
        path,
    } = &target.resource
    else {
        return None;
    };
    let mut query = Vec::new();
    push(&mut query, "provider", provider);
    push(&mut query, "instance", instance);
    push(&mut query, "path", path);
    common(&mut query, target);
    Some(finish("resource", query))
}

/// The link that shows a commit of the repository at `repo`.
pub fn commit_url(repo: &Path, sha: &str) -> String {
    let mut query = Vec::new();
    push(&mut query, "repo", &repo.to_string_lossy());
    push(&mut query, "sha", sha);
    finish("git/commit", query)
}

/// The link that reaches `route` of the extension `id` with `params`, in order. An
/// extension asks for it so it never builds the scheme or its escaping itself.
pub fn extension_url(id: &str, route: &str, params: &[(String, String)]) -> Result<String, String> {
    if !super::valid_extension_id(id) {
        return Err("the extension id is not valid".into());
    }
    if route.is_empty()
        || route.len() > 64
        || route.starts_with('/')
        || route.ends_with('/')
        || route.contains("//")
        || !route
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'/'))
    {
        return Err("the route is not valid".into());
    }
    let mut query = Vec::new();
    for (key, value) in params {
        push(&mut query, key, value);
    }
    let url = finish(&format!("ext/{id}/{route}"), query);
    if url.len() > super::MAX_URL {
        return Err("the link is longer than 8 KiB".into());
    }
    Ok(url)
}
