//! Opt-in application timings for the native benchmark's frame samples.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static ENABLED: AtomicBool = AtomicBool::new(false);
thread_local! {
    static STAGES: RefCell<BTreeMap<&'static str, f64>> = const { RefCell::new(BTreeMap::new()) };
}

pub(super) fn start() {
    ENABLED.store(true, Ordering::Relaxed);
}

pub(super) fn take() -> BTreeMap<&'static str, f64> {
    STAGES.with(|stages| std::mem::take(&mut *stages.borrow_mut()))
}

pub(crate) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub(crate) fn record(name: &'static str, elapsed: Duration) {
    let ms = elapsed.as_secs_f64() * 1000.0;
    STAGES.with(|stages| *stages.borrow_mut().entry(name).or_default() += ms);
}

pub(crate) struct Scope {
    name: &'static str,
    start: Instant,
}

pub(crate) fn scope(name: &'static str) -> Option<Scope> {
    enabled().then(|| Scope {
        name,
        start: Instant::now(),
    })
}

impl Drop for Scope {
    fn drop(&mut self) {
        record(self.name, self.start.elapsed());
    }
}
