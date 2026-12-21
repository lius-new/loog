//! The keymap the window uses right now.
//!
//! It is rebuilt when a key file, a package's layer or the Vim mappings change, and
//! swapped in as a whole, so a key press never sees half of a reload.
//!
//! From the bottom: Loog's own bindings, the layers packages contribute, the Vim layer,
//! then the layers over it (the Vim mappings and the user's file).

use std::sync::{Arc, Mutex, OnceLock, RwLock};

use super::load::{base_layer, vim_layer};
use super::rules::{Keymap, Layer};

fn active() -> &'static RwLock<Arc<Keymap>> {
    static ACTIVE: OnceLock<RwLock<Arc<Keymap>>> = OnceLock::new();
    ACTIVE.get_or_init(|| RwLock::new(Arc::new(builtin())))
}

/// The layers installed over the built-in ones, kept so that a change of one part can
/// rebuild the whole keymap.
#[derive(Default)]
struct Parts {
    contributed: Vec<Layer>,
    above: Vec<Layer>,
}

fn parts() -> &'static Mutex<Parts> {
    static PARTS: OnceLock<Mutex<Parts>> = OnceLock::new();
    PARTS.get_or_init(Mutex::default)
}

/// Loog's own bindings and the Vim layer, without anything of the user's.
pub fn builtin() -> Keymap {
    Keymap::new(vec![base_layer(), vim_layer()])
}

/// The keymap in use.
pub fn current() -> Arc<Keymap> {
    active().read().expect("keymap lock poisoned").clone()
}

fn assemble(parts: &Parts) -> Keymap {
    let mut layers = vec![base_layer()];
    layers.extend(parts.contributed.iter().cloned());
    layers.push(vim_layer());
    layers.extend(parts.above.iter().cloned());
    Keymap::new(layers)
}

fn swap_in(parts: &Parts) {
    *active().write().expect("keymap lock poisoned") = Arc::new(assemble(parts));
}

/// Replace the keymap in use. `above` are the layers over the Vim one, lowest first.
pub fn install(above: Vec<Layer>) {
    let mut parts = parts().lock().expect("keymap parts lock poisoned");
    parts.above = above;
    swap_in(&parts);
}

/// Replace the layers packages contribute, lowest first. They sit over Loog's bindings
/// and under the Vim layer, so Vim and the user still win.
pub fn set_contributed(layers: Vec<Layer>) {
    let mut parts = parts().lock().expect("keymap parts lock poisoned");
    parts.contributed = layers;
    swap_in(&parts);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn layer(id: &str) -> Layer {
        Layer::new(id, id, None)
    }

    #[test]
    fn the_keymap_starts_with_the_built_in_layers() {
        let layers = current();
        let ids: Vec<&str> = layers.layers().iter().map(|l| l.info.id.as_str()).collect();
        assert_eq!(ids.first(), Some(&"loog"));
    }

    #[test]
    fn contributed_layers_sit_between_loog_and_vim_and_the_user_stays_on_top() {
        let parts = Parts {
            contributed: vec![layer("ext:a"), layer("ext:b")],
            above: vec![layer("user")],
        };
        let keymap = assemble(&parts);
        let ids: Vec<&str> = keymap.layers().iter().map(|l| l.info.id.as_str()).collect();
        assert_eq!(ids, ["loog", "ext:a", "ext:b", "vim", "user"]);
    }
}
