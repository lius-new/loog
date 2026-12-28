//! What extensions and commands have to tell the person.

use crate::domain::action::ActionRef;
use crate::domain::notification_center::{Raise, Severity};
use crate::features::localization::tr;
use crate::features::output::ChannelId;

pub(crate) type Handler = std::sync::Arc<dyn Fn() + Send + Sync>;

/// What extensions and services hand the window's notification center.
#[derive(Clone)]
pub(crate) enum Notice {
    Raise {
        raise: Raise,
        /// Labels and code of actions that run in the application.
        handlers: Vec<(String, Handler)>,
        dismissed: Option<Handler>,
    },
    Withdraw { owner: String, key: String },
    /// Everything an owner raised.
    Clear(String),
}

/// A failure already written to `channel`: the first line is the summary, the
/// whole text the details, and `Show in Output` the one action.
pub(crate) fn failure(
    source: &str,
    channel: &ChannelId,
    title: impl Into<String>,
    text: &str,
) -> Raise {
    // Titles are fixed sentences; one without a translation shows as written.
    let title = crate::features::localization::tr_dynamic(&title.into()).to_string();
    let shown = ActionRef::new("output::Show", tr("Show in Output"))
        .with_args(channel.0.as_bytes().to_vec());
    Raise::new("app", source, Severity::Error, title)
        .summary(text.lines().next().unwrap_or_default())
        .details(text.to_owned())
        .action(shown.default_action())
}

/// [`failure`], after writing the text to the Output channel `source`.
pub(crate) fn reported(source: &str, label: &str, title: &str, text: String) -> Raise {
    let text = crate::features::output::source_error(source, label, text);
    failure(label, &ChannelId::new(format!("app:{source}")), title, &text)
}
