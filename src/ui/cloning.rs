//! A repository being cloned, on a thread of its own. Git's output goes to the
//! `Clone` channel of Output; its percentages say how far along it is.

use crate::features::git::error::{redact, GitError, GitErrorKind, GitResult};
use crate::features::output::{source_log, Level};
use crate::infrastructure::git::command::{CancellationToken, OutputSink};
use loog_render::Waker;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const SOURCE: &str = "clone";
const CHANNEL: &str = "Clone";

fn log(level: Level, text: &str) {
    source_log(SOURCE, CHANNEL, level, text);
}

#[derive(Default)]
struct Progress {
    percent: Option<u8>,
    result: Option<GitResult<()>>,
}

pub(crate) struct Cloning {
    pub(crate) name: String,
    pub(crate) url: String,
    pub(crate) target: PathBuf,
    token: CancellationToken,
    progress: Arc<Mutex<Progress>>,
}

impl Cloning {
    /// Begins cloning `url` into `target`, which must not exist yet.
    pub(crate) fn start(url: String, target: PathBuf, name: String, waker: Option<Waker>) -> Result<Cloning, String> {
        if crate::infrastructure::git::repo_fs::exists(&target) {
            return Err(format!("{} already exists.", target.display()));
        }
        let token = CancellationToken::default();
        let progress = Arc::new(Mutex::new(Progress::default()));
        log(Level::Info, &format!("Cloning {} into {}", redact(&url), target.display()));

        let wake = move || {
            if let Some(waker) = &waker {
                waker.wake();
            }
        };
        let sink: OutputSink = {
            let (progress, wake) = (progress.clone(), wake.clone());
            let last = Mutex::new(String::new());
            Arc::new(move |line: &str| {
                let step = parse_progress(line);
                // Git redraws a progress line at every percent; keep a quarter of them.
                if step.is_none_or(|step| step.own % 25 == 0) {
                    let mut last = last.lock().expect("clone log");
                    if *last != line {
                        log(Level::Info, line);
                        *last = line.to_owned();
                    }
                }
                let Some(step) = step else { return };
                let mut progress = progress.lock().expect("clone progress");
                if progress.percent.is_none_or(|before| step.overall > before) {
                    progress.percent = Some(step.overall);
                    drop(progress);
                    wake();
                }
            })
        };
        let worker = (url.clone(), target.clone(), token.clone(), progress.clone());
        let spawned = std::thread::Builder::new().name("loog-git-clone".to_owned()).spawn(move || {
            let (url, target, token, progress) = worker;
            let result = crate::infrastructure::git::service()
                .and_then(|service| service.clone_repository(&url, &target, &token, Some(sink)));
            progress.lock().expect("clone progress").result = Some(result);
            wake();
        });
        if let Err(error) = spawned {
            return Err(format!("Could not start git: {error}"));
        }
        Ok(Cloning { name, url, target, token, progress })
    }

    pub(crate) fn percent(&self) -> Option<u8> {
        self.progress.lock().expect("clone progress").percent
    }

    pub(crate) fn cancel(&self) {
        self.token.cancel();
    }

    /// How it ended, once. A clone that was stopped leaves nothing behind.
    pub(crate) fn finished(&self) -> Option<GitResult<()>> {
        let result = self.progress.lock().expect("clone progress").result.take()?;
        match &result {
            Ok(()) => log(Level::Info, &format!("Cloned {} to {}", self.name, self.target.display())),
            Err(error) => {
                log(Level::Error, &described(error));
                if matches!(error.kind, GitErrorKind::Cancelled | GitErrorKind::TimedOut) {
                    self.remove_partial();
                }
            }
        }
        Some(result)
    }

    /// The folder did not exist when the clone began, so whatever is there now
    /// was made by it.
    fn remove_partial(&self) {
        if !crate::infrastructure::git::remote::is_remote(&self.target) {
            let _ = std::fs::remove_dir_all(&self.target);
        }
    }
}

fn described(error: &GitError) -> String {
    match &error.detail {
        Some(detail) => format!("{}\n{detail}", error.message),
        None => error.message.clone(),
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
        (85, 15, line.strip_prefix("Updating files:")?)
    };
    let digits = rest.trim_start().split('%').next()?;
    let own: u8 = digits.trim().parse().ok().filter(|own| *own <= 100)?;
    Some(Step { own, overall: from + (u32::from(own) * span / 100) as u8 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_lines_map_onto_the_whole_clone() {
        let overall = |line| parse_progress(line).map(|step| (step.own, step.overall));
        assert_eq!(overall("Receiving objects:  50% (5/10), 1.0 MiB"), Some((50, 35)));
        assert_eq!(overall("Resolving deltas: 100% (3/3), done."), Some((100, 85)));
        assert_eq!(overall("Updating files:  10% (1/10)"), Some((10, 86)));
        assert_eq!(overall("remote: Receiving objects: 100% (4/4)"), Some((100, 70)));
        assert_eq!(overall("remote: Counting objects: 100% (4/4)"), None);
        assert_eq!(overall("Receiving objects: 400%"), None);
    }
}
