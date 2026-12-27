//! What extensions and commands have to tell the person.

use crate::domain::notification_center::{Raise, Severity};
use crate::features::output::ChannelId;

pub(crate) type Handler = std::sync::Arc<dyn Fn() + Send + Sync>;

/// A failure an extension reported.
pub(crate) fn failure(
    source: &str,
    _channel: &ChannelId,
    title: impl Into<String>,
    text: &str,
) -> Raise {
    Raise::new("app", source, Severity::Error, title.into()).details(text.to_owned())
}
