//! Input an extension owns: the mode it announces and the keys a key rule sends it.
use super::*;

impl ExtensionService {
    /// An extension set or changed its context keys.
    pub(super) fn context_keys_changed(
        &mut self,
        id: String,
        generation: u64,
        keys: Vec<(String, loog_extension_host::ContextValue)>,
    ) {
        if self
            .packages
            .get(&id)
            .is_some_and(|package| package.lifecycle.accepts(generation))
        {
            self.context_keys.insert(id, (generation, keys));
        }
    }

    /// The input mode of the extensions that are running now. A stopped or replaced extension
    /// no longer owns input, so disabling it gives the keys back at once.
    pub(crate) fn input_mode(&self) -> Option<(String, String)> {
        crate::features::extensions::input::mode_of(
            self.context_keys
                .iter()
                .filter(|(id, (generation, _))| {
                    self.packages.get(*id).is_some_and(|package| {
                        package.lifecycle.state() == State::Active
                            && package.lifecycle.accepts(*generation)
                            && !package.disabled
                    })
                })
                .map(|(id, (_, keys))| (id.as_str(), keys.as_slice())),
        )
    }

    /// The hook that takes the editor's keys: named by the extension that owns input, and
    /// only one it declared, under its `input` grant.
    pub(crate) fn input_capture(&self) -> Option<String> {
        let (owner, _) = self.input_mode()?;
        let package = self.packages.get(&owner)?;
        let (_, keys) = self.context_keys.get(&owner)?;
        let hook = keys.iter().find_map(|(key, value)| match value {
            loog_extension_host::ContextValue::Text(hook)
                if key == crate::features::extensions::input::CAPTURE_KEY =>
            {
                Some(hook)
            }
            _ => None,
        })?;
        let declared = package.manifest.contributes.hooks.iter().any(|h| &h.id == hook);
        (declared && self.authorize(package, "input").is_ok()).then(|| hook.clone())
    }

    /// How the carets are drawn: what the extension that owns input asks, under its
    /// `input` grant.
    pub(crate) fn input_caret(&self) -> crate::features::extensions::input::CaretShape {
        use crate::features::extensions::input::{CaretShape, CARET_KEY};
        let shape = || {
            let (owner, _) = self.input_mode()?;
            let package = self.packages.get(&owner)?;
            self.authorize(package, "input").ok()?;
            let (_, keys) = self.context_keys.get(&owner)?;
            keys.iter().find_map(|(key, value)| match value {
                loog_extension_host::ContextValue::Text(shape) if key == CARET_KEY => {
                    CaretShape::named(shape)
                }
                _ => None,
            })
        };
        shape().unwrap_or_default()
    }

    /// An extension asked to change the focused document. What can be told here is: its
    /// grants and whether it saw this load of the document. The window, which has the
    /// document, does the rest.
    pub(super) fn write_requested(
        &mut self,
        app: &mut AppState,
        id: &str,
        generation: u64,
        ticket: u64,
        request: loog_extension_host::WriteRequest,
    ) -> Vec<Effect> {
        use loog_extension_host::{WriteRejection, WriteStatus};
        let Some(package) = self.packages.get(id) else {
            return vec![];
        };
        if !package.lifecycle.accepts(generation) {
            return vec![];
        }
        use loog_extension_host::WriteAction;
        let clipboard = matches!(request.action, WriteAction::Copy(_) | WriteAction::ReadClipboard);
        let saves = matches!(
            request.action,
            WriteAction::Save | WriteAction::SaveAll | WriteAction::SaveAndClose
        );
        let opens = matches!(request.action, WriteAction::Open(_));
        let granted = !package.disabled
            && ["documents.read", "workspace.edit"]
                .into_iter()
                .chain(clipboard.then_some("clipboard"))
                .chain(saves.then_some("workspace.files.write"))
                .chain(opens.then_some("workspace.files.read"))
                .all(|capability| self.authorize(package, capability).is_ok());
        let seen = package
            .document_views
            .get(&request.document)
            .filter(|stamp| stamp.lifecycle == request.lifecycle);
        let file = self
            .seen
            .iter()
            .find(|(_, seen)| **seen == request.document)
            .map(|(file, _)| *file);
        let refused = match (granted, seen, file) {
            (false, ..) => WriteRejection::Denied,
            (true, Some(stamp), Some(file)) => {
                app.writes.push(crate::features::extensions::input::Write {
                    extension: id.to_owned(),
                    generation,
                    ticket,
                    file,
                    incarnation: stamp.incarnation,
                    version: request.version,
                    action: request.action,
                });
                return vec![];
            }
            _ => WriteRejection::Stale,
        };
        vec![Effect::Submit(Job::Written {
            id: id.to_owned(),
            generation,
            ticket,
            status: WriteStatus::Rejected(refused),
        })]
    }

    /// A key rule sent `keys` to `hook`. Nothing waits for an answer: the key is handled. Only
    /// a running extension that declared the hook and holds the `input` grant is told.
    pub fn run_hook(&mut self, hook: &str, keys: &str) -> Vec<Effect> {
        let Some((owner, package)) = self.packages.iter().find(|(_, package)| {
            package
                .manifest
                .contributes
                .hooks
                .iter()
                .any(|declared| declared.id == hook)
        }) else {
            return vec![Effect::Error(format!("unknown extension hook {hook}"))];
        };
        if package.lifecycle.state() != State::Active
            || package.disabled
            || self.authorize(package, "input").is_err()
        {
            return Vec::new();
        }
        vec![Effect::Submit(Job::Hook {
            id: owner.clone(),
            generation: package.lifecycle.generation(),
            hook: hook.to_owned(),
            keys: keys.to_owned(),
        })]
    }
}
