//! Opening files in the window that is already running.
//!
//! The first Loog process of a user claims a named pipe. A later launch that
//! only names files (Explorer's "Open with Loog", `loog file.rs`) sends them
//! through that pipe, waits for the acknowledgement and exits, so the files
//! open as tabs in the existing window. Launches that need a window of their
//! own (folders, `--trust`, `--new-window`, nothing to open) are never sent,
//! and a launch that cannot reach the running window opens its own.
//!
//! Windows only. Elsewhere every launch keeps its own window.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

type Notifier = Arc<dyn Fn() + Send + Sync>;

static PENDING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static NOTIFIER: Mutex<Option<Notifier>> = Mutex::new(None);

/// What this process should do after looking for a running window.
#[derive(Debug, PartialEq, Eq)]
pub enum Startup {
    /// Open a window: this process is the first, or must not reuse another.
    Window,
    /// The files were opened by the running window; exit.
    Forwarded,
}

/// Claim the right to receive files for this user, or hand `files` to the
/// process that holds it. `files` is `None` when this launch needs its own
/// window, in which case nothing is sent.
pub fn start(files: Option<Vec<PathBuf>>) -> Startup {
    #[cfg(windows)]
    {
        match windows::claim(&windows::pipe_name()) {
            windows::Claim::First(listener) => {
                listener.serve(|paths| accept(paths));
                Startup::Window
            }
            windows::Claim::Existing => match files {
                Some(files) if windows::forward(&windows::pipe_name(), &files) => {
                    Startup::Forwarded
                }
                _ => Startup::Window,
            },
            windows::Claim::Unavailable => Startup::Window,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = files;
        Startup::Window
    }
}

/// Install (or with `None` remove) the callback that runs, on any thread,
/// when files arrive. Files that arrived before it was installed trigger it
/// right away. The callback collects them with [`take_files`].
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

/// The files forwarded by other launches since the last call.
pub fn take_files() -> Vec<PathBuf> {
    std::mem::take(&mut *PENDING.lock().unwrap_or_else(|error| error.into_inner()))
}

#[cfg(windows)]
fn accept(paths: Vec<PathBuf>) {
    PENDING
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .extend(paths);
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
    use serde::{Deserialize, Serialize};
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::path::PathBuf;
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

    #[derive(Serialize, Deserialize)]
    struct Request {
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
        pub fn serve(self, accept: impl Fn(Vec<PathBuf>) + Send + 'static) {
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
                        if let Some(paths) = read_request(pipe) {
                            accept(paths);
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

    fn read_request(mut pipe: &File) -> Option<Vec<PathBuf>> {
        let mut length = [0u8; 4];
        pipe.read_exact(&mut length).ok()?;
        let length = u32::from_le_bytes(length) as usize;
        if length > MAX_REQUEST {
            return None;
        }
        let mut body = vec![0u8; length];
        pipe.read_exact(&mut body).ok()?;
        let request: Request = serde_json::from_slice(&body).ok()?;
        Some(request.paths.into_iter().map(PathBuf::from).collect())
    }

    /// Send `files` to the running window; true once it has taken them.
    pub fn forward(name: &str, files: &[PathBuf]) -> bool {
        let Some(paths) = files
            .iter()
            .map(|path| path.to_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        let Ok(body) = serde_json::to_vec(&Request { paths }) else {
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
        use std::sync::mpsc;

        #[test]
        fn a_second_process_hands_its_files_to_the_first() {
            let name = format!(r"\\.\pipe\Loog.OpenFiles.test.{}", std::process::id());
            let Claim::First(listener) = claim(&name) else {
                panic!("the first claim owns the pipe");
            };
            assert!(matches!(claim(&name), Claim::Existing));

            let (sender, received) = mpsc::channel();
            listener.serve(move |paths| sender.send(paths).unwrap());

            let files = vec![
                PathBuf::from(r"C:\资料\比赛.txt"),
                PathBuf::from(r"C:\folder with spaces\second.rs"),
            ];
            // Two launches in a row reuse the one pipe instance.
            assert!(forward(&name, &files));
            assert!(forward(&name, &files[..1]));
            assert_eq!(received.recv_timeout(Duration::from_secs(5)).unwrap(), files);
            assert_eq!(
                received.recv_timeout(Duration::from_secs(5)).unwrap(),
                files[..1]
            );
        }

        #[test]
        fn nothing_is_forwarded_without_a_running_window() {
            let name = format!(r"\\.\pipe\Loog.OpenFiles.none.{}", std::process::id());
            assert!(!forward(&name, &[PathBuf::from(r"C:\a.txt")]));
        }
    }
}
