//! What an application may ask of the desktop it runs on, and what comes back.
//! A draw asks through [`crate::Canvas::request`]; answers arrive at the
//! [`crate::App`].

use crate::App;

/// A file as given to the application.
#[derive(Clone, PartialEq, Debug)]
pub struct File {
    /// Without the directory.
    pub name: String,
    pub bytes: Vec<u8>,
}

/// A kind of file a dialog offers.
#[derive(Clone, PartialEq, Debug)]
pub struct Filter {
    pub name: String,
    /// Without dots; empty for every file.
    pub extensions: Vec<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct MenuItem {
    /// Given to [`crate::App::menu`]; from 1.
    pub id: u32,
    pub label: String,
    pub checked: bool,
}

/// The icon beside the clock, with its menu.
#[derive(Clone, PartialEq, Debug)]
pub struct Tray {
    pub tooltip: String,
    pub items: Vec<MenuItem>,
}

/// Another window of this application.
pub struct NewWindow {
    pub title: String,
    /// Client size in logical pixels.
    pub width: u32,
    pub height: u32,
    /// Makes its application, on the thread that will run it.
    pub app: Box<dyn FnOnce() -> Box<dyn App> + Send>,
}

pub enum Request {
    /// Answered by [`crate::App::files`] with the same tag, with nothing if the
    /// person cancels.
    OpenFile { tag: u32, multiple: bool, filters: Vec<Filter> },
    /// Answered by [`crate::App::saved`].
    SaveFile { tag: u32, suggested: String, filters: Vec<Filter>, bytes: Vec<u8> },
    Notify { title: String, body: String },
    /// A web or mail address, opened by whatever handles it.
    OpenLink(String),
    OpenWindow(NewWindow),
    /// Shows, changes or with `None` removes the tray icon.
    Tray(Option<Tray>),
    /// Lets the person choose files or folders; answered by [`crate::App::paths`].
    PickPaths { tag: u32, folder: bool, multiple: bool, filters: Vec<Filter> },
    /// Lets the person choose where to save; answered by [`crate::App::paths`].
    PickSave { tag: u32, suggested: String, filters: Vec<Filter> },
    Minimize,
    ToggleMaximize,
    /// Draws everything this many times as large as the system asks.
    Zoom(f32),
    /// Has a screen reader say this, without moving to it.
    Announce(String),
    /// As the close button does: [`crate::App::close`] is asked first.
    Close,
    Title(String),
    /// Pastes what is on the clipboard, as Ctrl+V does: [`crate::App::paste`].
    Paste,
    /// Answered by [`crate::App::clipboard_read`] with the clipboard's text.
    ReadClipboard,
}

/// Whether an address is one to hand to the system: opening anything else
/// could run a program.
pub fn is_link(address: &str) -> bool {
    let lower = address.to_ascii_lowercase();
    ["http://", "https://", "mailto:"].iter().any(|scheme| lower.starts_with(scheme) && lower.len() > scheme.len())
        && !address.chars().any(|c| c.is_control() || c.is_whitespace() || c == '"')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goal_d08_only_web_and_mail_addresses_are_links() {
        for good in ["https://example.com/a?b=1", "HTTP://example.com", "mailto:someone@example.com"] {
            assert!(is_link(good), "{good}");
        }
        for bad in ["file:///c:/windows/system32/calc.exe", "calc.exe", "https://", "https://a b", "javascript:alert(1)", "http://x\"&calc"] {
            assert!(!is_link(bad), "{bad}");
        }
    }
}
