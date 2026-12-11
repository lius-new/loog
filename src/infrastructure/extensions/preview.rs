//! Runs the fixed framebuffer transport for an installed preview extension.
use super::tasks;
use crate::domain::extension_ui::{CursorStyle, TextEdit, TextInputUpdate};
use crate::domain::preview::{
    Event, Frame, MAX_LOCATION, Reply, Source, Status, ThemeSnapshot, Viewport,
};
use crate::features::extensions::preview as wire;
use crate::infrastructure::process_job::Job;
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DEADLINE: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(40);
const REPLY_HEADER_LIMIT: usize = 16 * 1024;
const MAX_WAKE_MS: u32 = 5000;
const MAX_COPY: u32 = 16 * 1024 * 1024;
const MAX_PASTE: u32 = 8192;

pub(crate) struct Renderer {
    pub tool: tasks::Spec,
    pub protocol: u32,
    /// The view declared `deeplinks`: it may be told a target and may report a location.
    pub deeplinks: bool,
    pub theme: bool,
}

/// The file a session shows. A provider's file that exists only in memory is written to a
/// private temporary file for the life of the session, so every extension reads a path.
pub(crate) struct Input {
    source: Source,
    // Held so the temporary file lasts as long as the session.
    _temporary: Option<Temporary>,
}

struct Temporary(std::path::PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Input {
    /// A local file, which must still be the one the editor saw (same size and time).
    pub(crate) fn local(
        path: &Path,
        size: u64,
        modified: Option<SystemTime>,
    ) -> Result<Self, String> {
        let metadata = std::fs::metadata(path).map_err(|error| error.to_string())?;
        if !metadata.is_file() {
            return Err("The preview requires a regular file.".into());
        }
        if metadata.len() != size || metadata.modified().ok() != modified {
            return Err("The file changed while opening. Open it again to preview it.".into());
        }
        Self::describe(path, metadata.len(), modified, None)
    }

    pub(crate) fn provided(bytes: &[u8]) -> Result<Self, String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "loog-preview-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&path, bytes).map_err(|error| error.to_string())?;
        let temporary = Temporary(path);
        let metadata = std::fs::metadata(&temporary.0).map_err(|error| error.to_string())?;
        let path = temporary.0.clone();
        Self::describe(
            &path,
            bytes.len() as u64,
            metadata.modified().ok(),
            Some(temporary),
        )
    }

    fn describe(
        path: &Path,
        length: u64,
        modified: Option<SystemTime>,
        temporary: Option<Temporary>,
    ) -> Result<Self, String> {
        if path.to_str().is_none() {
            return Err("The preview requires a file whose path is valid text.".into());
        }
        Ok(Self {
            source: Source {
                path: path.to_path_buf(),
                length,
                modified: modified
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map(|time| time.as_nanos()),
            },
            _temporary: temporary,
        })
    }
}

pub(crate) struct Session {
    events: Arc<Mutex<VecDeque<Event>>>,
    ready: mpsc::SyncSender<()>,
    motion: Arc<Mutex<Option<Event>>>,
    theme: Option<Arc<Mutex<ThemeUpdates>>>,
    cancelled: Arc<AtomicBool>,
}

/// The latest theme does not compete with input for queue space.
struct ThemeUpdates {
    latest: ThemeSnapshot,
    sent: ThemeSnapshot,
}

impl ThemeUpdates {
    fn take(&mut self) -> Option<ThemeSnapshot> {
        if self.latest == self.sent {
            return None;
        }
        self.sent = self.latest;
        Some(self.sent)
    }
}

impl Session {
    pub(crate) fn start(
        renderer: Renderer,
        input: impl FnOnce() -> Result<Input, String> + Send + 'static,
        viewport: Viewport,
        publish: impl Fn(Result<Reply, String>) + Send + 'static,
        // The clipboard's text, for a view that asks for it; the application knows how to read it.
        clipboard: impl Fn() -> String + Send + 'static,
        // The place a link named in the file, for a view that declared links.
        target: Option<String>,
        theme: ThemeSnapshot,
    ) -> Result<Self, String> {
        if viewport.byte_len().is_none() {
            return Err("The preview surface exceeds its size limit.".into());
        }
        let (ready, receive) = mpsc::sync_channel(1);
        let events = Arc::new(Mutex::new(VecDeque::new()));
        let pending = events.clone();
        let motion = Arc::new(Mutex::new(None));
        let pending_motion = motion.clone();
        let initial_theme = (renderer.protocol == 2 && renderer.theme).then_some(theme);
        let theme =
            initial_theme.map(|sent| Arc::new(Mutex::new(ThemeUpdates { latest: sent, sent })));
        let pending_theme = theme.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stopped = cancelled.clone();
        std::thread::Builder::new()
            .name("loog-preview-session".into())
            .spawn(move || {
                let result = (|| {
                    if stopped.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    let input = input()?;
                    if stopped.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    run(
                        &renderer,
                        &input.source,
                        viewport,
                        &Inputs {
                            events: &pending,
                            motion: &pending_motion,
                            theme: pending_theme.as_deref(),
                            stopped: &stopped,
                            ready: &receive,
                        },
                        &publish,
                        &clipboard,
                        wire::OpenOptions {
                            deeplinks: renderer.deeplinks,
                            target: target.as_deref(),
                            theme: initial_theme,
                        },
                    )
                })();
                if let Err(error) = result
                    && !stopped.load(Ordering::Relaxed)
                {
                    publish(Err(error));
                }
            })
            .map_err(|error| format!("Could not start the preview session: {error}"))?;
        Ok(Self {
            events,
            ready,
            motion,
            theme,
            cancelled,
        })
    }

    pub(crate) fn set_theme(&self, snapshot: ThemeSnapshot) {
        let Some(theme) = &self.theme else {
            return;
        };
        let mut theme = theme.lock().unwrap();
        if theme.latest != snapshot {
            theme.latest = snapshot;
            drop(theme);
            let _ = self.ready.try_send(());
        }
    }

    pub(crate) fn send(&self, event: Event) -> bool {
        if matches!(&event, Event::Pointer { phase: "move", .. }) {
            *self.motion.lock().unwrap() = Some(event);
            let _ = self.ready.try_send(());
            return true;
        }
        if matches!(&event, Event::Pointer { .. } | Event::Resize(_)) {
            self.motion.lock().unwrap().take();
        }
        let mut events = self.events.lock().unwrap();
        // Drop intermediate composition frames, never committed text or cancellation.
        if let (
            Event::Text {
                id,
                edit: TextEdit::Preedit { .. },
            },
            Some(Event::Text {
                id: last,
                edit: TextEdit::Preedit { .. },
            }),
        ) = (&event, events.back())
            && id == last
        {
            events.pop_back();
        } else if events.len() >= 8 && !matches!(&event, Event::Text { .. }) {
            return false;
        }
        events.push_back(event);
        drop(events);
        !matches!(
            self.ready.try_send(()),
            Err(mpsc::TrySendError::Disconnected(_))
        )
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

fn run(
    renderer: &Renderer,
    source: &Source,
    mut viewport: Viewport,
    inputs: &Inputs<'_>,
    publish: &impl Fn(Result<Reply, String>),
    clipboard: &impl Fn() -> String,
    options: wire::OpenOptions<'_>,
) -> Result<(), String> {
    let stopped = inputs.stopped;
    let mut child = tasks::command(&renderer.tool)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not launch the preview extension: {error}"))?;
    let tree = Job::adopt(&child);
    let input = child.stdin.take().expect("piped stdin");
    let output = child.stdout.take().expect("piped stdout");
    let mut errors = child.stderr.take().expect("piped stderr");
    std::thread::scope(|scope| {
        let (write, packets) = mpsc::sync_channel::<Vec<u8>>(1);
        scope.spawn(move || pump_packets(input, packets));
        let (frames, read) = mpsc::sync_channel(1);
        scope.spawn(move || pump_frames(output, renderer.protocol, frames));
        let diagnostics = scope.spawn(move || {
            let mut output = Vec::new();
            let _ = errors.by_ref().take(4096).read_to_end(&mut output);
            let _ = io::copy(&mut errors, &mut io::sink());
            output
        });

        let result = (|| -> Result<(), &'static str> {
            let mut request = wire::open(viewport, source, renderer.protocol, options);
            let mut needs_frame = true;
            let mut wake_at: Option<Instant>;
            let mut paste_wanted: Option<u32>;
            while !stopped.load(Ordering::Relaxed) {
                write
                    .try_send(request)
                    .map_err(|_| "The preview extension stopped reading requests.")?;
                let Some(wait) =
                    await_reply(&read, renderer, viewport, needs_frame, stopped, publish)?
                else {
                    return Ok(());
                };
                wake_at = wait.wake_at;
                paste_wanted = wait.paste;
                let Some(event) =
                    next_event(inputs, clipboard, &mut child, &mut paste_wanted, wake_at)?
                else {
                    return Ok(());
                };
                needs_frame = if let Event::Resize(value) = event {
                    viewport = value;
                    true
                } else {
                    false
                };
                request = wire::event(event);
            }
            Ok(())
        })();
        drop(write);
        drop(read);
        let _ = child.kill();
        drop(tree);
        let _ = child.wait();
        let report = diagnostics.join().unwrap_or_default();
        result.map_err(|error| failure_message(error, &report))
    })
}

/// Writes request packets to the extension until it stops reading.
fn pump_packets(mut input: impl Write, packets: mpsc::Receiver<Vec<u8>>) {
    while let Ok(packet) = packets.recv() {
        if input
            .write_all(&packet)
            .and_then(|_| input.flush())
            .is_err()
        {
            break;
        }
    }
}

/// Reads reply frames from the extension until the stream fails or nobody listens.
fn pump_frames(
    mut output: impl Read,
    protocol: u32,
    frames: mpsc::SyncSender<Result<Reply, &'static str>>,
) {
    loop {
        let frame = read_reply(&mut output, protocol);
        let failed = frame.is_err();
        if frames.send(frame).is_err() || failed {
            break;
        }
    }
}

/// The failure to show: the last line the extension wrote to stderr, if any.
fn failure_message(error: &str, report: &[u8]) -> String {
    let report = String::from_utf8_lossy(report);
    let last = report.lines().rev().find(|line| !line.trim().is_empty());
    last.map_or_else(
        || error.to_owned(),
        |message| message.chars().take(400).collect(),
    )
}

/// When the view wants to wake itself and whether it asked for the clipboard.
struct Wait {
    wake_at: Option<Instant>,
    paste: Option<u32>,
}

/// Waits for the reply to the last request. `None` means the preview was stopped.
fn await_reply(
    read: &mpsc::Receiver<Result<Reply, &'static str>>,
    renderer: &Renderer,
    viewport: Viewport,
    needs_frame: bool,
    stopped: &AtomicBool,
    publish: &impl Fn(Result<Reply, String>),
) -> Result<Option<Wait>, &'static str> {
    let deadline = Instant::now() + DEADLINE;
    loop {
        if stopped.load(Ordering::Relaxed) {
            return Ok(None);
        }
        match read.recv_timeout(POLL) {
            Ok(Ok(reply))
                if reply
                    .frame
                    .as_ref()
                    .map_or(!needs_frame, |frame| frame.viewport == viewport) =>
            {
                if !renderer.deeplinks && (reply.location.is_some() || reply.copy_link) {
                    return Err("The preview extension used links without declaring them.");
                }
                let wait = Wait {
                    wake_at: reply.wake.map(|wake| Instant::now() + wake),
                    paste: reply.paste,
                };
                if reply.text_input.as_ref().is_some_and(|state| {
                    !state.valid_in(viewport.width as f32, viewport.height as f32)
                }) {
                    return Err("The preview extension returned an invalid text input target.");
                }
                if reply.frame.is_some()
                    || reply.status.is_some()
                    || reply.text_input.is_some()
                    || reply.cursor.is_some()
                    || reply.location.is_some()
                    || reply.copy_link
                {
                    publish(Ok(reply));
                }
                return Ok(Some(wait));
            }
            Ok(Ok(_)) => return Err("The preview extension returned the wrong frame size."),
            Ok(Err(error)) => return Err(error),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("The preview extension stopped.");
            }
            Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() >= deadline => {
                return Err("The preview extension did not respond in time.");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Where the next event for the preview comes from.
struct Inputs<'a> {
    events: &'a Mutex<VecDeque<Event>>,
    motion: &'a Mutex<Option<Event>>,
    theme: Option<&'a Mutex<ThemeUpdates>>,
    stopped: &'a AtomicBool,
    ready: &'a mpsc::Receiver<()>,
}

/// Waits for the next event to send. `None` means the preview was stopped.
fn next_event(
    inputs: &Inputs,
    clipboard: &impl Fn() -> String,
    child: &mut std::process::Child,
    paste_wanted: &mut Option<u32>,
    wake_at: Option<Instant>,
) -> Result<Option<Event>, &'static str> {
    loop {
        if inputs.stopped.load(Ordering::Relaxed) {
            return Ok(None);
        }
        // The view asked for the clipboard; whatever it holds, the answer is the next event.
        if let Some(limit) = paste_wanted.take() {
            let text = clipboard();
            return Ok(Some(Event::Paste(
                text.chars().take(limit as usize).collect(),
            )));
        }
        if let Some(theme) = inputs
            .theme
            .and_then(|pending| pending.lock().unwrap().take())
        {
            return Ok(Some(Event::Theme(theme)));
        }
        if let Some(event) = inputs.events.lock().unwrap().pop_front() {
            return Ok(Some(event));
        }
        if let Some(event) = inputs.motion.lock().unwrap().take() {
            return Ok(Some(event));
        }
        if wake_at.is_some_and(|at| Instant::now() >= at) {
            return Ok(Some(Event::Tick));
        }
        match inputs.ready.recv_timeout(POLL) {
            Ok(()) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if child.try_wait().ok().flatten().is_some() {
                    return Err("The preview extension stopped.");
                }
            }
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplyHeader {
    width: u32,
    height: u32,
    status: Option<Status>,
    text_input: Option<TextInputUpdate>,
    cursor: Option<CursorStyle>,
    /// Milliseconds, 1 to 5000.
    wake: Option<u32>,
    /// Bytes of UTF-8 text for the clipboard, which follow the pixels.
    copy: Option<u32>,
    /// Characters of the clipboard's text the view wants, 1 to 8192.
    paste: Option<u32>,
    /// Where the view is, 0 to 1024 bytes; empty means nowhere in particular.
    location: Option<String>,
    /// Copy a link to the current place.
    copy_link: Option<bool>,
}

fn read_reply(read: &mut impl Read, protocol: u32) -> Result<Reply, &'static str> {
    let mut prefix = [0; 4];
    read.read_exact(&mut prefix)
        .map_err(|_| "The preview extension closed the frame stream.")?;
    let length = u32::from_le_bytes(prefix);
    // COMPAT(preview-protocol-v1): Preserve width/height replies for existing
    // framebuffer-only packages. V2 precedes the pixels with a JSON header.
    // Remove this branch when v1 support ends; no removal is scheduled.
    let header = if protocol == 1 {
        read.read_exact(&mut prefix)
            .map_err(|_| "The preview extension returned a truncated frame header.")?;
        ReplyHeader {
            width: length,
            height: u32::from_le_bytes(prefix),
            status: None,
            text_input: None,
            cursor: None,
            wake: None,
            copy: None,
            paste: None,
            location: None,
            copy_link: None,
        }
    } else {
        let length = length as usize;
        if !(2..=REPLY_HEADER_LIMIT).contains(&length) {
            return Err("The preview extension returned an invalid reply header size.");
        }
        let mut header = vec![0; length];
        read.read_exact(&mut header)
            .map_err(|_| "The preview extension returned a truncated reply header.")?;
        serde_json::from_slice::<ReplyHeader>(&header)
            .map_err(|_| "The preview extension returned an invalid reply header.")?
    };
    if header.status.as_ref().is_some_and(|status| !status.valid()) {
        return Err("The preview extension returned invalid UI nodes.");
    }
    if header
        .wake
        .is_some_and(|wake| !(1..=MAX_WAKE_MS).contains(&wake))
    {
        return Err("The preview extension returned an invalid wake delay.");
    }
    let viewport = Viewport {
        width: header.width,
        height: header.height,
    };
    if header
        .paste
        .is_some_and(|paste| !(1..=MAX_PASTE).contains(&paste))
    {
        return Err("The preview extension asked for an invalid amount of pasted text.");
    }
    if header.location.as_ref().is_some_and(|location| {
        location.len() > MAX_LOCATION || location.chars().any(char::is_control)
    }) {
        return Err("The preview extension returned an invalid location.");
    }
    if header.copy.is_some_and(|copy| copy > MAX_COPY) {
        return Err("The preview extension returned too much text to copy.");
    }
    let frame = read_pixels(read, viewport)?;
    let copy =
        match header.copy {
            Some(length) if length > 0 => {
                let mut bytes = vec![0; length as usize];
                read.read_exact(&mut bytes)
                    .map_err(|_| "The preview extension returned truncated text to copy.")?;
                Some(String::from_utf8(bytes).map_err(
                    |_| "The preview extension returned text to copy that is not UTF-8.",
                )?)
            }
            _ => None,
        };
    Ok(Reply {
        frame,
        status: header.status,
        text_input: header.text_input,
        cursor: header.cursor,
        wake: header
            .wake
            .map(|wake| Duration::from_millis(u64::from(wake))),
        copy,
        paste: header.paste,
        location: header.location,
        copy_link: header.copy_link.unwrap_or(false),
    })
}

fn read_pixels(read: &mut impl Read, viewport: Viewport) -> Result<Option<Frame>, &'static str> {
    if viewport.width == 0 && viewport.height == 0 {
        return Ok(None);
    }
    let length = viewport
        .byte_len()
        .ok_or("The preview extension returned invalid frame dimensions.")?;
    let mut bgra = vec![0; length];
    read.read_exact(&mut bgra)
        .map_err(|_| "The preview extension returned a truncated frame.")?;
    Ok(Some(Frame {
        viewport,
        bgra: bgra.into(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_change_keeps_only_the_latest_value_even_when_input_is_full() {
        let initial = ThemeSnapshot::default();
        let light = ThemeSnapshot {
            background: 0xffffff,
            ..initial
        };
        let custom = ThemeSnapshot {
            accent: 0x723abc,
            ..light
        };
        let (ready, receiver) = mpsc::sync_channel(1);
        let session = Session {
            events: Arc::new(Mutex::new(VecDeque::from(vec![Event::Tick; 8]))),
            ready,
            motion: Arc::new(Mutex::new(None)),
            theme: Some(Arc::new(Mutex::new(ThemeUpdates {
                latest: initial,
                sent: initial,
            }))),
            cancelled: Arc::new(AtomicBool::new(false)),
        };
        let pending = session.theme.as_ref().unwrap();
        session.set_theme(light);
        session.set_theme(initial);
        assert!(receiver.try_recv().is_ok());
        assert_eq!(pending.lock().unwrap().take(), None);
        session.set_theme(light);
        session.set_theme(custom);
        assert!(receiver.try_recv().is_ok());
        assert_eq!(pending.lock().unwrap().take(), Some(custom));
        assert_eq!(pending.lock().unwrap().take(), None);
        session.set_theme(custom);
        assert!(receiver.try_recv().is_err());
        assert_eq!(session.events.lock().unwrap().len(), 8);
    }

    #[test]
    fn a_source_names_a_file_of_any_size_without_reading_it_and_notices_a_change() {
        let path = std::env::temp_dir().join(format!("loog-preview-input-{}", std::process::id()));
        std::fs::write(&path, b"abc").unwrap();
        let modified = std::fs::metadata(&path).unwrap().modified().ok();
        let input = Input::local(&path, 3, modified).unwrap();
        assert_eq!(
            (input.source.path.as_path(), input.source.length),
            (path.as_path(), 3)
        );
        assert!(input.source.modified.is_some());
        std::fs::write(&path, b"abcd").unwrap();
        assert!(Input::local(&path, 3, modified).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_provided_file_lives_in_a_temporary_file_until_the_session_ends() {
        let input = Input::provided(b"hello").unwrap();
        let path = input.source.path.clone();
        assert_eq!(std::fs::read(&path).unwrap(), b"hello");
        assert_eq!(input.source.length, 5);
        drop(input);
        assert!(!path.exists());
    }

    #[test]
    fn the_transport_only_reads_raw_pixels_and_rejects_invalid_buffers() {
        let mut message = [1_u32.to_le_bytes(), 1_u32.to_le_bytes(), [3, 2, 1, 255]].concat();
        let frame = read_reply(&mut message.as_slice(), 1)
            .unwrap()
            .frame
            .unwrap();
        assert_eq!(
            frame.viewport,
            Viewport {
                width: 1,
                height: 1
            }
        );
        assert_eq!(&*frame.bgra, &[3, 2, 1, 255]);
        message.pop();
        assert!(read_reply(&mut message.as_slice(), 1).is_err());
        assert!(read_reply(&mut &[0; 8][..], 1).unwrap().frame.is_none());
    }

    #[test]
    fn a_reply_may_carry_text_for_the_clipboard_after_its_pixels() {
        let packet = |header: serde_json::Value, tail: &[u8]| {
            let bytes = header.to_string();
            [
                (bytes.len() as u32).to_le_bytes().as_slice(),
                bytes.as_bytes(),
                tail,
            ]
            .concat()
        };
        let text = "a\tb\n中".as_bytes();
        let header = serde_json::json!({"width": 0, "height": 0, "copy": text.len()});
        let reply = read_reply(&mut packet(header.clone(), text).as_slice(), 2).unwrap();
        assert_eq!(reply.copy.as_deref(), Some("a\tb\n中"));
        assert!(
            read_reply(&mut packet(header, &text[..2]).as_slice(), 2).is_err(),
            "truncated text"
        );
        let invalid = serde_json::json!({"width": 0, "height": 0, "copy": 2});
        assert!(read_reply(&mut packet(invalid, &[0xff, 0xfe]).as_slice(), 2).is_err());
        let huge = serde_json::json!({"width": 0, "height": 0, "copy": MAX_COPY + 1});
        assert!(read_reply(&mut packet(huge, &[]).as_slice(), 2).is_err());
        let none = serde_json::json!({"width": 0, "height": 0});
        assert_eq!(
            read_reply(&mut packet(none, &[]).as_slice(), 2)
                .unwrap()
                .copy,
            None
        );
    }

    #[test]
    fn a_reply_may_ask_for_the_clipboard_text_up_to_a_limit() {
        let packet = |paste: Option<u32>| {
            let bytes = serde_json::json!({"width": 0, "height": 0, "paste": paste}).to_string();
            [
                (bytes.len() as u32).to_le_bytes().as_slice(),
                bytes.as_bytes(),
            ]
            .concat()
        };
        let ask = |value| read_reply(&mut packet(value).as_slice(), 2);
        assert_eq!(ask(None).unwrap().paste, None);
        assert_eq!(ask(Some(128)).unwrap().paste, Some(128));
        assert!(ask(Some(0)).is_err());
        assert!(ask(Some(MAX_PASTE + 1)).is_err());
    }

    #[test]
    fn a_reply_may_report_a_location_and_ask_for_a_link_to_it() {
        let read = |value: serde_json::Value| {
            let bytes = value.to_string();
            let packet = [
                (bytes.len() as u32).to_le_bytes().as_slice(),
                bytes.as_bytes(),
            ]
            .concat();
            read_reply(&mut packet.as_slice(), 2)
        };
        let reply = read(serde_json::json!({
            "width": 0, "height": 0, "location": "sheet=2;cell=B7", "copy_link": true
        }))
        .unwrap();
        assert_eq!(reply.location.as_deref(), Some("sheet=2;cell=B7"));
        assert!(reply.copy_link);
        // An empty location clears it.
        let cleared = read(serde_json::json!({"width": 0, "height": 0, "location": ""})).unwrap();
        assert_eq!(cleared.location.as_deref(), Some(""));
        assert!(!cleared.copy_link);
        let long = "x".repeat(MAX_LOCATION + 1);
        assert!(read(serde_json::json!({"width": 0, "height": 0, "location": long})).is_err());
        assert!(read(serde_json::json!({"width": 0, "height": 0, "location": "a\nb"})).is_err());
    }

    #[test]
    fn a_reply_may_ask_for_one_tick_within_five_seconds() {
        let packet = |wake: Option<u32>| {
            let bytes = serde_json::json!({"width": 0, "height": 0, "wake": wake}).to_string();
            [
                (bytes.len() as u32).to_le_bytes().as_slice(),
                bytes.as_bytes(),
            ]
            .concat()
        };
        let wake = |value| read_reply(&mut packet(value).as_slice(), 2);
        assert_eq!(wake(None).unwrap().wake, None);
        assert_eq!(
            wake(Some(1200)).unwrap().wake,
            Some(Duration::from_millis(1200))
        );
        assert!(wake(Some(0)).is_err());
        assert!(wake(Some(MAX_WAKE_MS + 1)).is_err());
    }

    #[test]
    fn preview_cursor_updates_can_travel_without_pixels() {
        for (json, expected) in [
            (
                r#"{"width":0,"height":0,"cursor":"resize-horizontal"}"#,
                Some(CursorStyle::ResizeHorizontal),
            ),
            (
                r#"{"width":0,"height":0,"cursor":"default"}"#,
                Some(CursorStyle::Default),
            ),
            (r#"{"width":0,"height":0}"#, None),
        ] {
            let mut bytes = (json.len() as u32).to_le_bytes().to_vec();
            bytes.extend_from_slice(json.as_bytes());
            let reply = read_reply(&mut bytes.as_slice(), 2).unwrap();
            assert!(reply.frame.is_none());
            assert_eq!(reply.cursor, expected);
        }
    }

    #[test]
    fn preview_text_input_registration_and_release_can_travel_without_pixels() {
        let read = |state: serde_json::Value| {
            let header =
                serde_json::json!({"width": 0, "height": 0, "text_input": state}).to_string();
            let packet = [
                (header.len() as u32).to_le_bytes().as_slice(),
                header.as_bytes(),
            ]
            .concat();
            read_reply(&mut packet.as_slice(), 2).unwrap()
        };
        let reply = read(serde_json::json!({
            "state": "active",
            "id": "filter",
            "label": "Filter",
            "caret": {"x": 200, "y": 13, "height": 15}
        }));
        assert!(reply.frame.is_none());
        let state = reply.text_input.unwrap();
        assert!(state.valid_in(420.0, 208.0));
        assert!(!state.valid_in(420.0, 20.0));
        let TextInputUpdate::Active(target) = state else {
            panic!("the editable control should be registered");
        };
        assert_eq!(target.id, "filter");
        let reply = read(serde_json::json!({"state": "inactive"}));
        assert!(matches!(reply.text_input, Some(TextInputUpdate::Inactive)));
    }

    #[test]
    fn preview_statusbar_updates_can_travel_without_pixels() {
        let packet = |value: serde_json::Value| {
            let bytes = value.to_string();
            [
                (bytes.len() as u32).to_le_bytes().as_slice(),
                bytes.as_bytes(),
            ]
            .concat()
        };
        let item = serde_json::json!({"id": "action", "kind": "button", "text": "Action"});
        let update = |items| {
            serde_json::json!({
                "width": 0, "height": 0, "status": {"gap": 4, "items": items}
            })
        };
        let message = packet(update(vec![item.clone()]));
        let reply = read_reply(&mut message.as_slice(), 2).unwrap();
        assert!(reply.frame.is_none());
        assert_eq!(reply.status.unwrap().items[0].id, "action");
        assert!(
            read_reply(&mut packet(update(vec![])).as_slice(), 2)
                .unwrap()
                .status
                .unwrap()
                .items
                .is_empty()
        );
        assert!(read_reply(&mut packet(update(vec![item.clone(), item])).as_slice(), 2).is_err());
        assert!(
            read_reply(
                &mut (REPLY_HEADER_LIMIT as u32 + 1).to_le_bytes().as_slice(),
                2
            )
            .is_err()
        );
    }
}
