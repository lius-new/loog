//! Where the extension code marks its work for timing. Nothing is collected
//! in this build.

pub(crate) fn enabled() -> bool {
    false
}

pub(crate) fn stage<R>(_name: &'static str, work: impl FnOnce() -> R) -> R {
    work()
}

pub(crate) fn stage_named<R>(_name: impl AsRef<str>, work: impl FnOnce() -> R) -> R {
    work()
}

pub(crate) fn record(_name: impl AsRef<str>, _elapsed: std::time::Duration) {}

pub(crate) fn variant_of<T>(_value: &T) -> &'static str {
    ""
}
