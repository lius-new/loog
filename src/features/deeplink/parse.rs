//! Reading `loog://` URLs and command-line arguments.

use super::{
    Error, Install, MAX_PARAM_KEY, MAX_PARAM_VALUE, MAX_PARAMS, MAX_PARAMS_TOTAL, MAX_PATH,
    MAX_POSITION, MAX_TARGET, MAX_TEXT, MAX_URL, OpenTarget, Page, Place, Request, Resource,
    SCHEME, SearchQuery, View, percent, valid_extension_id,
};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// A command-line argument: a link, or a path with an optional place.
#[derive(Debug, PartialEq, Eq)]
pub enum Argument {
    Link(Result<Request, Error>),
    Path(PathBuf, Option<Place>),
}

/// Read one argument. `exists` says whether a path is a real file or folder,
/// so that a name such as `a.txt:12` that exists keeps its meaning and only
/// otherwise is read as `path:line`.
pub fn parse_argument(arg: &OsStr, exists: impl Fn(&Path) -> bool) -> Argument {
    if let Some(path) = arg.to_str().and_then(file_url_path) {
        return Argument::Path(path, None);
    }
    if let Some(text) = arg.to_str()
        && starts_with_scheme(text)
    {
        return Argument::Link(parse_url(text));
    }
    let whole = PathBuf::from(arg);
    let Some(text) = arg.to_str() else {
        return Argument::Path(whole, None);
    };
    if exists(&whole) {
        return Argument::Path(whole, None);
    }
    match split_place(text) {
        Some((path, place)) => Argument::Path(PathBuf::from(path), Some(place)),
        None => Argument::Path(whole, None),
    }
}

/// The path of a `file://` URL. A desktop file whose command ends in `%U` receives files in
/// this form, so they open like the paths of `%F`.
fn file_url_path(text: &str) -> Option<PathBuf> {
    let rest = text.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return None;
    }
    let decoded = super::percent::decode(path)?;
    // `file:///C:/a` names `C:`, not a folder called `C:`.
    let bytes = decoded.as_bytes();
    let path = if bytes.len() > 2 && bytes[2] == b':' && bytes[1].is_ascii_alphabetic() {
        &decoded[1..]
    } else {
        &decoded[..]
    };
    Some(PathBuf::from(path))
}

/// `path:line` or `path:line:column`, with a numeric tail and a path left.
fn split_place(text: &str) -> Option<(&str, Place)> {
    let (head, last) = text.rsplit_once(':')?;
    let last = number(last).ok()?;
    if let Some((path, middle)) = head.rsplit_once(':')
        && !path.is_empty()
        && let Ok(line) = number(middle)
    {
        return Some((
            path,
            Place {
                line,
                column: Some(last),
                ..Place::default()
            },
        ));
    }
    // A bare drive letter is not a path to cut a line from.
    if head.is_empty() || head.len() == 1 {
        return None;
    }
    Some((
        head,
        Place {
            line: last,
            ..Place::default()
        },
    ))
}

fn starts_with_scheme(text: &str) -> bool {
    scheme_rest(text).is_some()
}

fn scheme_rest(text: &str) -> Option<&str> {
    let prefix = text.get(..SCHEME.len() + 3)?;
    (prefix[..SCHEME.len()].eq_ignore_ascii_case(SCHEME) && &prefix[SCHEME.len()..] == "://")
        .then(|| &text[SCHEME.len() + 3..])
}

/// Read a `loog://` URL.
pub fn parse_url(url: &str) -> Result<Request, Error> {
    if url.len() > MAX_URL {
        return Err(Error::TooLong);
    }
    let rest = scheme_rest(url).ok_or(Error::NotALink)?;
    if rest
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '"')
    {
        return Err(Error::Malformed(
            "a space, quote or control character must be percent-encoded",
        ));
    }
    if rest.contains('#') {
        return Err(Error::Malformed("a link has no fragment"));
    }
    let (route, query) = rest.split_once('?').unwrap_or((rest, ""));
    let segments = route
        .trim_end_matches('/')
        .split('/')
        .map(percent::decode)
        .collect::<Option<Vec<_>>>()
        .ok_or(Error::Malformed("bad percent escape"))?;
    let params = parse_query(query)?;
    let segment = |index: usize| segments.get(index).map(String::as_str);
    match (segment(0), segment(1)) {
        (Some("open"), None) => open(&params),
        (Some("resource"), None) => resource(&params),
        (Some("search"), None) => search(&params),
        (Some("clone"), None) => clone(&params),
        (Some("page"), Some(name)) if segments.len() == 2 => page(name, &params),
        (Some("git"), Some("commit")) if segments.len() == 2 => git_commit(&params),
        (Some("ext"), Some(id)) if segments.len() >= 3 => extension(id, &segments[2..], params),
        (Some(first), _) if !first.is_empty() => Err(Error::UnknownRoute(
            segments
                .iter()
                .take(2)
                .cloned()
                .collect::<Vec<_>>()
                .join("/"),
        )),
        _ => Err(Error::Missing("route")),
    }
}

fn parse_query(query: &str) -> Result<Vec<(String, String)>, Error> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for part in query.split('&').filter(|part| !part.is_empty()) {
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        let key = percent::decode(key).ok_or(Error::Malformed("bad percent escape"))?;
        let value = percent::decode(value).ok_or(Error::Malformed("bad percent escape"))?;
        if value.contains('\0') || key.contains('\0') {
            return Err(Error::Malformed("a value contains NUL"));
        }
        if pairs.iter().any(|(existing, _)| *existing == key) {
            return Err(Error::Malformed("a parameter is repeated"));
        }
        pairs.push((key, value));
    }
    Ok(pairs)
}

fn get<'a>(params: &'a [(String, String)], key: &str) -> Option<&'a str> {
    params
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

fn number(text: &str) -> Result<usize, Error> {
    match text.parse::<usize>() {
        Ok(value) if (1..=MAX_POSITION).contains(&value) => Ok(value),
        _ => Err(Error::Invalid("line or column")),
    }
}

fn flag(params: &[(String, String)], key: &'static str) -> Result<bool, Error> {
    match get(params, key) {
        None | Some("0") | Some("false") => Ok(false),
        Some("1") | Some("true") => Ok(true),
        Some(_) => Err(Error::Invalid(key)),
    }
}

/// Text without control characters and at most `max` bytes.
fn text<'a>(
    params: &'a [(String, String)],
    key: &'static str,
    max: usize,
) -> Result<Option<&'a str>, Error> {
    match get(params, key) {
        None => Ok(None),
        Some(value) if value.len() <= max && !value.chars().any(char::is_control) => {
            Ok(Some(value))
        }
        Some(_) => Err(Error::Invalid(key)),
    }
}

fn required<'a>(
    params: &'a [(String, String)],
    key: &'static str,
    max: usize,
) -> Result<&'a str, Error> {
    match text(params, key, max)? {
        Some(value) if !value.is_empty() => Ok(value),
        Some(_) | None => Err(Error::Missing(key)),
    }
}

fn absolute_path(params: &[(String, String)], key: &'static str) -> Result<PathBuf, Error> {
    let value = required(params, key, MAX_PATH)?;
    let path = PathBuf::from(value);
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(Error::Invalid(key))
    }
}

fn place(params: &[(String, String)]) -> Result<Option<Place>, Error> {
    let Some(line) = get(params, "line") else {
        return Ok(None);
    };
    let optional = |key| get(params, key).map(number).transpose();
    Ok(Some(Place {
        line: number(line)?,
        column: optional("column")?,
        end_line: optional("endLine")?,
        end_column: optional("endColumn")?,
    }))
}

fn open(params: &[(String, String)]) -> Result<Request, Error> {
    let view = match get(params, "view") {
        None => None,
        Some("text") => Some(View::Text),
        Some("preview") => Some(View::Preview),
        Some(_) => return Err(Error::Invalid("view")),
    };
    Ok(Request::Open(OpenTarget {
        resource: Resource::Native(absolute_path(params, "path")?),
        place: place(params)?,
        view,
        target: text(params, "target", MAX_TARGET)?
            .filter(|target| !target.is_empty())
            .map(str::to_owned),
    }))
}

fn resource(params: &[(String, String)]) -> Result<Request, Error> {
    let view = match get(params, "view") {
        None => None,
        Some("text") => Some(View::Text),
        Some("preview") => Some(View::Preview),
        Some(_) => return Err(Error::Invalid("view")),
    };
    Ok(Request::Open(OpenTarget {
        resource: Resource::Provided {
            provider: required(params, "provider", 256)?.to_owned(),
            instance: required(params, "instance", 1024)?.to_owned(),
            path: required(params, "path", MAX_PATH)?.to_owned(),
        },
        place: place(params)?,
        view,
        target: text(params, "target", MAX_TARGET)?
            .filter(|target| !target.is_empty())
            .map(str::to_owned),
    }))
}

fn search(params: &[(String, String)]) -> Result<Request, Error> {
    Ok(Request::Search(SearchQuery {
        text: required(params, "q", MAX_TEXT)?.to_owned(),
        regex: flag(params, "regex")?,
        case_sensitive: flag(params, "case")?,
        whole_word: flag(params, "word")?,
        include: text(params, "include", MAX_TEXT)?.map(str::to_owned),
        exclude: text(params, "exclude", MAX_TEXT)?.map(str::to_owned),
    }))
}

fn page(name: &str, params: &[(String, String)]) -> Result<Request, Error> {
    let page = Page::from_name(name).ok_or_else(|| Error::UnknownRoute(format!("page/{name}")))?;
    let (query, install) = if page == Page::Extensions {
        let install = match text(params, "install", 128)? {
            Some(id) if valid_extension_id(id) => Some(Install {
                id: id.to_owned(),
                version: text(params, "version", 64)?
                    .filter(|version| !version.is_empty())
                    .map(str::to_owned),
            }),
            Some(_) => return Err(Error::Invalid("install")),
            None => None,
        };
        (text(params, "query", 256)?.map(str::to_owned), install)
    } else {
        (None, None)
    };
    Ok(Request::Page {
        page,
        query,
        install,
    })
}

fn clone(params: &[(String, String)]) -> Result<Request, Error> {
    let url = required(params, "url", 2048)?;
    if safe_clone_url(url) {
        Ok(Request::Clone {
            url: url.to_owned(),
        })
    } else {
        Err(Error::UnsafeCloneUrl)
    }
}

fn git_commit(params: &[(String, String)]) -> Result<Request, Error> {
    let sha = required(params, "sha", 64)?;
    if sha.len() < 7 || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Error::Invalid("sha"));
    }
    Ok(Request::GitCommit {
        repo: absolute_path(params, "repo")?,
        sha: sha.to_ascii_lowercase(),
    })
}

fn extension(id: &str, route: &[String], params: Vec<(String, String)>) -> Result<Request, Error> {
    if !valid_extension_id(id) {
        return Err(Error::Invalid("extension id"));
    }
    let route = route.join("/");
    if route.is_empty()
        || route.len() > 64
        || !route
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'/'))
    {
        return Err(Error::Invalid("extension route"));
    }
    if params.len() > MAX_PARAMS {
        return Err(Error::Invalid("parameters"));
    }
    let mut total = 0;
    for (key, value) in &params {
        total += key.len() + value.len();
        if key.is_empty() || key.len() > MAX_PARAM_KEY || value.len() > MAX_PARAM_VALUE {
            return Err(Error::Invalid("parameters"));
        }
    }
    if total > MAX_PARAMS_TOTAL {
        return Err(Error::Invalid("parameters"));
    }
    Ok(Request::Extension {
        id: id.to_owned(),
        route,
        params,
    })
}

pub(super) fn safe_clone_url(url: &str) -> bool {
    if url.is_empty()
        || url.len() > 2048
        || url.starts_with('-')
        || url.chars().any(|c| {
            c.is_control() || c.is_whitespace() || matches!(c, '\\' | '"' | '\'' | '`' | '#')
        })
    {
        return false;
    }
    for scheme in ["https://", "ssh://"] {
        if let Some(prefix) = url.get(..scheme.len())
            && prefix.eq_ignore_ascii_case(scheme)
        {
            return authority_and_path(&url[scheme.len()..]);
        }
    }
    scp_like(url)
}

fn authority_and_path(rest: &str) -> bool {
    let end = rest.find('/').unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    if path.len() < 2 || path.contains('?') {
        return false;
    }
    let host_port = match authority.rsplit_once('@') {
        // A user name only; a password in a URL would end up in the clone's
        // configuration and logs.
        Some((user, host_port)) => {
            if user.is_empty() || user.contains(':') {
                return false;
            }
            host_port
        }
        None => authority,
    };
    let host = if let Some(inner) = host_port.strip_prefix('[') {
        let Some((inner, after)) = inner.split_once(']') else {
            return false;
        };
        let port_ok = after.is_empty()
            || after
                .strip_prefix(':')
                .is_some_and(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()));
        return port_ok
            && !inner.is_empty()
            && inner
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.');
    } else {
        match host_port.split_once(':') {
            Some((host, port)) => {
                if port.is_empty() || !port.bytes().all(|byte| byte.is_ascii_digit()) {
                    return false;
                }
                host
            }
            None => host_port,
        }
    };
    valid_host(host)
}

fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with(['-', '.'])
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
}

/// `[user@]host:path`, which Git reads as SSH.
fn scp_like(url: &str) -> bool {
    if url.contains("://") {
        return false;
    }
    let Some((left, path)) = url.split_once(':') else {
        return false;
    };
    // `ext::...` and `C:/x` are not hosts.
    if path.is_empty() || path.starts_with([':', '-']) || left.contains('/') {
        return false;
    }
    let host = match left.split_once('@') {
        Some((user, host)) => {
            if user.is_empty() || user.contains(':') {
                return false;
            }
            host
        }
        None => left,
    };
    host.len() > 1 && valid_host(host)
}
