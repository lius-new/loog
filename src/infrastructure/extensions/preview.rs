//! Runs the fixed framebuffer transport for an installed preview extension.
use super::tasks::{self, Spec};
use crate::domain::preview::{Event, Frame, Viewport};
use crate::features::extensions::preview as wire;
use crate::infrastructure::process_job::Job;
use std::io::{self, Read, Write};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

pub(crate) const INPUT_LIMIT: u64 = 64 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(40);

pub(crate) struct Session {
    events: mpsc::SyncSender<Event>,
    motion: Arc<Mutex<Option<Event>>>,
    cancelled: Arc<AtomicBool>,
}

impl Session {
    pub(crate) fn start(
        spec: Spec,
        input: impl FnOnce() -> Result<Arc<Vec<u8>>, String> + Send + 'static,
        viewport: Viewport,
        publish: impl Fn(Result<Frame, String>) + Send + 'static,
    ) -> Result<Self, String> {
        if viewport.byte_len().is_none() {
            return Err("The preview surface exceeds its size limit.".into());
        }
        let (events, receive) = mpsc::sync_channel(8);
        let motion = Arc::new(Mutex::new(None));
        let pending_motion = motion.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stopped = cancelled.clone();
        std::thread::Builder::new()
            .name("loog-preview-session".into())
            .spawn(move || {
                let result = (|| {
                    if stopped.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    let bytes = input()?;
                    if stopped.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    if bytes.len() as u64 > INPUT_LIMIT {
                        return Err("The file exceeds the 64 MiB preview limit.".into());
                    }
                    run(
                        &spec,
                        bytes,
                        viewport,
                        receive,
                        &pending_motion,
                        &stopped,
                        &publish,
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
            motion,
            cancelled,
        })
    }

    pub(crate) fn send(&self, event: Event) -> bool {
        if matches!(&event, Event::Pointer { phase: "move", .. }) {
            *self.motion.lock().unwrap() = Some(event);
            return true;
        }
        if matches!(&event, Event::Pointer { .. } | Event::Resize(_)) {
            self.motion.lock().unwrap().take();
        }
        self.events.try_send(event).is_ok()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

type Outbound = (Vec<u8>, Option<Arc<Vec<u8>>>);

fn run(
    spec: &Spec,
    bytes: Arc<Vec<u8>>,
    mut viewport: Viewport,
    events: mpsc::Receiver<Event>,
    motion: &Mutex<Option<Event>>,
    stopped: &AtomicBool,
    publish: &impl Fn(Result<Frame, String>),
) -> Result<(), String> {
    let mut child = tasks::command(spec)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not launch the preview extension: {error}"))?;
    let tree = Job::adopt(&child);
    let mut input = child.stdin.take().expect("piped stdin");
    let mut output = child.stdout.take().expect("piped stdout");
    let mut errors = child.stderr.take().expect("piped stderr");
    let timeout = "The preview extension did not respond in time.";
    std::thread::scope(|scope| {
        let (write, packets) = mpsc::sync_channel::<Outbound>(1);
        scope.spawn(move || {
            while let Ok((header, bytes)) = packets.recv() {
                let result = input.write_all(&header).and_then(|_| {
                    if let Some(bytes) = bytes {
                        input.write_all(&bytes)?;
                    }
                    input.flush()
                });
                if result.is_err() {
                    break;
                }
            }
        });
        let (frames, read) = mpsc::sync_channel(1);
        scope.spawn(move || {
            loop {
                let frame = read_frame(&mut output);
                let failed = frame.is_err();
                if frames.send(frame).is_err() || failed {
                    break;
                }
            }
        });
        let diagnostics = scope.spawn(move || {
            let mut output = Vec::new();
            let _ = errors.by_ref().take(4096).read_to_end(&mut output);
            let _ = io::copy(&mut errors, &mut io::sink());
            output
        });

        let result = (|| {
            let mut request = (wire::open(viewport, bytes.len()), Some(bytes));
            let mut needs_frame = true;
            while !stopped.load(Ordering::Relaxed) {
                write
                    .try_send(request)
                    .map_err(|_| "The preview extension stopped reading requests.")?;
                let deadline = Instant::now() + DEADLINE;
                loop {
                    if stopped.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    match read.recv_timeout(POLL) {
                        Ok(Ok(Some(frame))) if frame.viewport == viewport => {
                            publish(Ok(frame));
                            break;
                        }
                        Ok(Ok(None)) if !needs_frame => break,
                        Ok(Ok(_)) => {
                            return Err("The preview extension returned the wrong frame size.");
                        }
                        Ok(Err(error)) => return Err(error),
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            return Err("The preview extension stopped.");
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() >= deadline => {
                            return Err(timeout);
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }
                let event = loop {
                    if stopped.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    match events.try_recv() {
                        Ok(event) => break event,
                        Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
                        Err(mpsc::TryRecvError::Empty) => {}
                    }
                    if let Some(event) = motion.lock().unwrap().take() {
                        break event;
                    }
                    match events.recv_timeout(POLL) {
                        Ok(event) => break event,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if child.try_wait().ok().flatten().is_some() {
                                return Err("The preview extension stopped.");
                            }
                        }
                    }
                };
                needs_frame = if let Event::Resize(value) = event {
                    viewport = value;
                    true
                } else {
                    false
                };
                request = (wire::event(event), None);
            }
            Ok(())
        })();
        drop(write);
        drop(read);
        let _ = child.kill();
        drop(tree);
        let _ = child.wait();
        let report = diagnostics.join().unwrap_or_default();
        result.map_err(|error| {
            let report = String::from_utf8_lossy(&report);
            let last = report.lines().rev().find(|line| !line.trim().is_empty());
            last.map_or_else(
                || error.to_owned(),
                |message| message.chars().take(400).collect(),
            )
        })
    })
}

fn read_frame(read: &mut impl Read) -> Result<Option<Frame>, &'static str> {
    let mut dimensions = [0_u8; 8];
    read.read_exact(&mut dimensions)
        .map_err(|_| "The preview extension closed the frame stream.")?;
    let viewport = Viewport {
        width: u32::from_le_bytes(dimensions[..4].try_into().unwrap()),
        height: u32::from_le_bytes(dimensions[4..].try_into().unwrap()),
    };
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
    fn the_transport_only_reads_raw_pixels_and_rejects_invalid_buffers() {
        let mut message = [1_u32.to_le_bytes(), 1_u32.to_le_bytes(), [3, 2, 1, 255]].concat();
        let frame = read_frame(&mut message.as_slice()).unwrap().unwrap();
        assert_eq!(
            frame.viewport,
            Viewport {
                width: 1,
                height: 1
            }
        );
        assert_eq!(&*frame.bgra, &[3, 2, 1, 255]);
        message.pop();
        assert!(read_frame(&mut message.as_slice()).is_err());
        assert!(read_frame(&mut &[0; 8][..]).unwrap().is_none());
    }
}
