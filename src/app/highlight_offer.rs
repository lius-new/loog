//! Offering to install a highlight extension for a file that was just opened and whose
//! language has no syntax.
//!
//! Which extension recognizes the file comes from the registry's index; nothing here
//! knows one.

use crate::app::context::AppContext;
use crate::app::notifications::Handler;
use crate::app::state::AppState;
use crate::domain::language::Registry;
use crate::domain::notification_center::{Raise, Severity};
use crate::features::highlight_menu::Candidate;
use crate::features::highlight_offer::{extension_for, extension_for_language};
use crate::features::localization::{tr, tr_with};
use std::sync::Arc;

/// The action that installs the extension it is given.
fn installer(context: &AppContext) -> impl Fn(&str) -> Handler + use<> {
    let context = context.clone();
    move |extension| {
        let (context, extension) = (context.clone(), extension.to_owned());
        Arc::new(move || {
            if let Some(host) = context.services().and_then(|runtime| runtime.extensions()) {
                host.install(&context, &extension);
            }
        })
    }
}

fn candidates(context: &AppContext) -> Option<Vec<Candidate>> {
    context
        .services()
        .and_then(|runtime| runtime.extensions())
        .and_then(|host| host.language_candidates())
}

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
        let Some(candidates) = candidates(&handle) else {
            return;
        };
        offer(app, &file, has_grammar, &candidates, installer(&handle));
    });
}

/// Offers an extension for each language an embedding asked for in the documents
/// highlighted since the last call and that has no grammar. Runs inside an update.
pub(crate) fn check_embedded(app: &mut AppState, context: &AppContext) {
    // The syntax worker names the same languages again with every parse, so the registry
    // is looked at once for each name: this runs after every highlight result.
    let names = crate::infrastructure::language_packs::resources()
        .take_unresolved()
        .into_iter()
        .filter(|name| !app.editor.embedded_checked.contains(name))
        .collect::<Vec<_>>();
    if names.is_empty() {
        return;
    }
    // No index yet: the names come again with the next parse.
    let Some(candidates) = candidates(context) else {
        return;
    };
    offer_embedded(app, &names, &candidates, installer(context));
    // Bounded: a document can name any number of languages.
    if app.editor.embedded_checked.len() < 256 {
        app.editor.embedded_checked.extend(names);
    }
}

fn offer_embedded(
    app: &mut AppState,
    names: &[String],
    candidates: &[Candidate],
    installer: impl Fn(&str) -> Handler,
) {
    let registry = Registry::builtin();
    for name in names {
        // The embedding may use an alias (`js`); its canonical name matches too.
        let mut asked = vec![name.clone()];
        if let Some(language) = registry.language_by_name(name) {
            asked.push(registry.definition(language).name.to_string());
        }
        let Some(found) = extension_for_language(&asked, candidates, &app.editor.highlight_offers)
        else {
            continue;
        };
        let (extension, extension_name) = (found.extension.clone(), found.name.clone());
        let text = tr_with(
            "Part of this file is written in {language}. An extension adds its syntax highlighting: {extension}",
            &[("language", name), ("extension", &extension_name)],
        );
        raise(app, &extension, text, &installer);
    }
}

/// The name of the text file in the active view and whether its language has syntax.
fn active_file(app: &AppState) -> Option<(String, bool)> {
    let view = app.workspace.active()?;
    let id = app.workspace.view_document(view)?;
    let document = app.workspace.documents.get(&id)?;
    document.is_text().then(|| {
        (
            document.meta.name.clone(),
            document.meta.lang.grammar().is_some(),
        )
    })
}

/// Raises the offer for `file` when `candidates` have an extension for it.
fn offer(
    app: &mut AppState,
    file: &str,
    has_grammar: bool,
    candidates: &[Candidate],
    installer: impl Fn(&str) -> Handler,
) -> Option<u64> {
    let found = extension_for(file, has_grammar, candidates, &app.editor.highlight_offers)?;
    // The candidate's name is already the short one ("Rust"), not "Rust Language".
    let (extension, name) = (found.extension.clone(), found.name.clone());
    let text = tr_with(
        "An extension adds syntax highlighting for {file}: {extension}",
        &[("file", file), ("extension", &name)],
    );
    Some(raise(app, &extension, text, &installer))
}

/// Remembers that `extension` was offered and raises its notification.
fn raise(
    app: &mut AppState,
    extension: &str,
    text: String,
    installer: &impl Fn(&str) -> Handler,
) -> u64 {
    app.editor.highlight_offers.insert(extension.to_owned());
    app.notify_with(
        Raise::new("app", tr("Syntax highlighting"), Severity::Info, text)
            .key(format!("highlight-offer:{extension}"))
            .summary(tr("Install it now?")),
        vec![(tr("Install").to_owned(), installer(extension))],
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
    fn an_embedded_language_without_a_grammar_is_offered_its_extension_once() {
        let mut app = AppState::new();
        let candidates = [candidate("x.demo", &["dmo"])];
        let names = ["dmo".to_owned(), "dmo".to_owned(), "unknown".to_owned()];
        offer_embedded(&mut app, &names, &candidates, nothing);
        let all = app.chrome.notifications.all();
        assert_eq!(all.len(), 1);
        assert!(all[0].title.contains("dmo") && all[0].title.contains("Demo"));
        assert_eq!(all[0].key.as_deref(), Some("highlight-offer:x.demo"));
        // The same extension is not offered again for a file either.
        assert!(offer(&mut app, "a.dmo", false, &candidates, nothing).is_none());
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
