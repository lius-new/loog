//! The window and what is in it.

mod caret;
mod code;
mod icons;
mod indent;
mod explorer;
pub(crate) mod extensions_binding;
mod indent_folds;
mod find;
mod diff_loading;
mod git;
mod keys;
mod kit;
mod palette;
mod search;
pub(crate) mod services;
mod cloning;
pub(crate) mod recents;
mod shell;
mod syntax_derive;
pub(crate) mod theme;
pub(crate) mod theme_package;

use crate::app::workspace::OpenMode;
use crate::features::deeplink::{Batch, OpenTarget, Request, Resource};
use crate::infrastructure::{launch, single_instance};
use loog_render::platform::win32::{run as run_window, Config, GpuPreference, Material};

pub(crate) fn run() -> Result<(), String> {
    launch::init(std::env::args_os().skip(1));
    // Files for a window that is already running open there, as tabs.
    if single_instance::start(launch::forwardable()) == single_instance::Startup::Forwarded {
        return Ok(());
    }
    // Before the settings, which may name a theme that a package has yet to offer.
    crate::app::theme_cache::restore();
    let settings = crate::infrastructure::settings_filesystem::load();
    crate::infrastructure::language_packs::initialize();
    // Diffs too large to hold are read back from files of their own.
    crate::infrastructure::diff_spool::install();
    let mut shell = shell::Shell::new(&settings.editor_font)?;
    shell.settings_file =
        crate::infrastructure::session_filesystem::config_path(crate::infrastructure::settings_filesystem::FILE_NAME);
    shell.keymap_file = crate::infrastructure::keymap_filesystem::user_path();
    if let Some(file) = &shell.settings_file {
        shell.pages.settings.load_recent(file);
    }
    shell.apply_settings(&settings);
    // Plain paths open with the session; the rest waits until the window is ready.
    let batch = launch::take();
    let (plain, rest): (Vec<_>, Vec<_>) = batch.requests.into_iter().partition(|request| {
        matches!(request, Request::Open(target) if target.is_plain())
    });
    let mut paths = plain.into_iter().filter_map(|request| match request {
        Request::Open(OpenTarget { resource: Resource::Native(path), .. }) => Some(path),
        _ => None,
    });
    let path = paths.next();
    shell.launch = Batch { origin: batch.origin, requests: rest, errors: batch.errors };
    if let Some(file) = crate::infrastructure::session_filesystem::session_path() {
        shell.recents = recents::Recents::load(file.clone());
        shell.keep_session(file, path.as_deref());
    }
    if let Some(path) = path {
        shell.open_path(path, OpenMode::Permanent);
    }
    for path in paths {
        if path.is_dir() {
            shell.add_folder(path);
        } else {
            shell.open_path(path, OpenMode::Permanent);
        }
    }
    let ran = run_window(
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
    );
    // An update chosen in the window installs now that it has closed.
    crate::infrastructure::update::run_pending_installer();
    ran
}
