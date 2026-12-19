//! Offering to install a highlight extension for a file that was just opened and whose
//! language has no syntax.
//!
//! Which extension recognizes the file comes from the registry's index; nothing here
//! knows one.

use crate::app::context::AppContext;
use crate::app::notifications::Handler;
use crate::app::state::AppState;
use crate::domain::notification_center::{Raise, Severity};
use crate::features::highlight_menu::Candidate;
use crate::features::highlight_offer::extension_for;
use crate::features::localization::{tr, tr_with};
use std::sync::Arc;

/// Looks at the file now showing and, when the registry has an extension for its
/// type, raises one notification offering to install it. Each extension is offered
/// at most once per session, whatever the answer.
pub(crate) fn check(context: &AppContext) {
    let handle = context.clone();
    context.update(move |app| {
        let Some((file, has_grammar)) = active_file(app) else {
            return;
        };
        if has_grammar {
            return;
        }
        let Some(candidates) = handle
            .services()
            .and_then(|runtime| runtime.extensions())
            .and_then(|host| host.language_candidates())
        else {
            return;
        };
        let installer = handle.clone();
        offer(app, &file, has_grammar, &candidates, move |extension| {
            let (context, extension) = (installer.clone(), extension.to_owned());
            Arc::new(move || {
                if let Some(host) = context.services().and_then(|runtime| runtime.extensions()) {
                    host.install(&context, &extension);
                }
            })
        });
    });
}

/// The name of the text file in the active view and whether its language has syntax.
fn active_file(app: &AppState) -> Option<(String, bool)> {
    let view = app.workspace.active()?;
    let id = app.workspace.view_document(view)?;
    let document = app.workspace.documents.get(&id)?;
    document
        .is_text()
        .then(|| (document.meta.name.clone(), document.meta.lang.grammar().is_some()))
}

/// Raises the offer for `file` when `candidates` have an extension for it. `installer`
/// makes the action that installs the extension it is given.
fn offer(
    app: &mut AppState,
    file: &str,
    has_grammar: bool,
    candidates: &[Candidate],
    installer: impl FnOnce(&str) -> Handler,
) -> Option<u64> {
    let found = extension_for(file, has_grammar, candidates, &app.editor.highlight_offers)?;
    // The candidate's name is already the short one ("Rust"), not "Rust Language".
    let (extension, name) = (found.extension.clone(), found.name.clone());
    app.editor.highlight_offers.insert(extension.clone());
    let install = installer(&extension);
    // The wording is the application's own: the extension's name comes from the registry.
    Some(
        app.notify_with(
            Raise::new(
                "app",
                tr("Syntax highlighting"),
                Severity::Info,
                tr_with(
                    "An extension adds syntax highlighting for {file}: {extension}",
                    &[("file", file), ("extension", &name)],
                ),
            )
            .key(format!("highlight-offer:{extension}"))
            .summary(tr("Install it now?")),
            vec![(tr("Install").to_owned(), install)],
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(extension: &str, types: &[&str]) -> Candidate {
        Candidate {
            extension: extension.to_owned(),
            name: "Demo".to_owned(),
            languages: vec!["demo".to_owned()],
            file_types: types.iter().map(|t| (*t).to_owned()).collect(),
            installed: false,
            installable: true,
            installing: false,
        }
    }

    fn nothing(_: &str) -> Handler {
        Arc::new(|| {})
    }

    #[test]
    fn a_file_without_syntax_is_offered_its_extension_once() {
        let mut app = AppState::new();
        let candidates = [candidate("x.demo", &["dmo"])];
        let first = offer(&mut app, "a.dmo", false, &candidates, nothing).expect("an offer");
        let shown = app.chrome.notifications.get(first).unwrap();
        assert!(shown.title.contains("a.dmo") && shown.title.contains("Demo"));
        assert_eq!(shown.key.as_deref(), Some("highlight-offer:x.demo"));
        assert_eq!(shown.actions[0].label, "Install");
        // Another file of the same type does not raise it again.
        assert!(offer(&mut app, "b.dmo", false, &candidates, nothing).is_none());
        assert_eq!(app.chrome.notifications.all().len(), 1);
    }

    #[test]
    fn nothing_is_offered_for_a_file_that_already_has_syntax_or_no_extension() {
        let mut app = AppState::new();
        let candidates = [candidate("x.demo", &["dmo"])];
        assert!(offer(&mut app, "a.dmo", true, &candidates, nothing).is_none());
        assert!(offer(&mut app, "a.txt", false, &candidates, nothing).is_none());
        assert!(app.chrome.notifications.all().is_empty());
    }
}
