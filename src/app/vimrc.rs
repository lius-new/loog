//! The user's `vimrc`: options go to the Vim layer, key mappings become key
//! bindings that send keys to Vim (`vim::Keys`), so the keymap's sequence
//! handling, timeout and precedence apply to them. Bindings from
//! `keymap.json` are added after these and take precedence.
use std::sync::{Arc, Mutex};

use loog_editor_core::vim::Key;
use loog_editor_core::vim::rc::{self, MapModes, MapOp, Mapping};

use crate::app::context::AppContext;
use crate::features::keymap::action::{Action, VimKeys};
use crate::features::keymap::bindings::{Binding, BindingSource};
use crate::features::keymap::context::ContextPredicate;
use crate::features::keymap::keystroke::Keystroke;
use crate::infrastructure::config_watcher::{self, ConfigWatcher};
use crate::infrastructure::vimrc_filesystem as file;

/// Mappings from the file and from `:map` commands since it was read.
static MAPPINGS: Mutex<Vec<Mapping>> = Mutex::new(Vec::new());
/// Mapping commands Vim ran, until the keymap has been rebuilt with them.
static STASHED: Mutex<Vec<rc::Rc>> = Mutex::new(Vec::new());

/// The key bindings for the current mappings, in definition order.
pub fn bindings() -> Vec<Binding> {
    let mappings = MAPPINGS.lock().expect("vimrc mappings lock");
    mappings
        .iter()
        .flat_map(|mapping| bindings_for(mapping).unwrap_or_default())
        .collect()
}

fn keystroke_for(key: Key) -> Option<Keystroke> {
    let source = match key {
        Key::Char(' ') => "space".to_owned(),
        Key::Char(character) => character.to_string(),
        Key::Ctrl(character) => format!("ctrl-{character}"),
        Key::Esc => "escape".to_owned(),
        Key::Enter => "enter".to_owned(),
        Key::Tab => "tab".to_owned(),
        Key::Backspace => "backspace".to_owned(),
        Key::Delete => "delete".to_owned(),
        Key::Left => "left".to_owned(),
        Key::Right => "right".to_owned(),
        Key::Up => "up".to_owned(),
        Key::Down => "down".to_owned(),
        Key::Home => "home".to_owned(),
        Key::End => "end".to_owned(),
        Key::PageUp => "pageup".to_owned(),
        Key::PageDown => "pagedown".to_owned(),
        Key::Insert => "insert".to_owned(),
        Key::Literal(_) => return None,
    };
    let keystroke = Keystroke::parse(&source).ok()?;
    // The keystroke must reach Vim as the same key, or the mapping would
    // never match what is typed.
    (crate::app::editor_keys::vim_key(&keystroke) == Some(key)).then_some(keystroke)
}

fn bindings_for(mapping: &Mapping) -> Result<Vec<Binding>, String> {
    let keystrokes = mapping
        .lhs
        .iter()
        .map(|&key| keystroke_for(key))
        .collect::<Option<Vec<_>>>()
        .filter(|keystrokes| !keystrokes.is_empty())
        .ok_or_else(|| {
            format!(
                "cannot bind the keys {}",
                mapping
                    .lhs
                    .iter()
                    .map(ToString::to_string)
                    .collect::<String>()
            )
        })?;
    let keys: String = mapping.rhs.iter().map(Key::notation).collect();
    let action = Action::VimKeys(VimKeys::intern(&keys));
    let modes = [
        (mapping.modes.normal, "Vim && mode == normal"),
        (mapping.modes.visual, "Vim && mode == visual"),
        (mapping.modes.insert, "Vim && mode == insert"),
    ];
    Ok(modes
        .into_iter()
        .filter(|(enabled, _)| *enabled)
        .map(|(_, context)| Binding {
            keystrokes: keystrokes.clone(),
            action,
            predicate: ContextPredicate::parse(context).ok().map(Arc::new),
            source: BindingSource::User,
        })
        .collect())
}

fn apply_maps(ops: Vec<MapOp>) {
    merge(&mut MAPPINGS.lock().expect("vimrc mappings lock"), ops);
}

/// Apply `ops` in order to `mappings`.
fn merge(mappings: &mut Vec<Mapping>, ops: Vec<MapOp>) {
    for op in ops {
        match op {
            MapOp::Map(mapping) => {
                // A new mapping replaces one for the same keys in that mode.
                for existing in mappings.iter_mut() {
                    if existing.lhs == mapping.lhs {
                        existing.modes = without(existing.modes, mapping.modes);
                    }
                }
                mappings.push(mapping);
            }
            MapOp::Unmap(modes, lhs) => {
                for existing in mappings.iter_mut() {
                    if existing.lhs == lhs {
                        existing.modes = without(existing.modes, modes);
                    }
                }
            }
        }
    }
    mappings.retain(|mapping| !mapping.modes.is_empty());
}

fn without(modes: MapModes, removed: MapModes) -> MapModes {
    MapModes {
        normal: modes.normal && !removed.normal,
        visual: modes.visual && !removed.visual,
        insert: modes.insert && !removed.insert,
    }
}

/// Mapping commands Vim ran on its command line, to bind once the Vim call
/// that made them has finished.
pub fn stash(changes: rc::Rc) {
    STASHED.lock().expect("vimrc stash lock").push(changes);
}

/// Bind the mappings made with `:map` and friends since the last call.
pub fn apply_session_changes(state: &AppContext) {
    let stashed = std::mem::take(&mut *STASHED.lock().expect("vimrc stash lock"));
    if stashed.is_empty() {
        return;
    }
    for changes in stashed {
        apply_maps(changes.maps);
    }
    crate::app::key_actions::reload_user_keymap(state);
}

/// Read `vimrc`: options and the leader go to Vim, mappings to the keymap. A
/// line that is not supported is reported in a toast, and the rest still loads.
pub fn reload(state: &AppContext) {
    let source = match file::load_user() {
        Ok(source) => source.unwrap_or_default(),
        Err(error) => {
            state.update(move |app| app.show_error(format!("vimrc was not applied: {error}")));
            return;
        }
    };
    let (parsed, parser) = rc::parse(&source);
    let mut warnings = parsed.warnings.clone();
    for op in &parsed.maps {
        if let MapOp::Map(mapping) = op
            && let Err(error) = bindings_for(mapping)
        {
            warnings.push(error);
        }
    }
    MAPPINGS.lock().expect("vimrc mappings lock").clear();
    apply_maps(parsed.maps.clone());
    state.update(move |app| {
        app.editor.vim.apply_rc(&parsed, parser);
        if let Some(first) = warnings.first() {
            app.show_error(match warnings.len() {
                1 => format!("vimrc: {first}"),
                count => format!("vimrc: {first} (and {} more)", count - 1),
            });
        }
    });
    crate::app::key_actions::reload_user_keymap(state);
}

/// Reloads `vimrc` whenever it changes on disk.
pub fn watch(state: AppContext) -> Option<ConfigWatcher> {
    config_watcher::watch(file::FILE_NAME, move || reload(&state))
}

/// Open `vimrc` in a tab, creating it from the example first.
pub fn open(state: &AppContext) -> bool {
    match file::ensure_user_file() {
        Ok(path) => {
            let loader = state.services().and_then(|r| r.file_loader());
            state.update(move |app| {
                crate::app::explorer::open_launch_paths(app, vec![path], loader.as_ref())
            });
            true
        }
        Err(error) => {
            state.update(move |app| app.show_error(format!("Could not open vimrc: {error}")));
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapping(source: &str) -> Mapping {
        rc::parse(source).0.mappings()[0].clone()
    }

    #[test]
    fn mappings_become_bindings_for_their_modes() {
        let found = bindings_for(&mapping("map <C-j> dd")).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(
            found[0].keystrokes,
            Keystroke::parse_sequence("ctrl-j").unwrap()
        );
        assert_eq!(found[0].context_label(), "Vim && mode == normal");
        assert_eq!(found[1].context_label(), "Vim && mode == visual");
        let found = bindings_for(&mapping("inoremap jk <Esc>")).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].keystrokes,
            Keystroke::parse_sequence("j k").unwrap()
        );
        assert_eq!(found[0].action, Action::VimKeys(VimKeys::intern("<Esc>")));
    }

    #[test]
    fn leader_space_and_capitals_bind_as_typed() {
        let found = bindings_for(&mapping("let mapleader = \" \"\nnnoremap <leader>G :w<CR>"));
        let found = found.unwrap();
        assert_eq!(
            found[0].keystrokes,
            Keystroke::parse_sequence("space G").unwrap()
        );
        assert_eq!(found[0].action, Action::VimKeys(VimKeys::intern(":w<CR>")));
    }

    #[test]
    fn the_shipped_example_loads_without_warnings_and_binds() {
        let (parsed, _) = rc::parse(file::USER_TEMPLATE);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        assert!(!parsed.options.is_empty());
        for mapping in parsed.mappings() {
            assert!(bindings_for(mapping).is_ok(), "{mapping:?}");
        }
    }

    #[test]
    fn nop_binds_to_no_keys() {
        let found = bindings_for(&mapping("nnoremap <Space> <Nop>")).unwrap();
        assert_eq!(found[0].action, Action::VimKeys(VimKeys::intern("")));
    }

    #[test]
    fn unmap_and_remap_edit_the_list_in_order() {
        let (parsed, _) = rc::parse("nnoremap a x\nmap a y\nnunmap a\nvnoremap b z");
        let mut mappings: Vec<Mapping> = Vec::new();
        merge(&mut mappings, parsed.maps);
        // `a` stays in Visual mode only (from `map`), `b` in Visual mode.
        assert_eq!(mappings.len(), 2);
        assert!(mappings[0].modes.visual && !mappings[0].modes.normal);
    }
}
