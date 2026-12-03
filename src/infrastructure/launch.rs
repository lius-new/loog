//! What the process was started with: `Loog.exe [--trust] [--new-window] <path | loog://link>...`,
//! the `loog` shell command, the installer's "Open with Loog" Explorer entries and the
//! `loog://` URL scheme the system hands over.
//!
//! `main` records them once; the initial app state consumes them after the
//! previous session has been restored (see `AppState::restored`). A launch that
//! needs no window of its own is first offered to a running window (see
//! `single_instance`).

use crate::features::deeplink::{
    Argument, Batch, OpenTarget, Origin, Request, Resource, parse_argument, parse_url,
};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static LAUNCH: OnceLock<Mutex<Batch>> = OnceLock::new();
static TRUSTED_PATHS: OnceLock<Vec<PathBuf>> = OnceLock::new();
static FORWARDABLE: OnceLock<Option<Batch>> = OnceLock::new();

/// Record the process arguments (without the program name).
pub fn init(args: impl IntoIterator<Item = OsString>) {
    let launch = parse(args);
    let _ = FORWARDABLE.set(launch.forwardable());
    let _ = TRUSTED_PATHS.set(if launch.trust {
        launch
            .batch
            .requests
            .iter()
            .filter_map(|request| match request {
                Request::Open(OpenTarget {
                    resource: Resource::Native(path),
                    ..
                }) => Some(path.clone()),
                _ => None,
            })
            .collect()
    } else {
        Vec::new()
    });
    let _ = LAUNCH.set(Mutex::new(launch.batch));
}

/// What to hand to an already running window instead of opening another one;
/// `None` when this launch needs a window of its own.
pub fn forwardable() -> Option<Batch> {
    FORWARDABLE.get().cloned().flatten()
}

/// What a URL that the system handed to the running application asks for. Only a `loog://`
/// link is read: the text came from outside the process and is never taken for a path.
pub fn batch_from_url(url: &str) -> Batch {
    let mut batch = Batch {
        origin: Some(Origin::Url),
        ..Batch::default()
    };
    match parse_url(url) {
        Ok(request) => batch.requests.push(request),
        Err(error) => batch.errors.push(error.to_string()),
    }
    batch
}

/// The paths the user asked to trust with `--trust`; empty without that flag.
pub fn trusted_paths() -> Vec<PathBuf> {
    TRUSTED_PATHS.get().cloned().unwrap_or_default()
}

/// The recorded launch, handed out once so a remounted root component never
/// repeats it.
pub fn take() -> Batch {
    LAUNCH
        .get()
        .and_then(|batch| {
            batch
                .lock()
                .ok()
                .map(|mut batch| std::mem::take(&mut *batch))
        })
        .unwrap_or_default()
}

struct Launch {
    batch: Batch,
    /// `--trust`: the folders named on the command line are trusted, as if the
    /// trust question had been answered yes. Never set by a link.
    trust: bool,
    /// `--new-window`: never reuse a running window.
    new_window: bool,
}

impl Launch {
    /// What an existing window can apply. A launch that names a folder (it
    /// would replace that window's workspace), asks for trust or a new window,
    /// or names nothing opens its own window as before. Paths are made absolute,
    /// since the window has another working directory.
    fn forwardable(&self) -> Option<Batch> {
        if self.new_window || self.trust || self.batch.is_empty() {
            return None;
        }
        let mut requests = Vec::new();
        for request in &self.batch.requests {
            requests.push(match request {
                Request::Open(target) => match &target.resource {
                    Resource::Native(path) => {
                        let path = std::path::absolute(path).ok()?;
                        if path.is_dir() || path.to_str().is_none() {
                            return None;
                        }
                        Request::Open(OpenTarget {
                            resource: Resource::Native(path),
                            ..target.clone()
                        })
                    }
                    Resource::Provided { .. } => request.clone(),
                },
                Request::Folder(_) => return None,
                other => other.clone(),
            });
        }
        Some(Batch {
            origin: self.batch.origin,
            requests,
            errors: self.batch.errors.clone(),
        })
    }
}

/// Every argument is a path or a `loog://` link, except `--option` style flags:
/// `--trust` and `--new-window` are understood, `--goto` is accepted because
/// `path:line:column` is always read, and any other is reserved and ignored. A
/// bare `--` ends flag handling; the system's URL handler passes it before the
/// link so that nothing in the link can be read as an option.
fn parse(args: impl IntoIterator<Item = OsString>) -> Launch {
    let mut launch = Launch {
        batch: Batch {
            origin: Some(Origin::Cli),
            ..Batch::default()
        },
        trust: false,
        new_window: false,
    };
    let mut flags_done = false;
    for arg in args {
        if !flags_done {
            if arg == "--" {
                flags_done = true;
                continue;
            }
            if arg == "--trust" {
                launch.trust = true;
                continue;
            }
            if arg == "--new-window" {
                launch.new_window = true;
                continue;
            }
            if arg.to_string_lossy().starts_with("--") {
                continue;
            }
        }
        if arg.is_empty() {
            continue;
        }
        match parse_argument(&arg, |path| path.exists()) {
            Argument::Link(Ok(request)) => {
                launch.batch.origin = Some(Origin::Url);
                launch.batch.requests.push(request);
            }
            Argument::Link(Err(error)) => {
                launch.batch.origin = Some(Origin::Url);
                launch.batch.errors.push(error.to_string());
            }
            Argument::Path(path, place) => {
                let mut target = OpenTarget::native(path);
                target.place = place;
                launch.batch.requests.push(Request::Open(target));
            }
        }
    }
    // A link may be written by any web page: it never grants trust, even when
    // `--trust` is on the same command line.
    if launch.batch.origin == Some(Origin::Url) {
        launch.trust = false;
    }
    launch
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::deeplink::Place;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    fn paths(launch: &Launch) -> Vec<PathBuf> {
        launch
            .batch
            .requests
            .iter()
            .filter_map(|request| match request {
                Request::Open(OpenTarget {
                    resource: Resource::Native(path),
                    ..
                }) => Some(path.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_url_from_the_system_is_a_link_and_never_a_path() {
        let batch = batch_from_url("loog://page/settings");
        assert_eq!(batch.origin, Some(Origin::Url));
        assert_eq!(batch.requests.len(), 1);
        assert!(batch.errors.is_empty());
        for text in ["/etc/passwd", "file:///etc/passwd", "loog://nonsense/x"] {
            let batch = batch_from_url(text);
            assert_eq!(batch.origin, Some(Origin::Url));
            assert!(batch.requests.is_empty(), "{text}");
            assert_eq!(batch.errors.len(), 1, "{text}");
        }
    }

    #[test]
    fn arguments_are_paths_and_long_flags_are_ignored() {
        let launch = parse(args(&["src", "--new-window", "README.md", ""]));
        assert_eq!(
            paths(&launch),
            vec![PathBuf::from("src"), PathBuf::from("README.md")]
        );
        assert!(!launch.trust);
        assert!(launch.new_window);
        assert_eq!(launch.batch.origin, Some(Origin::Cli));
    }

    #[test]
    fn double_dash_allows_paths_that_look_like_flags() {
        let launch = parse(args(&["--", "--weird-name", "--trust", "file.rs"]));
        assert_eq!(
            paths(&launch),
            vec![
                PathBuf::from("--weird-name"),
                PathBuf::from("--trust"),
                PathBuf::from("file.rs")
            ]
        );
        assert!(!launch.trust);
    }

    #[test]
    fn trust_flag_marks_the_launch_and_is_not_a_path() {
        let launch = parse(args(&["--trust", "project"]));
        assert_eq!(paths(&launch), vec![PathBuf::from("project")]);
        assert!(launch.trust);
    }

    #[test]
    fn a_line_and_column_after_the_path_become_a_place() {
        let launch = parse(args(&["--goto", "missing-source.rs:12:5"]));
        assert_eq!(
            launch.batch.requests,
            vec![Request::Open(OpenTarget {
                place: Some(Place {
                    line: 12,
                    column: Some(5),
                    ..Place::default()
                }),
                ..OpenTarget::native("missing-source.rs")
            })]
        );
    }

    #[test]
    fn a_link_never_grants_trust() {
        let link = if cfg!(windows) {
            "loog://open?path=C%3A%5Cwork%5Ca.txt"
        } else {
            "loog://open?path=%2Fwork%2Fa.txt"
        };
        let launch = parse(args(&["--trust", "--", link]));
        assert_eq!(launch.batch.origin, Some(Origin::Url));
        assert!(!launch.trust);
        assert_eq!(launch.batch.requests.len(), 1);
        assert!(launch.forwardable().is_some());
    }

    #[test]
    fn a_refused_link_is_kept_to_be_shown() {
        let launch = parse(args(&["--", "loog://rm"]));
        assert!(launch.batch.requests.is_empty());
        assert_eq!(launch.batch.errors.len(), 1);
        assert_eq!(launch.batch.origin, Some(Origin::Url));
        // The running window shows the refusal, not a second one.
        assert!(launch.forwardable().is_some());
    }

    #[test]
    fn only_launches_that_need_no_window_of_their_own_are_handed_over() {
        let directory = std::env::temp_dir().join("loog-launch-forwardable");
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("note.txt");
        std::fs::write(&file, "x").unwrap();
        let file_arg = file.to_str().unwrap();
        let directory_arg = directory.to_str().unwrap();

        let forwarded = parse(args(&[file_arg])).forwardable().unwrap();
        assert_eq!(
            forwarded.requests,
            vec![Request::Open(OpenTarget::native(file.clone()))]
        );
        // A file that does not exist yet still opens a tab in that window,
        // named by an absolute path.
        let missing = parse(args(&["missing-note.txt"])).forwardable().unwrap();
        let Request::Open(OpenTarget {
            resource: Resource::Native(path),
            ..
        }) = &missing.requests[0]
        else {
            panic!("an open request")
        };
        assert!(path.is_absolute());

        for arguments in [
            vec![],
            vec!["--new-window", file_arg],
            vec!["--trust", file_arg],
            vec![file_arg, directory_arg],
        ] {
            assert_eq!(parse(args(&arguments)).forwardable(), None);
        }
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn requests_that_are_not_files_are_handed_over_unchanged() {
        let launch = parse(args(&["--", "loog://page/settings", "loog://search?q=a"]));
        let forwarded = launch.forwardable().unwrap();
        assert_eq!(forwarded.requests, launch.batch.requests);
        assert_eq!(forwarded.requests.len(), 2);
    }
}
