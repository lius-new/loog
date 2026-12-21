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
