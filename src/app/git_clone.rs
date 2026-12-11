//! Repository clone orchestration and destination selection.
//!
//! The dialog only collects the URL and the destination. Once the clone starts the
//! dialog closes and one notification, keyed by the destination, follows it: progress
//! with `Cancel`, then the result (`Retry` after a failure). Git's own output goes to
//! the `Clone` channel in Output, so the notification never has to hold a log.
use crate::app::context::AppContext;
use crate::app::notifications::{Handler, show_in_output};
use crate::app::state::AppState;
use crate::domain::notification_center::{Progress, Raise, Severity};
use crate::features::git::clone_url::repository_directory_name;
use crate::features::git::error::{GitError, GitErrorKind, GitResult, redact};
use crate::features::localization::{tr, tr_dynamic, tr_with};
use crate::features::output::{ChannelId, Level, source_error, source_log};
use crate::infrastructure::git::command::{CancellationToken, OutputSink};
use lgui::dialogs::{FileDialogOptions, system_file_dialogs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

const SOURCE: &str = "clone";
const CHANNEL_TITLE: &str = "Clone";

fn channel() -> ChannelId {
    ChannelId::new(format!("app:{SOURCE}"))
}

fn log(level: Level, text: &str) {
    source_log(SOURCE, CHANNEL_TITLE, level, text);
}

fn raise(severity: Severity, key: &str, title: impl Into<String>) -> Raise {
    Raise::new("app", "Git", severity, title).key(key)
}

/// Validates the dialog, asks where to clone, and starts. The dialog closes only once
/// the clone is running; any earlier problem stays beside the URL that caused it.
pub fn clone_repository(state: &AppContext) -> bool {
    let url = state.get().git.ui.clone_input.text().trim().to_owned();
    if url.is_empty() {
        state.update(|app| {
            app.git.ui.set_clone_error("Enter a repository URL.");
        });
        return false;
    }
    let Some(directory_name) = repository_directory_name(&url) else {
        state.update(|app| {
            app.git
                .ui
                .set_clone_error("The repository URL has no project name.");
        });
        return false;
    };

    let mut options = FileDialogOptions::new().title("Select Repository Location");
    if let Some(directory) = state.get().explorer.model.roots().first().cloned() {
        options = options.directory(directory);
    }
    let Some(parent) = system_file_dialogs().pick_folder(&options) else {
        return false;
    };
    let target = parent.join(&directory_name);
    match start(state, url, target, directory_name) {
        Ok(()) => {
            state.update(|app| {
                app.git.ui.clone_visible = false;
                app.git.ui.clone_input.clear();
                app.git.ui.clone_input.focused = false;
                app.git.ui.clone_error = None;
            });
            true
        }
        Err(message) => {
            state.update(move |app| app.git.ui.set_clone_error(message));
            false
        }
    }
}

/// Everything one clone needs to report on itself and to be run again.
#[derive(Clone)]
struct Job {
    state: AppContext,
    key: String,
    name: String,
    url: String,
    target: PathBuf,
    token: CancellationToken,
    /// The person dismissed the progress notification: stop raising it again.
    quiet: Arc<AtomicBool>,
}

/// Begins a clone. The message says why it could not begin.
fn start(state: &AppContext, url: String, target: PathBuf, name: String) -> Result<(), String> {
    if state.get().git.model.cloning() {
        return Err("A clone is already running.".to_owned());
    }
    if crate::infrastructure::git::repo_fs::exists(&target) {
        return Err(format!("{} already exists.", target.display()));
    }
    let job = Job {
        state: state.clone(),
        key: format!("clone:{}", target.display()),
        name,
        url,
        target,
        token: CancellationToken::default(),
        quiet: Arc::new(AtomicBool::new(false)),
    };
    let begun = job.clone();
    state.update(move |app| {
        app.git.model.begin_clone();
        log(
            Level::Info,
            &format!(
                "Cloning {} into {}",
                redact(&begun.url),
                begun.target.display()
            ),
        );
        begun.running(app, "Starting...", None);
    });

    let worker = job.clone();
    let spawned = thread::Builder::new()
        .name("loog-git-clone".to_owned())
        .spawn(move || {
            let result = crate::infrastructure::git::service().and_then(|service| {
                service.clone_repository(
                    &worker.url,
                    &worker.target,
                    &worker.token,
                    Some(worker.output_sink()),
                )
            });
            worker.finish(result);
        });
    if let Err(error) = spawned {
        job.finish(Err(GitError::new(
            GitErrorKind::RuntimeUnavailable,
            format!("Could not start git: {error}"),
        )));
    }
    Ok(())
}

impl Job {
    /// The notification while the clone runs: a progress bar and `Cancel`.
    fn running(&self, app: &mut AppState, summary: &str, percent: Option<u8>) {
        let raise = raise(
            Severity::Info,
            &self.key,
            tr_with("Cloning {name}", &[("name", &self.name)]),
        )
        .summary(tr_dynamic(summary))
        .progress(percent.map_or(Progress::Indeterminate, Progress::Percent))
        .action(show_in_output(&channel()));
        let token = self.token.clone();
        let cancel: Handler = Arc::new(move || token.cancel());
        let quiet = self.quiet.clone();
        let dismissed: Handler = Arc::new(move || quiet.store(true, Ordering::Release));
        app.notify_owned(
            raise,
            vec![(tr("Cancel").to_owned(), cancel)],
            Some(dismissed),
        );
    }

    /// Git's lines go to Output; its percentages move the progress bar.
    fn output_sink(&self) -> OutputSink {
        let job = self.clone();
        let overall = Arc::new(AtomicU8::new(0));
        let last_logged = Arc::new(Mutex::new(String::new()));
        Arc::new(move |line: &str| {
            let step = parse_progress(line);
            // Git redraws a progress line at every percent; keep a quarter of them.
            let worth_logging = step.is_none_or(|step| step.own % 25 == 0);
            if worth_logging {
                let mut last = last_logged.lock().unwrap();
                if *last != line {
                    log(Level::Info, line);
                    *last = line.to_owned();
                }
            }
            let Some(step) = step else { return };
            if step.overall <= overall.fetch_max(step.overall, Ordering::AcqRel)
                || job.quiet.load(Ordering::Acquire)
            {
                return;
            }
            let (job, line) = (job.clone(), line.to_owned());
            job.state.clone().update(move |app| {
                job.running(app, &line, Some(step.overall));
            });
        })
    }

    /// Ends the clone: the one place its result is recorded and shown.
    fn finish(&self, result: GitResult<()>) {
        let job = self.clone();
        self.state.update(move |app| {
            app.git.model.finish_clone();
            job.settle(app, result);
        });
    }

    fn settle(&self, app: &mut AppState, result: GitResult<()>) {
        let name = &self.name;
        match result {
            Ok(()) => {
                log(
                    Level::Info,
                    &format!("Cloned {name} to {}", self.target.display()),
                );
                app.notify_with(
                    raise(
                        Severity::Success,
                        &self.key,
                        tr_with("Cloned {name}", &[("name", name)]),
                    )
                    .summary(self.target.display().to_string()),
                    Vec::new(),
                );
                crate::app::explorer::load_folder(app, self.target.clone());
            }
            Err(error) if error.kind == GitErrorKind::Cancelled => {
                log(Level::Warn, &format!("Clone of {name} was cancelled."));
                self.remove_partial();
                app.notify_with(
                    raise(Severity::Info, &self.key, tr("Clone cancelled")).summary(name.clone()),
                    Vec::new(),
                );
            }
            Err(error) => {
                if error.kind == GitErrorKind::TimedOut {
                    self.remove_partial();
                }
                let text = match &error.detail {
                    Some(detail) => format!("{}\n{detail}", error.message),
                    None => error.message.clone(),
                };
                let text = source_error(SOURCE, CHANNEL_TITLE, text);
                app.notify_with(
                    raise(
                        Severity::Error,
                        &self.key,
                        tr_with("Could not clone {name}", &[("name", name)]),
                    )
                    .summary(error.user_message())
                    .details(text)
                    .action(show_in_output(&channel())),
                    vec![(tr("Retry").to_owned(), self.retry())],
                );
            }
        }
    }

    /// Runs the same clone again, without asking where to put it.
    fn retry(&self) -> Handler {
        let job = self.clone();
        Arc::new(move || {
            let result = start(
                &job.state,
                job.url.clone(),
                job.target.clone(),
                job.name.clone(),
            );
            if let Err(message) = result {
                job.state.update(move |app| {
                    app.report_failure(SOURCE, CHANNEL_TITLE, "Could not clone", message);
                });
            }
        })
    }

    /// A killed clone can leave half a folder. The folder did not exist when the clone
    /// began, so whatever is there now was made by it.
    fn remove_partial(&self) {
        if !crate::infrastructure::git::remote::is_remote(&self.target) {
            let _ = std::fs::remove_dir_all(&self.target);
        }
    }
}

/// How far along a line of Git's progress says it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Step {
    /// The percentage on the line itself.
    own: u8,
    /// Where that is along the whole clone, 0 to 100.
    overall: u8,
}

/// Reads `Receiving objects:  45% (..)`, `Resolving deltas: ..` and `Updating files: ..`.
/// Receiving is most of the time, then resolving, then writing the working tree.
fn parse_progress(line: &str) -> Option<Step> {
    let line = line.strip_prefix("remote:").unwrap_or(line).trim_start();
    let (from, span, rest) = if let Some(rest) = line.strip_prefix("Receiving objects:") {
        (0, 70, rest)
    } else if let Some(rest) = line.strip_prefix("Resolving deltas:") {
        (70, 15, rest)
    } else {
        let rest = line.strip_prefix("Updating files:")?;
        (85, 15, rest)
    };
    let digits = rest.trim_start().split('%').next()?;
    let own: u8 = digits.trim().parse().ok().filter(|own| *own <= 100)?;
    Some(Step {
        own,
        overall: from + (u32::from(own) * span / 100) as u8,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_lines_map_onto_the_whole_clone() {
        let step = |line| parse_progress(line);
        assert_eq!(
            step("Receiving objects:  50% (5/10), 1.0 MiB | 2.0 MiB/s"),
            Some(Step {
                own: 50,
                overall: 35
            })
        );
        assert_eq!(
            step("Resolving deltas: 100% (3/3), done."),
            Some(Step {
                own: 100,
                overall: 85
            })
        );
        assert_eq!(
            step("Updating files:  10% (1/10)"),
            Some(Step {
                own: 10,
                overall: 86
            })
        );
        assert_eq!(
            step("remote: Receiving objects: 100% (4/4)"),
            Some(Step {
                own: 100,
                overall: 70
            })
        );
    }

    #[test]
    fn other_lines_are_not_progress() {
        assert_eq!(parse_progress("Cloning into 'project'..."), None);
        assert_eq!(parse_progress("remote: Counting objects: 100% (4/4)"), None);
        assert_eq!(parse_progress("Receiving objects: lots"), None);
        assert_eq!(parse_progress("Receiving objects: 400%"), None);
    }
}
