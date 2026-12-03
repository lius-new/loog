//! Paths passed on the command line: `Loog.exe [--trust] <path>...`, the `loog` shell
//! command and the installer's "Open with Loog" Explorer entries.
//!
//! `main` records them once; the initial app state consumes them after the
//! previous session has been restored (see `AppState::restored`). A launch that
//! only names files is first offered to a running window (see `single_instance`).

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static LAUNCH_PATHS: OnceLock<Mutex<Vec<PathBuf>>> = OnceLock::new();
static TRUSTED_PATHS: OnceLock<Vec<PathBuf>> = OnceLock::new();
static FORWARDABLE_PATHS: OnceLock<Option<Vec<PathBuf>>> = OnceLock::new();

/// Record the process arguments (without the program name).
pub fn init(args: impl IntoIterator<Item = OsString>) {
    let launch = parse(args);
    let _ = FORWARDABLE_PATHS.set(launch.forwardable_paths());
    let _ = TRUSTED_PATHS.set(if launch.trust {
        launch.paths.clone()
    } else {
        Vec::new()
    });
    let _ = LAUNCH_PATHS.set(Mutex::new(launch.paths));
}

/// The files to hand to an already running window instead of opening another
/// one; `None` when this launch needs a window of its own.
pub fn forwardable_paths() -> Option<Vec<PathBuf>> {
    FORWARDABLE_PATHS.get().cloned().flatten()
}

/// The paths the user asked to trust with `--trust`; empty without that flag.
pub fn trusted_paths() -> Vec<PathBuf> {
    TRUSTED_PATHS.get().cloned().unwrap_or_default()
}

/// The recorded paths, handed out once so a remounted root component never
/// reopens them.
pub fn take_paths() -> Vec<PathBuf> {
    LAUNCH_PATHS
        .get()
        .and_then(|paths| {
            paths
                .lock()
                .ok()
                .map(|mut paths| std::mem::take(&mut *paths))
        })
        .unwrap_or_default()
}

struct Launch {
    paths: Vec<PathBuf>,
    /// `--trust`: the folders named on the command line are trusted, as if the
    /// trust question had been answered yes.
    trust: bool,
    /// `--new-window`: never reuse a running window.
    new_window: bool,
}

impl Launch {
    /// Files an existing window can open as tabs, as absolute paths. A launch
    /// that names a folder (it would replace that window's workspace), asks
    /// for trust or a new window, names nothing, or names a path that cannot
    /// be sent as text opens its own window as before.
    fn forwardable_paths(&self) -> Option<Vec<PathBuf>> {
        if self.new_window || self.trust || self.paths.is_empty() {
            return None;
        }
        self.paths
            .iter()
            .map(|path| {
                let path = std::path::absolute(path).ok()?;
                (!path.is_dir() && path.to_str().is_some()).then_some(path)
            })
            .collect()
    }
}

/// Every argument is a path, except `--option` style flags: `--trust` and
/// `--new-window` are understood, any other is reserved and ignored. A bare
/// `--` ends flag handling.
fn parse(args: impl IntoIterator<Item = OsString>) -> Launch {
    let mut launch = Launch {
        paths: Vec::new(),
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
        if !arg.is_empty() {
            launch.paths.push(PathBuf::from(arg));
        }
    }
    launch
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn arguments_are_paths_and_long_flags_are_ignored() {
        let launch = parse(args(&["src", "--new-window", "README.md", ""]));
        assert_eq!(
            launch.paths,
            vec![PathBuf::from("src"), PathBuf::from("README.md")]
        );
        assert!(!launch.trust);
    }

    #[test]
    fn double_dash_allows_paths_that_look_like_flags() {
        let launch = parse(args(&["--", "--weird-name", "--trust", "file.rs"]));
        assert_eq!(
            launch.paths,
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
        assert_eq!(launch.paths, vec![PathBuf::from("project")]);
        assert!(launch.trust);
    }

    #[test]
    fn only_plain_file_launches_are_handed_to_a_running_window() {
        let directory = std::env::temp_dir().join("loog-launch-forwardable");
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("note.txt");
        std::fs::write(&file, "x").unwrap();
        let file_arg = file.to_str().unwrap();
        let directory_arg = directory.to_str().unwrap();

        let forwarded = parse(args(&[file_arg])).forwardable_paths();
        assert_eq!(forwarded, Some(vec![file.clone()]));
        // A file that does not exist yet still opens a tab in that window.
        assert!(parse(args(&["missing-note.txt"])).forwardable_paths().is_some());

        for arguments in [
            vec![],
            vec!["--new-window", file_arg],
            vec!["--trust", file_arg],
            vec![file_arg, directory_arg],
        ] {
            assert_eq!(parse(args(&arguments)).forwardable_paths(), None);
        }
        let _ = std::fs::remove_dir_all(&directory);
    }
}
