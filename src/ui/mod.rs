//! The window and what is in it.

mod code;
mod icons;
mod indent;
mod explorer;
pub(crate) mod extensions_binding;
mod indent_folds;
mod find;
mod git;
mod keys;
mod kit;
mod palette;
mod search;
mod services;
mod cloning;
pub(crate) mod recents;
mod shell;
mod syntax_derive;
pub(crate) mod theme;
pub(crate) mod theme_package;

use crate::app::workspace::OpenMode;
use loog_render::platform::win32::{run as run_window, Config, GpuPreference, Material};
use std::path::PathBuf;

pub(crate) fn run(path: Option<PathBuf>) -> Result<(), String> {
    // Before the settings, which may name a theme that a package has yet to offer.
    crate::app::theme_cache::restore();
    let settings = crate::infrastructure::settings_filesystem::load();
    crate::infrastructure::language_packs::initialize();
    let mut shell = shell::Shell::new(&settings.editor_font)?;
    shell.settings_file =
        crate::infrastructure::session_filesystem::config_path(crate::infrastructure::settings_filesystem::FILE_NAME);
    shell.keymap_file = crate::infrastructure::keymap_filesystem::user_path();
    if let Some(file) = &shell.settings_file {
        shell.pages.settings.load_recent(file);
    }
    shell.apply_settings(&settings);
    if let Some(file) = crate::infrastructure::session_filesystem::session_path() {
        shell.recents = recents::Recents::load(file.clone());
        shell.keep_session(file, path.as_deref());
    }
    if let Some(path) = path {
        shell.open_path(path, OpenMode::Permanent);
    }
    run_window(
        shell,
        Config {
            title: "Loog",
            width: 1100,
            height: 720,
            gpu: GpuPreference::default(),
            background: Material::Opaque,
            max_fps: 0,
            rounded_corners: true,
            background_window: false,
            frameless: true,
            remember: Some("main"),
        },
    )
}
