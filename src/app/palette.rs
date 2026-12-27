//! What extensions ask of the command palette. The window owns the palette, so
//! the requests are kept here until it takes them.

use super::state::AppState;
use loog_extension_host::{PaletteCommand, PaletteEntry};

/// A session one extension opens, changes or closes.
#[derive(Clone)]
pub(crate) struct Asked {
    pub(crate) owner: String,
    pub(crate) generation: u64,
    pub(crate) command: PaletteCommand,
}

/// A file an extension wants the person to choose.
#[derive(Clone)]
pub(crate) struct FilePick {
    pub(crate) owner: String,
    pub(crate) generation: u64,
    pub(crate) request: u64,
    pub(crate) title: String,
}

/// The rows one running extension added to the command list.
#[derive(Clone)]
pub(crate) struct Published {
    pub(crate) generation: u64,
    pub(crate) entries: Vec<PaletteEntry>,
}

/// Apply what an extension asked of the palette, in order. Returns the file
/// dialogs it asked for, which only the caller can show.
pub(crate) fn apply_commands(
    app: &mut AppState,
    owner: &str,
    generation: u64,
    commands: Vec<PaletteCommand>,
) -> Vec<(u64, String)> {
    let mut dialogs = Vec::new();
    for command in commands {
        match command {
            PaletteCommand::Entries(entries) => {
                if entries.is_empty() {
                    app.published.remove(owner);
                } else {
                    app.published.insert(owner.to_owned(), Published { generation, entries });
                }
            }
            // Kept for later by the extension service; it never reaches the palette.
            PaletteCommand::Retain(_) => {}
            PaletteCommand::PickFile { request, title } => dialogs.push((request, title)),
            command => app.palette_asked.push(Asked {
                owner: owner.to_owned(),
                generation,
                command,
            }),
        }
    }
    dialogs
}
