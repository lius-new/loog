//! Handing a launch to the window that is already running.
//!
//! The first Loog process of a user claims a named pipe. A later launch that
//! needs no window of its own (Explorer's "Open with Loog", `loog file.rs`, a
//! `loog://` link) sends what it parsed through that pipe, waits for the
//! acknowledgement and exits, so the request is applied by the existing window.
//! Launches that need a window of their own (folders, `--trust`,
//! `--new-window`, nothing to do) are never sent, and a launch that cannot reach
//! the running window opens its own.
//!
//! The request is `{"v": 2, "batch": ...}`. An older launcher sends
//! `{"paths": [...]}`, which is still read.
//!
//! Windows only. Elsewhere every launch keeps its own window.

use crate::features::deeplink::Batch;
use std::sync::{Arc, Mutex};

type Notifier = Arc<dyn Fn() + Send + Sync>;

static PENDING: Mutex<Vec<Batch>> = Mutex::new(Vec::new());
static NOTIFIER: Mutex<Option<Notifier>> = Mutex::new(None);

/// What this process should do after looking for a running window.
#[derive(Debug, PartialEq, Eq)]
pub enum Startup {
    /// Open a window: this process is the first, or must not reuse another.
    Window,
    /// The files were opened by the running window; exit.
    Forwarded,
}

/// Claim the right to receive launches for this user, or hand `batch` to the
/// process that holds it. `batch` is `None` when this launch needs its own
/// window, in which case nothing is sent.
pub fn start(batch: Option<Batch>) -> Startup {
    #[cfg(windows)]
    {
        match windows::claim(&windows::pipe_name()) {
            windows::Claim::First(listener) => {
                listener.serve(|batch| accept(batch));
                OWNER.store(true, std::sync::atomic::Ordering::Release);
                Startup::Window
            }
            windows::Claim::Existing => match batch {
                Some(batch) if windows::forward(&windows::pipe_name(), &batch) => {
                    Startup::Forwarded
                }
                _ => Startup::Window,
            },
            windows::Claim::Unavailable => Startup::Window,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = batch;
        Startup::Window
    }
}

static OWNER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Only the first process of a user receives launches. When it exits, a window
/// that does not own the channel takes it over the next time it is focused, so
/// later links still find a window.
pub fn claim_if_free() {
    #[cfg(windows)]
    if !OWNER.load(std::sync::atomic::Ordering::Acquire)
        && let windows::Claim::First(listener) = windows::claim(&windows::pipe_name())
    {
        listener.serve(|batch| accept(batch));
        OWNER.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// Install (or with `None` remove) the callback that runs, on any thread,
/// when a launch arrives. Launches that arrived before it was installed trigger
/// it right away. The callback collects them with [`take_batches`].
pub fn set_notifier(notifier: Option<Notifier>) {
    let notify = notifier.clone();
    *NOTIFIER.lock().unwrap_or_else(|error| error.into_inner()) = notifier;
    if let Some(notify) = notify
        && !PENDING
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .is_empty()
    {
        notify();
    }
}

/// What other launches forwarded since the last call.
pub fn take_batches() -> Vec<Batch> {
    std::mem::take(&mut *PENDING.lock().unwrap_or_else(|error| error.into_inner()))
}

/// The most launches kept before the window applies them.
const MAX_PENDING: usize = 16;

#[cfg(windows)]
fn accept(batch: Batch) {
    {
        let mut pending = PENDING.lock().unwrap_or_else(|error| error.into_inner());
        // A source that floods the pipe cannot grow memory without bound.
        if pending.len() < MAX_PENDING {
            pending.push(batch);
        }
    }
    let notifier = NOTIFIER
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    if let Some(notify) = notifier {
        notify();
    }
}

/// Bring the window of the calling UI thread to the front, restoring it when
/// it is minimized.
pub fn activate_window() {
    #[cfg(windows)]
    windows::activate_window();
}

#[cfg(windows)]
mod windows {
    use crate::features::deeplink::{Batch, OpenTarget, Origin, Request};
    use serde::{Deserialize, Serialize};
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::{
        Foundation::{HWND, INVALID_HANDLE_VALUE, LPARAM},
        Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
        System::{
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
                PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
            },
            Threading::GetCurrentThreadId,
        },
        UI::WindowsAndMessaging::{
            ASFW_ANY, AllowSetForegroundWindow, EnumThreadWindows, GetWindowTextW, IsIconic,
            SW_RESTORE, SetForegroundWindow, ShowWindow,
        },
    };

    const ERROR_PIPE_BUSY: i32 = 231;
    const ERROR_PIPE_CONNECTED: i32 = 535;
    /// Requests are a handful of paths; anything larger is not from Loog.
    const MAX_REQUEST: usize = 1 << 20;
    const ACKNOWLEDGED: u8 = b'1';
    /// How long a launch waits for the running window's pipe to be free.
    const BUSY_WAIT: Duration = Duration::from_secs(2);

    /// Version 2 of the request: everything a launch parsed.
    #[derive(Serialize, Deserialize)]
    struct Envelope {
        v: u32,
        batch: Batch,
    }

    /// COMPAT(single-instance-paths-request):
    /// Supports: launchers of Loog versions before typed launches, which send
    /// only the absolute paths of files.
    /// Reason: during an update, or while two installs run, a launcher and the
    /// window it talks to can be different versions.
    /// Replacement: `Envelope`, which the current launcher sends.
    /// Removal: when no Loog version that sends this body is still supported.
    /// No removal version has been scheduled.
    #[derive(Deserialize)]
    struct LegacyRequest {
        paths: Vec<String>,
    }

    /// Per user, and separate for debug builds so `cargo run` never hands its
    /// files to an installed Loog.
    pub fn pipe_name() -> String {
        let user = std::env::var("USERNAME")
            .unwrap_or_default()
            .chars()
            .filter(|character| character.is_alphanumeric())
            .collect::<String>();
        let build = if cfg!(debug_assertions) { ".debug" } else { "" };
        format!(r"\\.\pipe\Loog.OpenFiles{build}.{user}")
    }

    pub enum Claim {
        First(Listener),
        Existing,
        Unavailable,
    }

    pub struct Listener(File);

    /// Create the first instance of the pipe. Windows refuses a second first
    /// instance, which makes this an atomic "am I the first process" check.
    pub fn claim(name: &str) -> Claim {
        let wide = name.encode_utf16().chain([0]).collect::<Vec<_>>();
        let handle = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                4096,
                0,
                std::ptr::null(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return match std::io::Error::last_os_error().raw_os_error() {
                // ERROR_ACCESS_DENIED: the name is taken by a running Loog.
                Some(5) | Some(ERROR_PIPE_BUSY) => Claim::Existing,
                _ => Claim::Unavailable,
            };
        }
        Claim::First(Listener(unsafe { File::from_raw_handle(handle) }))
    }

    impl Listener {
        /// Hand every request to `accept` from a background thread. The one
        /// pipe instance is reused for every client, so the name never
        /// disappears while this process runs.
        pub fn serve(self, accept: impl Fn(Batch) + Send + 'static) {
            let spawned = std::thread::Builder::new()
                .name("single-instance".into())
                .spawn(move || {
                    let pipe = &self.0;
                    let handle = pipe.as_raw_handle();
                    loop {
                        let connected = unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) }
                            != 0
                            || std::io::Error::last_os_error().raw_os_error()
                                == Some(ERROR_PIPE_CONNECTED);
                        if !connected {
                            return;
                        }
                        if let Some(batch) = read_request(pipe) {
                            accept(batch);
                            let mut pipe = pipe;
                            let _ = pipe.write_all(&[ACKNOWLEDGED]);
                            // Disconnecting drops what the client has not read yet.
                            let _ = pipe.sync_all();
                        }
                        unsafe { DisconnectNamedPipe(handle) };
                    }
                });
            // Without the thread this process still works; it just cannot
            // receive files, and clients time out and open their own window.
            let _ = spawned;
        }
    }

    fn read_request(mut pipe: &File) -> Option<Batch> {
        let mut length = [0u8; 4];
        pipe.read_exact(&mut length).ok()?;
        let length = u32::from_le_bytes(length) as usize;
        if length > MAX_REQUEST {
            return None;
        }
        let mut body = vec![0u8; length];
        pipe.read_exact(&mut body).ok()?;
        decode(&body)
    }

    pub fn decode(body: &[u8]) -> Option<Batch> {
        if let Ok(envelope) = serde_json::from_slice::<Envelope>(body) {
            // A newer launcher's request is not guessed at.
            return (envelope.v == 2).then_some(envelope.batch);
        }
        let legacy: LegacyRequest = serde_json::from_slice(body).ok()?;
        Some(Batch {
            origin: Some(Origin::Cli),
            requests: legacy
                .paths
                .into_iter()
                .map(|path| Request::Open(OpenTarget::native(path)))
                .collect(),
            errors: Vec::new(),
        })
    }

    /// Send `batch` to the running window; true once it has taken it.
    pub fn forward(name: &str, batch: &Batch) -> bool {
        let Ok(body) = serde_json::to_vec(&Envelope {
            v: 2,
            batch: batch.clone(),
        }) else {
            return false;
        };
        let deadline = Instant::now() + BUSY_WAIT;
        let mut pipe = loop {
            match OpenOptions::new().read(true).write(true).open(name) {
                Ok(pipe) => break pipe,
                // Another launch is being served right now.
                Err(error)
                    if error.raw_os_error() == Some(ERROR_PIPE_BUSY)
                        && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(15));
                }
                Err(_) => return false,
            }
        };
        // This process was just started by the shell and may take the
        // foreground; let the running window use that right.
        unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        let mut message = (body.len() as u32).to_le_bytes().to_vec();
        message.extend_from_slice(&body);
        let mut acknowledgement = [0u8; 1];
        pipe.write_all(&message).is_ok()
            && pipe.read_exact(&mut acknowledgement).is_ok()
            && acknowledgement[0] == ACKNOWLEDGED
    }

    pub fn activate_window() {
        let mut hwnd: HWND = std::ptr::null_mut();
        unsafe {
            EnumThreadWindows(
                GetCurrentThreadId(),
                Some(find_window),
                &mut hwnd as *mut HWND as isize,
            );
            if hwnd.is_null() {
                return;
            }
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
        }
    }

    unsafe extern "system" fn find_window(hwnd: HWND, output: LPARAM) -> i32 {
        let mut title = [0u16; 16];
        let len = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
        if len > 0
            && "Loog"
                .encode_utf16()
                .eq(title[..len as usize].iter().copied())
        {
            unsafe { *(output as *mut HWND) = hwnd };
            return 0;
        }
        1
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::path::PathBuf;
        use std::sync::mpsc;

        #[test]
        fn a_second_process_hands_its_files_to_the_first() {
            let name = format!(r"\\.\pipe\Loog.OpenFiles.test.{}", std::process::id());
            let Claim::First(listener) = claim(&name) else {
                panic!("the first claim owns the pipe");
            };
            assert!(matches!(claim(&name), Claim::Existing));

            let (sender, received) = mpsc::channel();
            listener.serve(move |batch| sender.send(batch).unwrap());

            let batch = Batch {
                origin: Some(Origin::Url),
                requests: vec![
                    Request::Open(OpenTarget::native(PathBuf::from(r"C:\资料\比赛.txt"))),
                    Request::Open(OpenTarget::native(PathBuf::from(
                        r"C:\folder with spaces\second.rs",
                    ))),
                ],
                errors: vec!["The link is too long".into()],
            };
            let first = Batch {
                requests: batch.requests[..1].to_vec(),
                ..batch.clone()
            };
            // Two launches in a row reuse the one pipe instance.
            assert!(forward(&name, &batch));
            assert!(forward(&name, &first));
            assert_eq!(received.recv_timeout(Duration::from_secs(5)).unwrap(), batch);
            assert_eq!(received.recv_timeout(Duration::from_secs(5)).unwrap(), first);
        }

        #[test]
        fn nothing_is_forwarded_without_a_running_window() {
            let name = format!(r"\\.\pipe\Loog.OpenFiles.none.{}", std::process::id());
            let batch = Batch {
                origin: Some(Origin::Cli),
                requests: vec![Request::Open(OpenTarget::native(r"C:\a.txt"))],
                errors: Vec::new(),
            };
            assert!(!forward(&name, &batch));
        }

        #[test]
        fn the_channel_can_be_taken_over_after_its_owner_is_gone() {
            let name = format!(r"\\.\pipe\Loog.OpenFiles.takeover.{}", std::process::id());
            let Claim::First(owner) = claim(&name) else {
                panic!("the first claim owns the pipe");
            };
            assert!(matches!(claim(&name), Claim::Existing));
            drop(owner);
            assert!(matches!(claim(&name), Claim::First(_)));
        }

        #[test]
        fn a_body_from_an_older_launcher_is_read_as_files() {
            let batch = decode(br#"{"paths":["C:\\a.txt","D:\\b c.rs"]}"#).unwrap();
            assert_eq!(batch.origin, Some(Origin::Cli));
            assert_eq!(
                batch.requests,
                vec![
                    Request::Open(OpenTarget::native(r"C:\a.txt")),
                    Request::Open(OpenTarget::native(r"D:\b c.rs")),
                ]
            );
        }

        #[test]
        fn a_body_that_is_not_understood_is_refused() {
            assert!(decode(b"not json").is_none());
            assert!(decode(br#"{"v":3,"batch":{"requests":[],"errors":[]}}"#).is_none());
            assert!(decode(br#"{"v":2,"batch":{"requests":[{"nope":1}],"errors":[]}}"#).is_none());
            assert!(decode(b"{}").is_none());
        }
    }
}
