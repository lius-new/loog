//! Scripted editor input and timing at the native backend's present boundary.
mod actions;
mod environment;
pub(crate) mod timing;

use environment::Environment;

use super::context::AppContext;
use lgui::ApplicationHandle;
use lgui::application::ApplicationContext;
use lgui::core::{HostTree, InputEvent, UiRect};
use lgui::diagnostics::{DiagnosticPresentMode, DiagnosticsSink, FrameSample};
use lgui::window::WindowManager;
use serde::Serialize;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const WINDOW_ID: &str = "loog";
const PERIOD: Duration = Duration::from_nanos(16_666_667);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(8);
const RUN_TIMEOUT: Duration = Duration::from_secs(360);

pub(crate) fn create_profile() -> std::io::Result<PathBuf> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let root =
        std::env::temp_dir().join(format!("loog-editor-bench-{}-{nonce}", std::process::id()));
    std::fs::create_dir(&root)?;
    Ok(root)
}

#[derive(Clone)]
pub(crate) struct Bench(Arc<Run>);

struct Run {
    fixture: PathBuf,
    /// What is measured; its extensions are installed once the profile exists.
    environment: Mutex<Environment>,
    output: PathBuf,
    rounds: usize,
    app: OnceLock<AppContext>,
    outcome: OnceLock<Result<(), String>>,
    shared: Mutex<Shared>,
    frame: Condvar,
}

#[derive(Default)]
struct Shared {
    pending: Option<Pending>,
    result: Option<Presented>,
    frames: Vec<Frame>,
    geometry: Option<Geometry>,
}

struct Pending {
    before: EditorState,
    scenario: &'static str,
    action: &'static str,
    round: usize,
    sent_at: Instant,
    dispatched_at: Instant,
}

struct Presented {
    sample: FrameSample,
    stages_ms: BTreeMap<&'static str, f64>,
}

struct Geometry {
    id: String,
    rect: Option<UiRect>,
}

#[derive(Clone, Copy)]
struct EditorState {
    version: u64,
    cursor: usize,
    selection: bool,
    scroll: (f32, f32),
}

impl EditorState {
    fn read(app: &AppContext) -> Option<Self> {
        // Read under the model lock without cloning the workspace or invalidating it.
        let mut state = None;
        app.model().try_update(|app| {
            if let Some(editor) = app.workspace.active_editor() {
                state = Some(Self {
                    version: editor.version(),
                    cursor: editor.cursor(),
                    selection: editor.selection().is_some(),
                    scroll: app.workspace.active_scroll(),
                });
            }
            false
        });
        state
    }

    fn changed(self, before: Self, scenario: &str) -> bool {
        if scenario.contains("edit") {
            self.version != before.version
        } else if scenario.contains("scroll") || scenario.contains("drag") {
            self.scroll != before.scroll
        } else {
            (self.cursor, self.selection) != (before.cursor, before.selection)
        }
    }
}

impl Bench {
    pub(crate) fn from_env() -> Result<Option<Self>, Box<dyn std::error::Error>> {
        let file = std::env::var_os("LOOG_EDITOR_BENCH_FILE").map(PathBuf::from);
        let environment = std::env::var_os("LOOG_EDITOR_BENCH_ENV").map(PathBuf::from);
        let output = std::env::var_os("LOOG_EDITOR_BENCH_OUT").map(PathBuf::from);
        let Some(output) = output else {
            return if file.is_none() && environment.is_none() {
                Ok(None)
            } else {
                Err("set LOOG_EDITOR_BENCH_OUT with LOOG_EDITOR_BENCH_ENV or LOOG_EDITOR_BENCH_FILE"
                    .into())
            };
        };
        // An environment file says what to measure. A bare Go file is the shorthand
        // for the built-in fallback with no extension installed.
        let environment = match (environment, file) {
            (Some(_), Some(_)) => {
                return Err("set LOOG_EDITOR_BENCH_ENV or LOOG_EDITOR_BENCH_FILE, not both".into());
            }
            (Some(path), None) => Environment::from_file(&path)?,
            (None, Some(file)) => Environment::fallback_go(file)?,
            (None, None) => {
                return Err("set LOOG_EDITOR_BENCH_ENV or LOOG_EDITOR_BENCH_FILE".into());
            }
        };
        let fixture = environment.fixture.clone();
        if output
            .canonicalize()
            .ok()
            .is_some_and(|out| fixture.canonicalize().ok() == Some(out))
        {
            return Err("the editor benchmark cannot write over its fixture".into());
        }
        let rounds = std::env::var("LOOG_EDITOR_BENCH_ROUNDS")
            .ok()
            .map(|value| value.parse::<usize>())
            .transpose()?
            .unwrap_or(3);
        if rounds == 0 {
            return Err("LOOG_EDITOR_BENCH_ROUNDS must be positive".into());
        }
        Ok(Some(Self(Arc::new(Run {
            fixture,
            environment: Mutex::new(environment),
            output,
            rounds,
            app: OnceLock::new(),
            outcome: OnceLock::new(),
            shared: Mutex::new(Shared::default()),
            frame: Condvar::new(),
        }))))
    }

    pub(crate) fn fixture(&self) -> &Path {
        &self.0.fixture
    }

    /// Installs the environment's extensions into the isolated `profile`.
    pub(crate) fn prepare_profile(&self, profile: &Path) -> Result<(), String> {
        self.0.environment.lock().unwrap().install(profile)
    }

    fn environment(&self) -> Environment {
        self.0.environment.lock().unwrap().clone()
    }

    pub(crate) fn outcome(&self) -> Result<(), String> {
        self.0
            .outcome
            .get()
            .cloned()
            .unwrap_or_else(|| Err("editor benchmark closed before finishing".into()))
    }

    pub(crate) fn start(&self, app: AppContext, application: ApplicationContext) {
        if self.0.app.set(app.clone()).is_err() {
            return;
        }
        timing::start();
        let handle = application.resource::<ApplicationHandle>();
        let windows = application.windows();
        let driver = Driver {
            bench: self.clone(),
            app,
            handle: (*handle).clone(),
            windows: windows.clone(),
            start: Instant::now(),
            round: Cell::new(0),
            next_input: Cell::new(None),
        };
        let spawned = thread::Builder::new()
            .name("loog-editor-bench".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    for round in 1..=driver.bench.0.rounds {
                        driver.round.set(round);
                        driver.next_input.set(None);
                        actions::run(&driver)?;
                    }
                    Ok::<(), String>(())
                }))
                .unwrap_or_else(|_| Err("editor benchmark actions panicked".to_owned()));
                let shared = driver
                    .bench
                    .0
                    .shared
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let report = Report {
                    fixture: driver.fixture(),
                    environment: &driver.bench.environment(),
                    target_hz: 60,
                    rounds: driver.bench.0.rounds,
                    error: result.as_ref().err().map(String::as_str),
                    scenarios: summarize(&shared.frames),
                    frames: &shared.frames,
                };
                let output = &driver.bench.0.output;
                let written = std::fs::File::create(output)
                    .and_then(|file| {
                        let mut writer = BufWriter::new(file);
                        serde_json::to_writer_pretty(&mut writer, &report)?;
                        writer.flush()
                    })
                    .map_err(|error| {
                        format!(
                            "cannot write editor benchmark report to {}: {error}",
                            output.display()
                        )
                    });
                if written.is_ok() {
                    println!("Editor benchmark report: {}", output.display());
                }
                let _ = driver.bench.0.outcome.set(written.and(result));
                drop(shared);
                driver.windows.exit();
            });
        if let Err(error) = spawned {
            let _ = self
                .0
                .outcome
                .set(Err(format!("cannot start editor benchmark: {error}")));
            windows.exit();
        }
    }
}

impl DiagnosticsSink for Bench {
    fn record(&self, sample: FrameSample, tree: &HostTree, _viewport: UiRect) {
        let stages_ms = timing::take();
        if sample.mode == DiagnosticPresentMode::Skipped {
            return;
        }
        let mut shared = self.0.shared.lock().unwrap();
        if let Some(geometry) = shared.geometry.as_mut() {
            geometry.rect = tree
                .nodes()
                .iter()
                .find(|node| node.public_id.as_deref() == Some(geometry.id.as_str()))
                .and_then(|node| tree.hit_for_id(&node.id))
                .map(|hit| hit.rect);
        }
        if let Some(request) = shared.pending.as_ref()
            && sample.recorded_at >= request.dispatched_at
            && self
                .0
                .app
                .get()
                .and_then(EditorState::read)
                .is_some_and(|editor| editor.changed(request.before, request.scenario))
            && shared.result.is_none()
        {
            shared.result = Some(Presented { sample, stages_ms });
        }
        self.0.frame.notify_all();
    }
}

pub(super) struct Driver {
    bench: Bench,
    pub(super) app: AppContext,
    handle: ApplicationHandle,
    windows: WindowManager,
    start: Instant,
    round: Cell<usize>,
    next_input: Cell<Option<(&'static str, Instant)>>,
}

impl Driver {
    pub(super) fn fixture(&self) -> &Path {
        self.bench.fixture()
    }

    pub(super) fn ui<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.handle.post(move || {
            let _ = tx.send(work());
        });
        let result = rx
            .recv_timeout(RESPONSE_TIMEOUT)
            .map_err(|error| error.to_string())?;
        self.handle.request_frame();
        Ok(result)
    }

    pub(super) fn send(&self, input: InputEvent) -> Result<(), String> {
        self.windows
            .send_input(WINDOW_ID, input)
            .then_some(())
            .ok_or_else(|| "the benchmark window stopped accepting input".to_owned())
    }

    pub(super) fn rect(&self, id: &str) -> Result<UiRect, String> {
        let run = &self.bench.0;
        run.shared.lock().unwrap().geometry = Some(Geometry {
            id: id.to_owned(),
            rect: None,
        });
        self.handle.request_frame();
        let guard = run.shared.lock().unwrap();
        let (mut shared, _) = run
            .frame
            .wait_timeout_while(guard, RESPONSE_TIMEOUT, |shared| {
                shared
                    .geometry
                    .as_ref()
                    .is_none_or(|geometry| geometry.rect.is_none())
            })
            .unwrap();
        shared
            .geometry
            .take()
            .and_then(|geometry| geometry.rect)
            .ok_or_else(|| format!("no presented bounds for {id}"))
    }

    pub(super) fn step(
        &self,
        scenario: &'static str,
        action: &'static str,
        input: InputEvent,
    ) -> Result<(), String> {
        self.step_dispatch(scenario, action, move |_, windows| {
            windows.send_input(WINDOW_ID, input)
        })
    }

    pub(super) fn step_dispatch(
        &self,
        scenario: &'static str,
        action: &'static str,
        dispatch: impl FnOnce(&AppContext, &WindowManager) -> bool + Send + 'static,
    ) -> Result<(), String> {
        if self.start.elapsed() > RUN_TIMEOUT {
            return Err("editor benchmark exceeded its six-minute limit".to_owned());
        }
        if let Some((previous, due)) = self.next_input.get()
            && previous == scenario
        {
            thread::sleep(due.saturating_duration_since(Instant::now()));
        }
        let sent_at = Instant::now();
        self.next_input.set(Some((scenario, sent_at + PERIOD)));
        let run = self.bench.0.clone();
        let app = self.app.clone();
        let windows = self.windows.clone();
        let round = self.round.get();
        let (queued, wait_for_dispatch) = mpsc::sync_channel(1);
        self.handle.post(move || {
            let Some(before) = EditorState::read(&app) else {
                let _ = queued.send(false);
                return;
            };
            run.shared.lock().unwrap().pending = Some(Pending {
                before,
                scenario,
                action,
                round,
                sent_at,
                dispatched_at: Instant::now(),
            });
            let _ = queued.send(dispatch(&app, &windows));
        });
        if !wait_for_dispatch
            .recv_timeout(RESPONSE_TIMEOUT)
            .unwrap_or(false)
        {
            return Err(format!(
                "could not dispatch {scenario}/{action} to the editor"
            ));
        }

        let run = &self.bench.0;
        let guard = run.shared.lock().unwrap();
        let (mut shared, _) = run
            .frame
            .wait_timeout_while(guard, RESPONSE_TIMEOUT, |shared| shared.result.is_none())
            .unwrap();
        let pending = shared.pending.take();
        let presented = shared.result.take();
        let (Some(pending), Some(presented)) = (pending, presented) else {
            return Err(format!(
                "no changed editor frame was presented for {scenario}/{action}"
            ));
        };
        let previous = shared
            .frames
            .last()
            .filter(|frame| frame.scenario == scenario && frame.round == round);
        let frame = Frame::new(self.start, pending, presented, previous);
        shared.frames.push(frame);
        Ok(())
    }
}

#[derive(Serialize)]
struct Frame {
    round: usize,
    scenario: &'static str,
    action: &'static str,
    native_frame: u64,
    backend: &'static str,
    present_at_ms: f64,
    frame_interval_ms: Option<f64>,
    input_to_present_ms: f64,
    ui_queue_ms: f64,
    frame_build_ms: f32,
    draw_present_ms: f32,
    native_frame_work_ms: f32,
    /// How much the frame build had to work through.
    build: BuildPhases,
    draw_commands_ms: f32,
    present_ms: f32,
    dirty_area_ratio: f32,
    stages_ms: BTreeMap<&'static str, f64>,
}

/// How much the frame build had to work through, as lgui counted it.
#[derive(Serialize)]
struct BuildPhases {
    nodes: usize,
    scene_compiled_nodes: usize,
    host_mutations: usize,
}

impl BuildPhases {
    fn of(render: &lgui::diagnostics::FrameRenderMetrics) -> Self {
        Self {
            nodes: render.node_count,
            scene_compiled_nodes: render.scene_compiled_nodes,
            host_mutations: render.host_mutations,
        }
    }
}

impl Frame {
    fn new(start: Instant, pending: Pending, observed: Presented, previous: Option<&Self>) -> Self {
        let sample = observed.sample;
        let present_at_ms = ms(sample.recorded_at - start);
        Self {
            round: pending.round,
            scenario: pending.scenario,
            action: pending.action,
            native_frame: sample.frame_index,
            backend: sample.backend,
            present_at_ms,
            frame_interval_ms: previous.map(|frame| present_at_ms - frame.present_at_ms),
            input_to_present_ms: ms(sample.recorded_at - pending.sent_at),
            ui_queue_ms: ms(pending.dispatched_at - pending.sent_at),
            frame_build_ms: sample.frame_build_ms,
            draw_present_ms: sample.draw_present_ms,
            native_frame_work_ms: sample.total_ms,
            build: BuildPhases::of(&sample.render),
            draw_commands_ms: sample.present.draw_commands_ms,
            present_ms: sample.present.present_ms,
            dirty_area_ratio: sample.dirty_area_ratio,
            stages_ms: observed.stages_ms,
        }
    }
}

fn ms(value: Duration) -> f64 {
    value.as_secs_f64() * 1_000.0
}

#[derive(Serialize)]
struct Report<'a> {
    fixture: &'a Path,
    /// What the run measured against, so two reports can be told apart.
    environment: &'a Environment,
    target_hz: usize,
    rounds: usize,
    error: Option<&'a str>,
    scenarios: BTreeMap<&'static str, Scenario>,
    frames: &'a [Frame],
}

#[derive(Serialize)]
struct Scenario {
    presented_frames: usize,
    effective_fps: Option<f64>,
    intervals_over_33_ms: usize,
    frame_interval_ms: Option<Distribution>,
    input_to_present_ms: Option<Distribution>,
    ui_queue_ms: Option<Distribution>,
    frame_build_ms: Option<Distribution>,
    draw_present_ms: Option<Distribution>,
    stages_ms: BTreeMap<&'static str, Distribution>,
}

#[derive(Serialize)]
struct Distribution {
    samples: usize,
    p50: f64,
    p95: f64,
    p99: f64,
}

fn summarize(frames: &[Frame]) -> BTreeMap<&'static str, Scenario> {
    let mut grouped = BTreeMap::<_, Vec<_>>::new();
    for frame in frames {
        grouped.entry(frame.scenario).or_default().push(frame);
    }
    grouped
        .into_iter()
        .map(|(name, frames)| {
            let intervals = frames
                .iter()
                .filter_map(|frame| frame.frame_interval_ms)
                .collect::<Vec<_>>();
            let elapsed_ms = intervals.iter().sum::<f64>();
            let mut stages = BTreeMap::<_, Vec<_>>::new();
            for frame in &frames {
                for (&name, &ms) in &frame.stages_ms {
                    stages.entry(name).or_default().push(ms);
                }
            }
            (
                name,
                Scenario {
                    presented_frames: frames.len(),
                    effective_fps: (elapsed_ms > 0.0)
                        .then(|| intervals.len() as f64 * 1_000.0 / elapsed_ms),
                    intervals_over_33_ms: intervals.iter().filter(|&&ms| ms > 33.0).count(),
                    frame_interval_ms: distribution(intervals.into_iter()),
                    input_to_present_ms: distribution(
                        frames.iter().map(|frame| frame.input_to_present_ms),
                    ),
                    ui_queue_ms: distribution(frames.iter().map(|frame| frame.ui_queue_ms)),
                    frame_build_ms: distribution(
                        frames.iter().map(|frame| f64::from(frame.frame_build_ms)),
                    ),
                    draw_present_ms: distribution(
                        frames.iter().map(|frame| f64::from(frame.draw_present_ms)),
                    ),
                    stages_ms: stages
                        .into_iter()
                        .filter_map(|(name, times)| {
                            distribution(times.into_iter()).map(|summary| (name, summary))
                        })
                        .collect(),
                },
            )
        })
        .collect()
}

fn distribution(values: impl Iterator<Item = f64>) -> Option<Distribution> {
    let mut values = values.collect::<Vec<_>>();
    if values.is_empty() {
        return None;
    }
    values.sort_unstable_by(f64::total_cmp);
    let point =
        |percent: usize| values[((values.len() * percent).div_ceil(100) - 1).min(values.len() - 1)];
    Some(Distribution {
        samples: values.len(),
        p50: point(50),
        p95: point(95),
        p99: point(99),
    })
}
