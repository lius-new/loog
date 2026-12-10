//! Presentation of the default terminal region.
#[derive(Clone)]
pub struct TerminalChrome {
    pub show_terminal: bool,
    pub terminal_h: f32,
    pub resizing_terminal: bool,
}
impl Default for TerminalChrome {
    fn default() -> Self {
        Self {
            show_terminal: false,
            terminal_h: crate::ui::theme::TERMINAL_H,
            resizing_terminal: false,
        }
    }
}

use crate::ui::drawer::DrawerSection;
/// Visibility and width of the Source Control drawer, which stands at the right
/// by default and stays closed until the person opens it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SidebarChrome {
    pub visible: bool,
    pub width: f32,
    /// True while the drawer resize handle is being dragged.
    pub resizing: bool,
}

impl Default for SidebarChrome {
    fn default() -> Self {
        Self {
            visible: false,
            width: crate::ui::theme::SIDEBAR_W,
            resizing: false,
        }
    }
}

/// Visibility, width and sections of the drawer that stands at the left by
/// default: the file tree with the collapsible Search and Outline sections below it.
/// It starts closed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawerChrome {
    pub visible: bool,
    pub width: f32,
    /// True while the drawer resize handle is being dragged.
    pub resizing: bool,
    /// A section shows its content, not just its bar. Both start collapsed.
    pub search_open: bool,
    pub outline_open: bool,
    /// Share of the drawer's height each section takes while it is open.
    pub search_share: f32,
    pub outline_share: f32,
    /// The section whose divider is being dragged.
    pub splitting: Option<DrawerSection>,
}

impl Default for DrawerChrome {
    fn default() -> Self {
        Self {
            visible: false,
            width: crate::ui::theme::SIDEBAR_W,
            resizing: false,
            search_open: false,
            outline_open: false,
            search_share: crate::app::drawer_layout::DEFAULT_SHARE,
            outline_share: crate::app::drawer_layout::DEFAULT_SHARE,
            splitting: None,
        }
    }
}

#[derive(Clone, Default)]
pub struct ChromeState {
    pub toast: Option<crate::domain::notification::Toast>,
    pub toast_seq: u64,
    /// Interactive notifications; independent of the toast slot and of Output.
    pub notifications: crate::domain::notification_center::NotificationCenter,
    pub notification_ui: crate::app::notifications::Ui,
    pub welcome_hover: Option<usize>,
    pub workspace_home_hover: Option<usize>,
    pub encoding: Option<crate::app::encoding::Picker>,
    /// The folder the trust question is about. Set from what is still undecided,
    /// so it ends when the question is answered.
    pub trust_prompt: Option<std::path::PathBuf>,
    /// A declined folder the person asked to decide on again, from the title bar.
    pub trust_review: Option<std::path::PathBuf>,
    /// The project or manage menu, opened from the title bar or the status bar.
    pub menu: Option<crate::app::action_menu::Open>,
    /// The list a part of the title bar's path opened.
    pub path_menu: Option<crate::app::path_menu::PathMenu>,
    /// The actions for a part of the path, opened with the right button.
    pub path_context: Option<crate::app::path_context::PathContext>,
}

impl ChromeState {
    /// The folder the trust question is showing for: one nobody has decided on
    /// comes before one that is being looked at again.
    pub fn trust_question(&self) -> Option<&std::path::Path> {
        self.trust_prompt
            .as_deref()
            .or(self.trust_review.as_deref())
    }
}
