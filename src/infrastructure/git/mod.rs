//! Git process adapters: runtime selection, the command runner, repository
//! discovery, the CLI backend and the status poller. Parsing and repository
//! state live in `features::git`; UI code never starts `git` directly.

pub mod backend;
pub mod command;
pub mod discovery;
mod encoded_diff;
pub mod poll;
pub mod remote;
pub mod repo_fs;
pub mod runtime;
pub mod service;

pub use self::backend::{CliGitBackend, GitBackend};
pub use self::poll::PollControl;
pub use self::runtime::GitRuntimeManager;
pub use self::service::GitService;

use crate::features::git::{GitError, GitResult, GitStoreSnapshot};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

/// Process-wide service.  It contains only thread-safe runtime state; UI state
/// remains in a separate `State<GitStoreSnapshot>`.
pub fn service() -> GitResult<Arc<GitService>> {
    static SERVICE: OnceLock<Result<Arc<GitService>, GitError>> = OnceLock::new();
    SERVICE
        .get_or_init(|| {
            let runtime = GitRuntimeManager::default().resolve()?;
            Ok(Arc::new(GitService::new(CliGitBackend::new(runtime))))
        })
        .clone()
}

/// Resolve the runtime and follow repository status entirely off the UI
/// thread. This keeps slow PATH/runtime checks and the first repository scan
/// from delaying the initial frame. `control` carries the folders and files to
/// read, which change without restarting the poller.
pub(crate) fn start_polling(
    control: PollControl,
    interval: Duration,
    publish: impl Fn(GitResult<GitStoreSnapshot>) + Send + 'static,
) -> PollingHandle {
    let stopped = Arc::new(AtomicBool::new(false));
    let worker_control = control.clone();
    let worker_stopped = Arc::clone(&stopped);
    let _ = thread::Builder::new()
        .name("loog-git-status".into())
        .spawn(move || match service() {
            Ok(service) => poll::run(&service, &worker_control, &worker_stopped, interval, &publish),
            Err(error) => {
                if !worker_stopped.load(Ordering::Acquire) {
                    publish(Err(error));
                }
            }
        });
    PollingHandle { control, stopped }
}

/// Stops its poller when dropped. It does not wait for the worker: the UI
/// thread must never block on a scan in flight, and a stopped poller
/// publishes nothing further.
pub struct PollingHandle {
    control: PollControl,
    stopped: Arc<AtomicBool>,
}

impl Drop for PollingHandle {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.control.notify();
    }
}
