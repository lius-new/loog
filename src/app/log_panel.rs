//! The Output and Problems panels of the bottom dock.
//!
//! Output shows one channel of the [`LogHub`] at a time; Problems lists the
//! findings of open documents. Neither knows who wrote what: channels and
//! findings are data.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lgui::core::{
    CursorIcon, EventPolicy, IconStyle, LogicalKey, NamedKey, PointerButton, SemanticRole,
    Semantics, UiElement, UiEventKind, UiEventPayload, UiFocusHandle, UiId, WheelUnit, clip,
};
use lgui::prelude::{
    Color, Element, ShadowStyle, TextAlign, UiRect, VisualStyle, group, panel, text,
};

use super::context::AppContext;
use crate::features::language_service::diagnostics::Severity;
use crate::features::output::{self, ChannelId, ChannelInfo, Level};
use crate::features::problems::{self, FileProblems, Filter};
use crate::ui::components::input::{
    self, AccessInputOptions, InputBinding, InputState, InputStyle,
};
use crate::ui::terminal::header;
use crate::ui::terminal::state::PanelTab;
use crate::ui::{terminal::view, theme};

pub(crate) const ROW_H: f32 = 18.0;
const PAD_Y: f32 = 4.0;
/// Narrowest header that keeps every Output tool on the bar.
const FULL_TOOLS_W: f32 = 560.0;
const MENU_W: f32 = 232.0;
const MENU_PAD: f32 = 4.0;
const MENU_ITEM_H: f32 = 22.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Menu {
    Channels((f32, f32)),
    Level((f32, f32)),
    More((f32, f32)),
    /// The menu of a right-clicked problem, which `LogPanel::problem_menu` describes.
    Problem((f32, f32)),
}

/// What the menu of a problem copies.
#[derive(Clone, Debug, PartialEq)]
pub struct ProblemText {
    pub message: String,
    /// The message led by `path:line:column:`.
    pub located: String,
}

#[derive(Clone)]
pub struct LogPanel {
    pub channel: Option<ChannelId>,
    /// The lowest level the person chose; none lets each channel use its own default.
    pub min_level: Option<Level>,
    pub follow: bool,
    pub show_time: bool,
    pub find_open: bool,
    pub find: InputState,
    pub scroll: f32,
    pub severities: Filter,
    pub current_only: bool,
    pub collapsed: BTreeSet<PathBuf>,
    pub problems_scroll: f32,
    pub menu: Option<Menu>,
    /// The pointer is over the list, so its scrollbar shows more strongly.
    pub hovered: bool,
    /// Key of the menu or problems row under the pointer.
    pub row_hover: Option<String>,
    /// While the thumb is dragged: where in the thumb it was taken hold of.
    pub scrollbar_drag: Option<f32>,
    /// Text selected in the Output list.
    pub selection: Option<Selection>,
    /// The problem a `Menu::Problem` was opened for.
    pub problem_menu: Option<ProblemText>,
}

impl Default for LogPanel {
    fn default() -> Self {
        Self {
            channel: None,
            min_level: None,
            follow: true,
            show_time: true,
            find_open: false,
            find: InputState::default(),
            scroll: 0.0,
            severities: Filter::default(),
            current_only: false,
            collapsed: BTreeSet::new(),
            problems_scroll: 0.0,
            menu: None,
            hovered: false,
            row_hover: None,
            scrollbar_drag: None,
            selection: None,
            problem_menu: None,
        }
    }
}

impl LogPanel {
    /// The channel shown: the chosen one while it exists, else the first.
    pub fn shown(&self, channels: &[ChannelInfo]) -> Option<ChannelId> {
        self.channel
            .as_ref()
            .filter(|id| channels.iter().any(|c| &c.id == *id))
            .cloned()
            .or_else(|| channels.first().map(|c| c.id.clone()))
    }

    /// The lowest level shown for `shown`. Unless the person chose one, a
    /// channel of a process opens at everything, since what a process says on
    /// its own streams is what it is there to read; the others open at Info.
    pub fn level(&self, channels: &[ChannelInfo], shown: Option<&ChannelId>) -> Level {
        self.min_level.unwrap_or_else(|| {
            let process = shown
                .and_then(|id| channels.iter().find(|c| &c.id == id))
                .is_some_and(|c| c.group == output::Group::Process);
            if process { Level::Trace } else { Level::Info }
        })
    }

    /// The text rows are filtered by while the find box is open.
    pub fn needle(&self) -> &str {
        if self.find_open { self.find.text() } else { "" }
    }
}

/// Scroll offset to draw at, and the furthest it can go.
pub(crate) fn scroll_extent(rows: usize, height: f32, offset: f32, follow: bool) -> (f32, f32) {
    let max = (rows as f32 * ROW_H + PAD_Y * 2.0 - height).max(0.0);
    (if follow { max } else { offset.clamp(0.0, max) }, max)
}

fn level_color(level: Level) -> Color {
    let c = theme::c();
    match level {
        Level::Error => c.error_text,
        Level::Warn => c.warning,
        Level::Info => c.accent,
        Level::Debug | Level::Trace => c.text_faint,
    }
}

fn severity_color(severity: Severity) -> Color {
    let c = theme::c();
    match severity {
        Severity::Error => c.error_text,
        Severity::Warning => c.warning,
        Severity::Information => c.accent,
        Severity::Hint => c.text_faint,
    }
}

/// Registered icon key of a severity.
fn severity_icon(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "problem-error",
        Severity::Warning => "warning",
        Severity::Information | Severity::Hint => "info",
    }
}

/// A path as a person reads it: without Windows' `\\?\` prefix, forward
/// slashes, and relative to the open folder it is under.
pub(crate) fn readable_path(roots: &[PathBuf], path: &std::path::Path) -> String {
    let plain = |p: &std::path::Path| {
        let text = p.to_string_lossy().replace('\\', "/");
        text.strip_prefix("//?/")
            .map_or(text.clone(), str::to_owned)
    };
    let full = plain(path);
    for root in roots {
        let root = plain(root);
        let root = root.trim_end_matches('/');
        if let Some(rest) = full.strip_prefix(root).and_then(|r| r.strip_prefix('/')) {
            return rest.to_owned();
        }
    }
    full
}

// ---- Findings ---------------------------------------------------------------

/// Findings of every open document, most errors first.
pub(crate) fn collect(state: &AppContext) -> Vec<FileProblems> {
    let Some(services) = super::language_ui::services(state) else {
        return Vec::new();
    };
    let app = state.get();
    let current = super::language_ui::target(&app, app.workspace.active_pane())
        .and_then(|t| t.resource.local_path().map(std::path::Path::to_path_buf));
    let only_current = app.log_panel.current_only;
    let mut groups = Vec::new();
    for (id, doc) in &app.workspace.documents {
        let Some(path) = doc.meta.local_path() else {
            continue;
        };
        if !doc.is_text() || (only_current && current.as_deref() != Some(path)) {
            continue;
        }
        let Some(found) = services.results(path, &doc.stamp(*id)).diagnostics else {
            continue;
        };
        if found.is_empty() {
            continue;
        }
        let text = doc.buffer.text_snapshot();
        if let Some(file) = problems::file_problems(path.to_path_buf(), &text, &found) {
            groups.push(file);
        }
    }
    // Files that are not open are what the services found by themselves, such as
    // the output of a build; an open file shows its own document's findings.
    if !only_current {
        groups.extend(services.closed_problems(&open_files(&app)));
    }
    problems::order(&mut groups);
    groups
}

/// The path to open for a file a service named. An open document keeps its own
/// spelling, so the jump finds it instead of opening the file a second time;
/// otherwise the canonical path, which is how files are opened elsewhere.
fn open_spelling(state: &AppContext, path: &std::path::Path) -> PathBuf {
    let key = problems::file_key(path);
    let app = state.get();
    app.workspace
        .documents
        .values()
        .filter_map(|doc| doc.meta.local_path())
        .find(|path| problems::file_key(path) == key)
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned()))
}

/// Every open text document, by file key.
fn open_files(app: &super::state::AppState) -> BTreeSet<String> {
    app.workspace
        .documents
        .values()
        .filter(|doc| doc.is_text())
        .filter_map(|doc| doc.meta.local_path().map(problems::file_key))
        .collect()
}

/// Problems of every severity in the open documents and the files the services
/// found by themselves, without building any rows.
pub(crate) fn counts(state: &AppContext) -> problems::Counts {
    let mut counts = problems::Counts::default();
    let Some(services) = super::language_ui::services(state) else {
        return counts;
    };
    let app = state.get();
    for found in app
        .workspace
        .documents
        .iter()
        .filter(|(_, doc)| doc.is_text())
        .filter_map(|(id, doc)| {
            services
                .results(doc.meta.local_path()?, &doc.stamp(*id))
                .diagnostics
        })
    {
        for finding in found.iter() {
            counts.add(finding.severity);
        }
    }
    let closed = services.closed_counts(&open_files(&app));
    counts.errors += closed.errors;
    counts.warnings += closed.warnings;
    counts.infos += closed.infos;
    counts
}

enum Row {
    File {
        path: PathBuf,
        count: usize,
        collapsed: bool,
    },
    Item {
        path: PathBuf,
        problem: problems::Problem,
    },
}

fn rows(groups: &[FileProblems], collapsed: &BTreeSet<PathBuf>) -> Vec<Row> {
    let mut rows = Vec::new();
    for group in groups {
        let hidden = collapsed.contains(&group.path);
        rows.push(Row::File {
            path: group.path.clone(),
            count: group.items.len(),
            collapsed: hidden,
        });
        if !hidden {
            rows.extend(group.items.iter().map(|problem| Row::Item {
                path: group.path.clone(),
                problem: problem.clone(),
            }));
        }
    }
    rows
}

// ---- Dock ------------------------------------------------------------------

pub(crate) fn render(
    rect: UiRect,
    tab: PanelTab,
    state: AppContext,
    host: crate::app::terminal_view::DockHost,
    region: Option<crate::domain::application_layout::RegionId>,
    max_height: f32,
    // The editor area above the dock: where a jump reveals its target.
    editor: UiRect,
) -> Element {
    let crate::app::terminal_view::DockHost {
        terminal_tabs,
        editor_focus,
        terminal_focus,
        application,
    } = host;
    let bar = header::dock_rect(rect);
    let body = UiRect::new(rect.left, bar.bottom, rect.right, rect.bottom);
    let (binding, _, _) = super::terminal_view::binding(&state, &terminal_tabs, &application);
    let panel_state = state.get().log_panel;
    let (content, toolbar): (Element, Box<dyn FnOnce(UiRect) -> Element>) = if tab
        == PanelTab::Output
    {
        let channels = output::hub().channels();
        let shown = panel_state.shown(&channels);
        let content = output_body(body, &state, &panel_state, shown.clone(), &editor_focus);
        let tool_state = state.clone();
        (
            content,
            Box::new(move |free| {
                output_toolbar(free, bar, &tool_state, &panel_state, &channels, shown)
            }),
        )
    } else {
        let groups = collect(&state);
        let counts = problems::Counts::of(&groups);
        let content = problems_body(body, editor, &state, &editor_focus, &panel_state, &groups);
        let tool_state = state.clone();
        (
            content,
            Box::new(move |free| problems_toolbar(free, bar, &tool_state, &panel_state, counts)),
        )
    };
    let header = view::commits_header(
        rect,
        binding.clone(),
        terminal_focus,
        editor_focus,
        region.is_some(),
        toolbar,
    );
    let root = group(rect)
        .key("bottom-log-panel")
        .child(content)
        .child(header);
    if region.is_some() {
        root
    } else {
        view::resize_panel(root, rect, binding, max_height)
    }
}

// ---- Shared widgets ----------------------------------------------------------

mod output_view;
mod selection;
pub(crate) use self::selection::{Selection, has_selection, key_action};
#[cfg(test)]
mod tests;
pub(crate) use self::output_view::*;
mod problems_view;
use self::problems_view::*;
mod menu;
pub(crate) use self::menu::*;
