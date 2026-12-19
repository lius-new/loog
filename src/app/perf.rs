//! Opt-in timing of what the application thread does for one update.
//!
//! Set `LOOG_PERF_LOG=1` (or a threshold in milliseconds, such as `LOOG_PERF_LOG=4`)
//! to have every update that took at least the threshold reported on the standard
//! error output and in the Output panel, with the stages it spent its time in. The
//! stages are nested in the order they finish, so a stage that contains others
//! appears after them. Nothing is measured or recorded unless it is on.
use std::borrow::Cow;
use std::cell::RefCell;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Not decided yet.
const UNSET: u64 = u64::MAX;
/// Off.
const OFF: u64 = u64::MAX - 1;
/// The default threshold when the variable is just switched on.
const DEFAULT_MS: u64 = 8;

/// `OFF`, `UNSET`, or the threshold in microseconds.
static THRESHOLD_US: AtomicU64 = AtomicU64::new(UNSET);

/// The stages being run on the application thread right now, outermost first.
static ACTIVE: std::sync::Mutex<Vec<Cow<'static, str>>> = std::sync::Mutex::new(Vec::new());

thread_local! {
    static STAGES: RefCell<Vec<(Cow<'static, str>, Duration)>> = const { RefCell::new(Vec::new()) };
}

fn threshold() -> Option<Duration> {
    let mut value = THRESHOLD_US.load(Ordering::Relaxed);
    if value == UNSET {
        value = match std::env::var("LOOG_PERF_LOG") {
            Ok(text) if !text.is_empty() && text != "0" => {
                let ms = text.parse::<u64>().ok().filter(|ms| *ms > 1);
                ms.unwrap_or(DEFAULT_MS) * 1000
            }
            _ => OFF,
        };
        THRESHOLD_US.store(value, Ordering::Relaxed);
    }
    (value != OFF).then(|| Duration::from_micros(value))
}

/// Whether timing is on.
pub(crate) fn enabled() -> bool {
    threshold().is_some()
}

/// Switches timing on for tests, reporting updates that took `threshold` or longer.
#[cfg(test)]
pub(crate) fn enable(threshold: Duration) {
    THRESHOLD_US.store(threshold.as_micros() as u64, Ordering::Relaxed);
}

/// Runs `work` and, when timing is on, records how long it took under `name`.
pub(crate) fn stage<T>(name: &'static str, work: impl FnOnce() -> T) -> T {
    #[cfg(feature = "editor-bench")]
    let _benchmark = matches!(
        name,
        "view.syntax-query"
            | "view.snapshot"
            | "shell.render_app"
            | "change"
            | "state.get"
            | "snapshot.document"
            | "snapshot.folds"
            | "snapshot.sticky"
            | "sticky.metrics"
            | "snapshot.search"
            | "snapshot.marks"
            | "code.row"
            | "code.decor"
            | "code.spans"
            | "code.shape"
    )
    .then(|| super::editor_bench::timing::scope(name));
    stage_named(Cow::Borrowed(name), work)
}

/// Like [`stage`], for a name worked out while timing is on.
pub(crate) fn stage_named<T>(name: Cow<'static, str>, work: impl FnOnce() -> T) -> T {
    if !enabled() {
        return work();
    }
    ACTIVE.lock().unwrap().push(name.clone());
    let started = Instant::now();
    let out = work();
    ACTIVE.lock().unwrap().pop();
    record(name, started.elapsed());
    out
}

/// How long the application thread may go without running a posted task before it is
/// reported as blocked.
const BLOCKED_MS: u64 = 100;

/// Starts a thread that posts a task to the application thread every few
/// milliseconds and reports when one waits longer than `BLOCKED_MS` to run, with the
/// stages that were running at the time. It sees only what is inside `stage`:
/// a block outside every stage is reported as such, which says the time is spent in
/// code that is not timed (drawing, layout, a wait on something else). Does nothing
/// unless timing is on.
pub(crate) fn watch_for_blocking(application: lgui::ApplicationHandle) {
    if !enabled() {
        return;
    }
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let beat = std::sync::Arc::new(AtomicU64::new(now_ms()));
        // The application thread is the one that runs posted tasks: it tells the
        // watchdog who it is, so its stack can be read while it is blocked.
        #[cfg(windows)]
        let target: std::sync::Arc<std::sync::OnceLock<super::perf_stack::Target>> =
            Default::default();
        #[cfg(windows)]
        {
            let target = target.clone();
            application.post(move || {
                if let Some(me) = super::perf_stack::Target::current() {
                    let _ = target.set(me);
                }
            });
        }
        let _ = std::thread::Builder::new()
            .name("loog-perf-watchdog".into())
            .spawn(move || {
                #[cfg(windows)]
                super::perf_stack::warm_up();
                let mut reported = false;
                let mut worst = (0u64, String::new());
                #[cfg(windows)]
                let mut sampled_at = 0u64;
                loop {
                    std::thread::sleep(Duration::from_millis(20));
                    let sent = beat.clone();
                    application.post(move || sent.store(now_ms(), Ordering::Relaxed));
                    std::thread::sleep(Duration::from_millis(5));
                    let waited = now_ms().saturating_sub(beat.load(Ordering::Relaxed));
                    if waited >= BLOCKED_MS {
                        let stages = ACTIVE.lock().unwrap().join(" > ");
                        let stages = if stages.is_empty() {
                            "outside every timed stage".to_owned()
                        } else {
                            stages
                        };
                        if !reported {
                            reported = true;
                            let line = format!(
                                "[perf] UI thread has not run for {waited}ms, now in: {stages}"
                            );
                            eprintln!("{line}");
                            crate::features::output::app_log(
                                crate::features::output::Level::Info,
                                &line,
                            );
                        }
                        #[cfg(windows)]
                        if now_ms().saturating_sub(sampled_at) >= 90
                            && let Some(target) = target.get()
                        {
                            sampled_at = now_ms();
                            let frames = target.stack(40);
                            let line = format!(
                                "[perf]   after {waited}ms the application thread is in: {}",
                                frames
                                    .iter()
                                    .take(16)
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join(" < ")
                            );
                            eprintln!("{line}");
                            crate::features::output::app_log(
                                crate::features::output::Level::Info,
                                &line,
                            );
                        }
                        if waited > worst.0 {
                            worst = (waited, stages);
                        }
                    } else if reported {
                        reported = false;
                        let line = format!(
                            "[perf] UI thread ran again after about {}ms, last seen in: {}",
                            worst.0, worst.1
                        );
                        eprintln!("{line}");
                        crate::features::output::app_log(
                            crate::features::output::Level::Info,
                            &line,
                        );
                        worst = (0, String::new());
                    }
                }
            });
    });
}

fn now_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Records a stage that was timed elsewhere.
pub(crate) fn record(name: Cow<'static, str>, spent: Duration) {
    STAGES.with(|stages| stages.borrow_mut().push((name, spent)));
}

/// The name of a value's variant: what its `Debug` output starts with, read without
/// formatting the rest of it. Only meant for use while timing is on.
pub(crate) fn variant_of(value: &impl std::fmt::Debug) -> Cow<'static, str> {
    struct Head(String);
    impl std::fmt::Write for Head {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            for ch in text.chars() {
                if !(ch.is_alphanumeric() || ch == '_') {
                    return Err(std::fmt::Error);
                }
                self.0.push(ch);
            }
            Ok(())
        }
    }
    let mut head = Head(String::new());
    let _ = write!(head, "{value:?}");
    Cow::Owned(head.0)
}

/// Ends one update: reports it when it took long enough, and starts the next one
/// from nothing. Returns the stages that were recorded, for tests.
pub(crate) fn finish(label: &str, total: Duration) -> Vec<(Cow<'static, str>, Duration)> {
    let Some(limit) = threshold() else {
        return Vec::new();
    };
    let stages = STAGES.with(|stages| std::mem::take(&mut *stages.borrow_mut()));
    if total >= limit {
        let line = format!("[perf] {label} {}", describe(total, &stages));
        eprintln!("{line}");
        crate::features::output::app_log(crate::features::output::Level::Info, &line);
    }
    stages
}

/// `total` and the stages that were at least a tenth of it, longest first.
pub(crate) fn describe(total: Duration, stages: &[(Cow<'static, str>, Duration)]) -> String {
    // A stage that ran many times (a read of the state) is shown once, as its sum.
    let mut sums: Vec<(&str, Duration, usize)> = Vec::new();
    for (name, spent) in stages {
        match sums.iter_mut().find(|(known, ..)| *known == name.as_ref()) {
            Some((_, sum, count)) => {
                *sum += *spent;
                *count += 1;
            }
            None => sums.push((name, *spent, 1)),
        }
    }
    let mut shown: Vec<_> = sums
        .into_iter()
        .filter(|(_, spent, _)| *spent * 10 >= total)
        .collect();
    shown.sort_by_key(|(_, spent, _)| std::cmp::Reverse(*spent));
    let mut text = format!("{:.1}ms", total.as_secs_f64() * 1000.0);
    for (name, spent, count) in shown {
        let times = if count > 1 {
            format!(" x{count}")
        } else {
            String::new()
        };
        text.push_str(&format!(
            " | {name}{times} {:.1}",
            spent.as_secs_f64() * 1000.0
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_are_recorded_only_while_timing_is_on_and_described_longest_first() {
        enable(Duration::from_secs(3600));
        let value = stage("slow", || {
            std::thread::sleep(Duration::from_millis(3));
            7
        });
        stage("quick", || ());
        assert_eq!(value, 7);
        let stages = finish("update", Duration::from_millis(1));
        let names: Vec<_> = stages.iter().map(|(name, _)| name.as_ref()).collect();
        assert_eq!(names, ["slow", "quick"]);
        let text = describe(
            Duration::from_millis(10),
            &[
                (Cow::Borrowed("a"), Duration::from_millis(2)),
                (Cow::Borrowed("b"), Duration::from_millis(9)),
                (Cow::Borrowed("c"), Duration::from_micros(10)),
            ],
        );
        assert_eq!(text, "10.0ms | b 9.0 | a 2.0");
        assert_eq!(variant_of(&Some(3)), "Some");
        assert_eq!(variant_of(&"text"), "");
        assert!(
            finish("again", Duration::ZERO).is_empty(),
            "the stages are taken"
        );
    }
}
