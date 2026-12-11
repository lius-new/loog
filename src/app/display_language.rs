//! Choosing the display language and offering a newly installed one.
//!
//! Language names, tags and catalogs all come from packages; nothing here knows one.

use crate::app::context::AppContext;
use crate::app::notifications::Handler;
use crate::app::state::AppState;
use crate::domain::notification_center::{Raise, Severity};
use crate::features::localization::{self, tr, tr_with};
use std::sync::Arc;

/// Shows `tag` (or the application's own text for `None`) and remembers the choice in
/// the user settings.
pub fn set(app: &mut AppState, tag: Option<String>) {
    localization::select(tag.as_deref());
    app.preferences.values_mut().ui_language = tag;
}

/// Raises one notification for each language that just appeared, unless it is the one
/// already in use. Choosing "Switch" applies it; dismissing it leaves things as they are.
pub fn offer_new(app: &mut AppState, context: &AppContext) {
    for (tag, label) in localization::take_new() {
        let current = app.preferences.values().ui_language.as_deref();
        if current.is_some_and(|current| current.eq_ignore_ascii_case(&tag)) {
            continue;
        }
        let apply: Handler = {
            let (context, tag) = (context.clone(), tag.clone());
            Arc::new(move || {
                let tag = tag.clone();
                context.update(move |app| set(app, Some(tag)));
            })
        };
        // The wording is the application's own: the language's name comes from its package.
        app.notify_with(
            Raise::new(
                "app",
                tr("Display language"),
                Severity::Info,
                tr_with(
                    "{language} is available as a display language",
                    &[("language", &label)],
                ),
            )
            .key(format!("display-language:{tag}"))
            .summary(tr("Switch the interface to this language now?")),
            vec![(tr("Switch").to_owned(), apply)],
        );
    }
}
