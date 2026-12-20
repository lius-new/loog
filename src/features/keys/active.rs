//! The keymap the window uses right now.
//!
//! It is rebuilt when a key file or the Vim mappings change, and swapped in as
//! a whole, so a key press never sees half of a reload.

use std::sync::{Arc, OnceLock, RwLock};

use super::load::{base_layer, vim_layer};
use super::rules::{Keymap, Layer};

fn active() -> &'static RwLock<Arc<Keymap>> {
    static ACTIVE: OnceLock<RwLock<Arc<Keymap>>> = OnceLock::new();
    ACTIVE.get_or_init(|| RwLock::new(Arc::new(builtin())))
}

/// Loog's own bindings and the Vim layer, without anything of the user's.
pub fn builtin() -> Keymap {
    Keymap::new(vec![base_layer(), vim_layer()])
}

/// The keymap in use.
pub fn current() -> Arc<Keymap> {
    active().read().expect("keymap lock poisoned").clone()
}

/// Replace the keymap in use. `above` are the layers over the built-in ones,
/// lowest first.
pub fn install(above: Vec<Layer>) {
    let mut layers = vec![base_layer(), vim_layer()];
    layers.extend(above);
    *active().write().expect("keymap lock poisoned") = Arc::new(Keymap::new(layers));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keymap_starts_with_the_built_in_layers() {
        let layers = current();
        let ids: Vec<&str> = layers.layers().iter().map(|l| l.info.id.as_str()).collect();
        assert_eq!(&ids[..2], ["loog", "vim"]);
    }
}
