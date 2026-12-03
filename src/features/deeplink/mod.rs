//! Deep links: what a `loog://` URL, a command-line argument or a forwarded
//! launch asks Loog to do, as typed requests. See
//! `docs/architecture/deeplinks.md`.
//!
//! This module is pure: it parses and formats, and it knows nothing about
//! windows, extensions or the file system. Applying a request is the
//! application's job (`app::deeplink`).
//!
//! Loog routes its own capabilities here. A preview's `target`, an extension
//! route's parameters and a provider's resource path are carried as given and
//! never interpreted.

mod format;
mod parse;
mod percent;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub use format::{commit_url, extension_url, open_url, resource_url};
pub use parse::{Argument, parse_argument, parse_url};

pub const SCHEME: &str = "loog";
/// A whole URL.
pub const MAX_URL: usize = 8 * 1024;
/// A path, in bytes.
pub const MAX_PATH: usize = 4096;
/// A preview target, in bytes.
pub const MAX_TARGET: usize = 1024;
/// Search text, globs and similar short fields, in bytes.
pub const MAX_TEXT: usize = 512;
/// Parameters of an extension route.
pub const MAX_PARAMS: usize = 32;
pub const MAX_PARAM_KEY: usize = 128;
pub const MAX_PARAM_VALUE: usize = 4096;
pub const MAX_PARAMS_TOTAL: usize = 16 * 1024;
/// The largest line or column a link may name.
pub const MAX_POSITION: usize = 100_000_000;

/// Where a request came from. A request that came from a URL may have been
/// written by any web page, so it is never allowed to grant trust.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    Cli,
    Url,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum View {
    Text,
    Preview,
}

/// The file a link names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Resource {
    /// An absolute path on this machine.
    Native(PathBuf),
    /// A file a resource provider owns; the three values are opaque.
    Provided {
        provider: String,
        instance: String,
        path: String,
    },
}

/// A place in a text file. Lines and columns count from 1; columns count
/// characters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub line: usize,
    pub column: Option<usize>,
    pub end_line: Option<usize>,
    pub end_column: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenTarget {
    pub resource: Resource,
    pub place: Option<Place>,
    pub view: Option<View>,
    /// For a preview; opaque to Loog.
    pub target: Option<String>,
}

impl OpenTarget {
    pub fn native(path: impl Into<PathBuf>) -> Self {
        Self {
            resource: Resource::Native(path.into()),
            place: None,
            view: None,
            target: None,
        }
    }

    /// Whether the request is only "open this path", so that opening it as a
    /// launch path does everything it asks.
    pub fn is_plain(&self) -> bool {
        self.place.is_none()
            && self.view.is_none()
            && self.target.is_none()
            && matches!(self.resource, Resource::Native(_))
    }
}

/// Pages and panels a link can show. A closed list: not a way to run any
/// action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Page {
    Settings,
    Extensions,
    Keymap,
    SourceControl,
    Search,
    Output,
    Problems,
}

impl Page {
    pub const ALL: [Page; 7] = [
        Page::Settings,
        Page::Extensions,
        Page::Keymap,
        Page::SourceControl,
        Page::Search,
        Page::Output,
        Page::Problems,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Page::Settings => "settings",
            Page::Extensions => "extensions",
            Page::Keymap => "keymap",
            Page::SourceControl => "source-control",
            Page::Search => "search",
            Page::Output => "output",
            Page::Problems => "problems",
        }
    }

    pub fn from_name(name: &str) -> Option<Page> {
        Self::ALL.into_iter().find(|page| page.name() == name)
    }
}

/// An extension of the registry that the Extensions page should show.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Install {
    pub id: String,
    pub version: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchQuery {
    pub text: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub include: Option<String>,
    pub exclude: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Request {
    Open(OpenTarget),
    Folder(PathBuf),
    Page {
        page: Page,
        /// The Extensions page's filter text.
        query: Option<String>,
        install: Option<Install>,
    },
    Search(SearchQuery),
    Clone {
        url: String,
    },
    GitCommit {
        repo: PathBuf,
        sha: String,
    },
    Extension {
        id: String,
        route: String,
        params: Vec<(String, String)>,
    },
}

/// What one launch asks for: what it parsed, and what it refused. It travels
/// from the launching process to the window that applies it, so a refusal is
/// shown in that window and not lost.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Batch {
    pub origin: Option<Origin>,
    pub requests: Vec<Request>,
    pub errors: Vec<String>,
}

impl Batch {
    pub fn is_empty(&self) -> bool {
        self.requests.is_empty() && self.errors.is_empty()
    }
}

/// Why a link or argument was refused. The text is shown to the user and never
/// repeats the link's content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    TooLong,
    NotALink,
    Malformed(&'static str),
    UnknownRoute(String),
    Missing(&'static str),
    Invalid(&'static str),
    UnsafeCloneUrl,
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::TooLong => formatter.write_str("The link is too long"),
            Error::NotALink => formatter.write_str("This is not a Loog link"),
            Error::Malformed(why) => write!(formatter, "The link is malformed: {why}"),
            Error::UnknownRoute(route) => write!(formatter, "Unknown link route \"{route}\""),
            Error::Missing(name) => write!(formatter, "The link has no {name}"),
            Error::Invalid(name) => write!(formatter, "The link's {name} is not valid"),
            Error::UnsafeCloneUrl => {
                formatter.write_str("Only https, ssh and scp-style repository URLs can be cloned")
            }
        }
    }
}

impl std::error::Error for Error {}

/// Whether a repository URL may be put in the clone dialog from a link:
/// `https://`, `ssh://` and scp-style `[user@]host:path`, with no password, no
/// leading `-`, no whitespace or control characters and no other transport.
pub fn safe_clone_url(url: &str) -> bool {
    parse::safe_clone_url(url)
}

/// Whether `id` is shaped like an extension ID: 1 to 128 of `a-z`, `0-9`, `.`,
/// `-` and `_`.
pub fn valid_extension_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_'))
}
