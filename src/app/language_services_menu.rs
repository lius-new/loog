//! How the state of an extension's service is named.

use crate::features::language_services_menu::State;

/// The longest reason for a failure the panel shows.
const NOTE_CHARS: usize = 48;

pub(crate) fn state_of(state: crate::features::extensions::lifecycle::State) -> State {
    use crate::features::extensions::lifecycle::State as Lifecycle;
    match state {
        Lifecycle::Discovered | Lifecycle::Validated | Lifecycle::Dormant => State::Idle,
        Lifecycle::Activating | Lifecycle::Stopping => State::Starting,
        Lifecycle::Active => State::Ready,
        Lifecycle::Stopped => State::Stopped,
        Lifecycle::Failed => State::Failed,
    }
}

/// How an extension says its service is doing.
pub(crate) fn report_state(state: loog_extension_host::ServiceState) -> State {
    use loog_extension_host::ServiceState as Reported;
    match state {
        Reported::Stopped => State::Stopped,
        Reported::Starting => State::Starting,
        Reported::Ready => State::Ready,
        Reported::Working => State::Working,
        Reported::Error => State::Failed,
    }
}

/// The first line of a failure, cut short.
pub(crate) fn short(error: &str) -> String {
    let line = error.lines().next().unwrap_or_default().trim();
    if line.chars().count() > NOTE_CHARS {
        let mut cut: String = line.chars().take(NOTE_CHARS - 1).collect();
        cut.push('…');
        cut
    } else {
        line.to_owned()
    }
}
