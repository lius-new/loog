//! The Linux and macOS channel: a Unix socket in a directory only the user can enter.
//!
//! The first Loog process of a user binds the socket. A later launch connects, sends one
//! message (see `wire`) and waits for the one-byte acknowledgement. A socket file whose
//! owner is gone refuses connections; the next process that finds it removes it and binds
//! its own.

use super::wire::{self, ACKNOWLEDGED};
use crate::features::deeplink::Batch;
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long either side waits for the other before giving up on one launch.
const IO_TIMEOUT: Duration = Duration::from_secs(2);

pub enum Claim {
    First(Listener),
    Existing,
    Unavailable,
}

pub struct Listener(UnixListener);

/// `$XDG_RUNTIME_DIR/loog/open.sock`, or a per-user directory under the temporary
/// directory where there is no runtime directory (macOS). Debug builds use their own name
/// so `cargo run` never hands its files to an installed Loog.
pub fn socket_path() -> PathBuf {
    let build = if cfg!(debug_assertions) { ".debug" } else { "" };
    let base = match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("loog"),
        _ => std::env::temp_dir().join(format!("loog-{}", unsafe { libc::geteuid() })),
    };
    base.join(format!("open{build}.sock"))
}

/// Create the directory (mode 0700) or accept an existing one only if this user owns it
/// and nobody else can enter it.
fn private_directory(dir: &Path) -> bool {
    if let Some(parent) = dir.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::DirBuilder::new().mode(0o700).create(dir);
    match std::fs::symlink_metadata(dir) {
        Ok(meta) => {
            meta.is_dir()
                && meta.uid() == unsafe { libc::geteuid() }
                && meta.permissions().mode() & 0o077 == 0
        }
        Err(_) => false,
    }
}

pub fn claim(path: &Path) -> Claim {
    let Some(dir) = path.parent() else {
        return Claim::Unavailable;
    };
    if !private_directory(dir) {
        return Claim::Unavailable;
    }
    for _ in 0..2 {
        match UnixListener::bind(path) {
            Ok(listener) => {
                let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
                return Claim::First(Listener(listener));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
                if UnixStream::connect(path).is_ok() {
                    return Claim::Existing;
                }
                // Nobody answers: a process that died left its file behind.
                if std::fs::remove_file(path).is_err() {
                    return Claim::Unavailable;
                }
            }
            Err(_) => return Claim::Unavailable,
        }
    }
    Claim::Unavailable
}

impl Listener {
    /// Hand every request to `accept` from a background thread.
    pub fn serve(self, accept: impl Fn(Batch) + Send + 'static) {
        let spawned = std::thread::Builder::new()
            .name("single-instance".into())
            .spawn(move || {
                for stream in self.0.incoming() {
                    let Ok(mut stream) = stream else { continue };
                    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                    if let Some(batch) = wire::read_request(&stream) {
                        accept(batch);
                        let _ = stream.write_all(&[ACKNOWLEDGED]);
                    }
                }
            });
        // Without the thread this process still works; it just cannot receive files, and
        // clients time out and open their own window.
        let _ = spawned;
    }
}

/// Send `batch` to the running window; true once it has taken it.
pub fn forward(path: &Path, batch: &Batch) -> bool {
    let Some(message) = wire::encode(batch) else {
        return false;
    };
    let Ok(mut stream) = UnixStream::connect(path) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let mut acknowledgement = [0u8; 1];
    stream.write_all(&message).is_ok()
        && stream.read_exact(&mut acknowledgement).is_ok()
        && acknowledgement[0] == ACKNOWLEDGED
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::deeplink::{OpenTarget, Origin, Request};
    use std::sync::mpsc;

    fn scratch(name: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("loog-test-{}-{name}", std::process::id()))
            .join("open.sock")
    }

    fn batch() -> Batch {
        Batch {
            origin: Some(Origin::Url),
            requests: vec![Request::Open(OpenTarget::native("/home/me/a b.rs"))],
            errors: vec!["too long".into()],
        }
    }

    #[test]
    fn a_second_process_hands_its_files_to_the_first() {
        let path = scratch("handoff");
        let Claim::First(listener) = claim(&path) else {
            panic!("the first claim owns the socket");
        };
        assert!(matches!(claim(&path), Claim::Existing));
        let (sender, received) = mpsc::channel();
        listener.serve(move |batch| sender.send(batch).unwrap());
        assert!(forward(&path, &batch()));
        assert!(forward(&path, &batch()));
        assert_eq!(
            received.recv_timeout(Duration::from_secs(5)).unwrap(),
            batch()
        );
        assert_eq!(
            received.recv_timeout(Duration::from_secs(5)).unwrap(),
            batch()
        );
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);
    }

    #[test]
    fn nothing_is_forwarded_without_a_running_window() {
        assert!(!forward(&scratch("none"), &batch()));
    }

    #[test]
    fn a_file_left_by_a_dead_owner_is_replaced() {
        let path = scratch("stale");
        let Claim::First(owner) = claim(&path) else {
            panic!("the first claim owns the socket");
        };
        drop(owner);
        // The file stays behind and nobody answers.
        assert!(path.exists());
        assert!(matches!(claim(&path), Claim::First(_)));
    }

    #[test]
    fn a_directory_others_can_enter_is_not_used() {
        let path = scratch("open-dir");
        let dir = path.parent().unwrap();
        std::fs::create_dir_all(dir).unwrap();
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(claim(&path), Claim::Unavailable));
    }
}
