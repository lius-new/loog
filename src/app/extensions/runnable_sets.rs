//! What extensions offer to run (`loog:tasks/runnables`), and telling them what was chosen.
use super::*;
use loog_extension_host::{RunnableChange, RunnableItem};

/// One item as the command palette lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunnableRow {
    pub owner: String,
    /// What people know the extension by.
    pub owner_name: String,
    pub generation: u64,
    pub set: String,
    pub item: RunnableItem,
}

impl ExtensionService {
    /// An extension published or withdrew sets. Sets it did not declare, and sets from a
    /// stopped generation, are dropped.
    pub(super) fn runnables_changed(
        &mut self,
        id: String,
        generation: u64,
        changes: Vec<RunnableChange>,
    ) {
        let Some(package) = self
            .packages
            .get(&id)
            .filter(|package| package.lifecycle.accepts(generation))
        else {
            return;
        };
        if self.authorize(package, "tasks").is_err() {
            return;
        }
        let declared: Vec<String> = package
            .manifest
            .contributes
            .runnables
            .iter()
            .map(|set| set.id.clone())
            .collect();
        let held = self
            .runnables
            .entry(id)
            .or_insert_with(|| (generation, HashMap::new()));
        if held.0 != generation {
            *held = (generation, HashMap::new());
        }
        for change in changes {
            if !declared.contains(&change.set) {
                continue;
            }
            match change.items {
                Some(items) => {
                    held.1.insert(change.set, items);
                }
                None => {
                    held.1.remove(&change.set);
                }
            }
        }
    }

    /// The items to list while the active document is in `language`: every set of every
    /// running extension whose selector allows it, by extension id and then set.
    pub fn runnable_rows(&self, language: Option<&str>) -> Vec<RunnableRow> {
        let mut rows = Vec::new();
        let mut owners: Vec<&String> = self.runnables.keys().collect();
        owners.sort();
        for owner in owners {
            let (generation, sets) = &self.runnables[owner];
            let Some(package) = self.packages.get(owner).filter(|package| {
                package.lifecycle.state() == State::Active
                    && package.lifecycle.accepts(*generation)
                    && !package.disabled
            }) else {
                continue;
            };
            for decl in &package.manifest.contributes.runnables {
                let languages = &decl.selector.languages;
                if !languages.is_empty()
                    && !language.is_some_and(|l| languages.iter().any(|x| x == l))
                {
                    continue;
                }
                for item in sets.get(&decl.id).into_iter().flatten() {
                    rows.push(RunnableRow {
                        owner: owner.clone(),
                        owner_name: package
                            .manifest
                            .name
                            .clone()
                            .unwrap_or_else(|| owner.clone()),
                        generation: *generation,
                        set: decl.id.clone(),
                        item: item.clone(),
                    });
                }
            }
        }
        rows
    }

    /// The person chose `item` of `set`: tell the extension, if it is still the one that offered it.
    pub fn run_runnable(
        &mut self,
        owner: &str,
        generation: u64,
        set: &str,
        item: &str,
    ) -> Vec<Effect> {
        let offered = self.runnables.get(owner).is_some_and(|(held, sets)| {
            *held == generation
                && sets
                    .get(set)
                    .is_some_and(|items| items.iter().any(|i| i.id == item))
        });
        let running = self.packages.get(owner).is_some_and(|package| {
            package.lifecycle.state() == State::Active
                && package.lifecycle.accepts(generation)
                && !package.disabled
        });
        if !offered || !running {
            return vec![Effect::Error(format!("{item} is no longer offered"))];
        }
        vec![Effect::Submit(Job::Runnable {
            id: owner.to_owned(),
            generation,
            set: set.to_owned(),
            item: item.to_owned(),
        })]
    }
}
