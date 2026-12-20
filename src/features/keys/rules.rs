//! Layers, rules and the compiled keymap.
//!
//! A layer is an ordered list of rules with an identity; a rule names where it
//! applies (`scope`, `when`) and holds entries: bindings of a key sequence to an
//! action, and unbindings. Layers are stacked, lowest first, and a keymap is
//! the stack made ready to look keys up in.

use std::collections::{BTreeSet, HashMap};

use super::actions::Action;
use super::chord::Keystroke;
use super::scope::FocusPath;
use super::when::When;

/// Names of the switches that are on. The application turns them on and off;
/// the engine treats the names as opaque.
pub type Switches = BTreeSet<String>;

/// What the engine reads from the application for one key press.
#[derive(Clone, Copy)]
pub struct Env<'a> {
    pub path: &'a FocusPath,
    pub switches: &'a Switches,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerInfo {
    pub id: String,
    pub title: String,
    /// The layer is active while this switch is on; always active without one.
    pub switch: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScopeSpec {
    /// Every path, at the lowest depth.
    Any,
    /// Any of these scopes; the rule's depth is that of the deepest one present.
    Names(Vec<String>),
}

impl ScopeSpec {
    pub fn named(names: &[&str]) -> Self {
        Self::Names(names.iter().map(|name| (*name).to_owned()).collect())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub scope: ScopeSpec,
    pub when: Option<When>,
    /// The rule's number in its file, from 1, for messages.
    pub position: usize,
}

/// One binding (`action` is set) or unbinding (`None`) of a key sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub keys: Vec<Keystroke>,
    pub action: Option<Action>,
    /// The rule it belongs to, an index into the layer's rules.
    pub rule: usize,
}

#[derive(Clone, Debug)]
pub struct Layer {
    pub info: LayerInfo,
    pub rules: Vec<Rule>,
    /// In file order; an entry's index is its order.
    pub entries: Vec<Entry>,
}

impl Layer {
    pub fn new(id: &str, title: &str, switch: Option<&str>) -> Self {
        Self {
            info: LayerInfo {
                id: id.to_owned(),
                title: title.to_owned(),
                switch: switch.map(str::to_owned),
            },
            rules: Vec::new(),
            entries: Vec::new(),
        }
    }

    pub fn add_rule(&mut self, scope: ScopeSpec, when: Option<When>) -> usize {
        let position = self.rules.len() + 1;
        self.add_rule_at(position, scope, when)
    }

    /// Add a rule that is number `position` in its file.
    pub fn add_rule_at(&mut self, position: usize, scope: ScopeSpec, when: Option<When>) -> usize {
        self.rules.push(Rule {
            scope,
            when,
            position,
        });
        self.rules.len() - 1
    }

    pub fn bind(&mut self, rule: usize, keys: Vec<Keystroke>, action: Action) {
        self.entries.push(Entry {
            keys,
            action: Some(action),
            rule,
        });
    }

    pub fn unbind(&mut self, rule: usize, keys: Vec<Keystroke>) {
        self.entries.push(Entry {
            keys,
            action: None,
            rule,
        });
    }
}

/// Where an entry is: a layer and its position in that layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntryRef {
    pub layer: usize,
    pub entry: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Keymap {
    pub(super) layers: Vec<Layer>,
    /// Entries by the first key of their sequence.
    pub(super) by_first_key: HashMap<String, Vec<EntryRef>>,
    /// Bindings by action, in layer then file order.
    pub(super) by_action: HashMap<Action, Vec<EntryRef>>,
}

impl Keymap {
    /// A keymap from layers, lowest first.
    pub fn new(layers: Vec<Layer>) -> Self {
        let mut by_first_key: HashMap<String, Vec<EntryRef>> = HashMap::new();
        let mut by_action: HashMap<Action, Vec<EntryRef>> = HashMap::new();
        for (layer_index, layer) in layers.iter().enumerate() {
            for (entry_index, entry) in layer.entries.iter().enumerate() {
                let at = EntryRef {
                    layer: layer_index,
                    entry: entry_index,
                };
                by_first_key
                    .entry(entry.keys[0].key.clone())
                    .or_default()
                    .push(at);
                if let Some(action) = entry.action {
                    by_action.entry(action).or_default().push(at);
                }
            }
        }
        Self {
            layers,
            by_first_key,
            by_action,
        }
    }

    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    pub fn entry(&self, at: EntryRef) -> &Entry {
        &self.layers[at.layer].entries[at.entry]
    }

    pub fn rule(&self, at: EntryRef) -> &Rule {
        let layer = &self.layers[at.layer];
        &layer.rules[layer.entries[at.entry].rule]
    }

    pub fn layer_info(&self, at: EntryRef) -> &LayerInfo {
        &self.layers[at.layer].info
    }

    /// Every entry, lowest layer first, in file order.
    pub fn refs(&self) -> impl Iterator<Item = EntryRef> + '_ {
        self.layers.iter().enumerate().flat_map(|(layer, data)| {
            (0..data.entries.len()).map(move |entry| EntryRef { layer, entry })
        })
    }

    /// The bindings that are not switched off by an unbinding that covers them,
    /// for listing. An unbinding covers a binding of the same keys when it is in
    /// a higher layer (or later in the same one) and applies wherever the
    /// binding does.
    pub fn listed(&self) -> Vec<EntryRef> {
        let unbindings: Vec<EntryRef> = self
            .refs()
            .filter(|&at| self.entry(at).action.is_none())
            .collect();
        self.refs()
            .filter(|&at| self.entry(at).action.is_some())
            .filter(|&bound| {
                !unbindings
                    .iter()
                    .any(|&unbound| self.covers(unbound, bound))
            })
            .collect()
    }

    /// The keys of the last binding of `action` that no unbinding covers,
    /// wherever it applies. For a list that is not tied to one place, such as
    /// the command palette.
    pub fn any_shortcut(&self, action: Action) -> Option<&[Keystroke]> {
        let listed = self.listed();
        self.by_action
            .get(&action)?
            .iter()
            .rev()
            .find(|at| listed.contains(at))
            .map(|&at| self.entry(at).keys.as_slice())
    }

    fn covers(&self, unbound: EntryRef, bound: EntryRef) -> bool {
        if self.entry(unbound).keys != self.entry(bound).keys {
            return false;
        }
        let above = unbound.layer > bound.layer
            || (unbound.layer == bound.layer && unbound.entry > bound.entry);
        if !above {
            return false;
        }
        let (u, b) = (self.rule(unbound), self.rule(bound));
        let scope_covers = match (&u.scope, &b.scope) {
            (ScopeSpec::Any, _) => true,
            (ScopeSpec::Names(_), ScopeSpec::Any) => false,
            (ScopeSpec::Names(u), ScopeSpec::Names(b)) => b.iter().all(|name| u.contains(name)),
        };
        scope_covers && (u.when.is_none() || u.when == b.when)
    }
}

#[cfg(test)]
pub(super) mod test_support {
    use super::*;

    /// `(scope, when, binds, unbinds)` of one rule in a test layer.
    pub type RuleSpec<'a> = (
        &'a str,
        Option<&'a str>,
        &'a [(&'a str, &'a str)],
        &'a [&'a str],
    );

    pub fn keys(source: &str) -> Vec<Keystroke> {
        Keystroke::parse_sequence(source).unwrap()
    }

    pub fn key(source: &str) -> Keystroke {
        Keystroke::parse(source).unwrap()
    }

    pub fn action(name: &str) -> Action {
        Action::from_name(name).unwrap()
    }

    pub fn path(scopes: &[&str]) -> FocusPath {
        let mut path = FocusPath::new().global("os", "windows");
        for scope in scopes {
            path.push(crate::features::keys::scope::Scope::new(scope));
        }
        path
    }

    /// A layer with one rule per `(scope, when, binds, unbinds)`.
    pub fn layer(id: &str, switch: Option<&str>, rules: &[RuleSpec]) -> Layer {
        let mut layer = Layer::new(id, id, switch);
        for (scope, when, binds, unbinds) in rules {
            let spec = if *scope == "*" {
                ScopeSpec::Any
            } else {
                ScopeSpec::Names(scope.split(',').map(str::to_owned).collect())
            };
            let rule = layer.add_rule(spec, when.map(|text| When::parse(text).unwrap()));
            for (sequence, name) in *binds {
                layer.bind(rule, keys(sequence), action(name));
            }
            for sequence in *unbinds {
                layer.unbind(rule, keys(sequence));
            }
        }
        layer
    }
}
