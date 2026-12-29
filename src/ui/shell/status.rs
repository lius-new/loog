//! The status bar: the manage button and the repository at the left with the
//! problem counts, and what there is to say about the file at the right.

use super::controls::{marked_face, quiet, styled_face};
use super::{Hit, Shell, StatusPart, STATUS_H};
use crate::domain::language::ResolvedLanguage;
use crate::features::git::types::{RepositorySnapshot, RepositoryState};
use crate::features::language_services_menu::State as ServiceState;
use crate::features::localization::{tr, tr_with};
use crate::ui::icons;
use crate::ui::kit::text_top;
use crate::ui::theme::c;
use loog_render::{Canvas, Color, Font, Rect};
use loog_ui::forms::{button_width, ButtonStyle, Size};
use loog_ui::icons::Icon;
use loog_ui::core::Ui;
use loog_ui::overlay::Side;

const SIZE: f32 = 10.0;
/// The bar's padding at both ends.
const PAD: f32 = 12.0;
/// Between two items.
const GAP: f32 = 10.0;
/// A control at the left end: its height and the size of its icon.
const CONTROL_H: f32 = 20.0;
const ICON: f32 = 12.0;
const PROBLEM_ICON: f32 = 14.0;

/// One item at the right end.
struct Item {
    text: String,
    ink: Color,
    bold: bool,
    icon: Option<(icondata::Icon, Color)>,
    /// The words open a list: the library's button, with a chevron after them.
    list: bool,
    hit: Option<Hit>,
}

impl Item {
    fn new(text: impl Into<String>, ink: Color) -> Item {
        Item { text: text.into(), ink, bold: false, icon: None, list: false, hit: None }
    }

    fn bold(mut self) -> Item {
        self.bold = true;
        self
    }

    fn opens(mut self, part: StatusPart) -> Item {
        self.hit = Some(Hit::Status(part));
        self
    }
}

fn operation(repository: &RepositorySnapshot) -> Option<String> {
    let label = match repository.repository_state {
        RepositoryState::MergeInProgress => tr("MERGING"),
        RepositoryState::RebaseInProgress => tr("REBASING"),
        RepositoryState::CherryPickInProgress => tr("CHERRY-PICKING"),
        RepositoryState::RevertInProgress => tr("REVERTING"),
        RepositoryState::Bisecting => tr("BISECTING"),
        RepositoryState::Normal | RepositoryState::DetachedHead | RepositoryState::UnbornBranch => {
            return None;
        }
    };
    Some(match repository.operation_step {
        Some((step, total)) => format!("{label} {step}/{total}"),
        None => label.to_owned(),
    })
}

fn language_ink(language: &ResolvedLanguage) -> Color {
    match language.name() {
        "csharp" => c().badge.csharp,
        "rust" => c().badge.rust,
        "typescript" => c().badge.typescript,
        "javascript" => c().badge.javascript,
        _ => c().text_muted,
    }
}

fn service_mark(state: ServiceState) -> (icondata::Icon, Color) {
    match state {
        ServiceState::Ready => (icondata::VsPassFilled, c().git.added),
        ServiceState::Working => (icondata::VsLoading, c().accent),
        ServiceState::Starting => (icondata::VsLoading, c().warning),
        ServiceState::Failed => (icondata::VsError, c().error),
        ServiceState::Idle | ServiceState::Stopped => (icondata::VsDebugStop, c().text_faint),
    }
}

fn picture_items(picture: &super::preview::PictureWords) -> Vec<Item> {
    let bytes = if picture.bytes < 1024 {
        format!("{} B", picture.bytes)
    } else {
        format!("{:.1} KB", picture.bytes as f64 / 1024.0)
    };
    let (width, height) = picture.size;
    let percent = format!("{:.0}%", picture.zoom * 100.0);
    let zoom = if picture.fitted { format!("{} · {percent}", tr("Fit")) } else { percent };
    let mut behind = Item::new("", c().text_muted).opens(StatusPart::Backdrop);
    behind.icon = Some((icondata::VsColorMode, c().text_muted));
    let mut zoom = Item::new(zoom, c().text_muted).opens(StatusPart::Zoom);
    zoom.list = true;
    vec![
        Item::new(format!("{width} × {height}   {bytes}"), c().text_muted),
        behind,
        zoom,
        Item::new(picture.format.clone(), c().text_muted),
    ]
}

/// The bar is set in the monospace face.
fn face(bold: bool) -> Font {
    Font { bold, ..Font::MONO }
}

fn measure(canvas: &mut Canvas<'_>, bold: bool, text: &str) -> f32 {
    canvas.font(face(bold), |canvas| canvas.text_width(SIZE, text))
}

/// The bar's button: the library's ghost one, at the bar's sizes.
fn style(ink: Color) -> ButtonStyle {
    ButtonStyle { size: Size::Xs, text: Some(SIZE), mark: Some(ICON), ink: Some(ink), ..quiet() }
}

/// How wide the words and the icon of a button are together.
fn content(canvas: &mut Canvas<'_>, bold: bool, label: &str, style: ButtonStyle) -> f32 {
    let mark = style.mark.unwrap_or(ICON);
    if label.is_empty() {
        mark
    } else {
        mark + style.gap.unwrap_or(6.0) + measure(canvas, bold, label)
    }
}

/// A button of the bar with an icon of the application's.
fn marked(canvas: &mut Canvas<'_>, ui: &mut Ui, area: Rect, bold: bool, label: &str, style: ButtonStyle, icon: icondata::Icon) {
    let size = style.mark.unwrap_or(ICON);
    canvas.font(face(bold), |canvas| {
        marked_face(canvas, ui, area, label, style, &|canvas, x, y, ink| {
            icons::draw(canvas, icon, x, y, size, ink);
        });
    });
}

fn words(canvas: &mut Canvas<'_>, x: f32, bar: Rect, ink: Color, bold: bool, text: &str) -> f32 {
    canvas.font(face(bold), |canvas| {
        canvas.text(x, text_top(bar, SIZE), SIZE, ink, text);
        canvas.text_width(SIZE, text)
    })
}

impl Shell {
    pub(super) fn draw_status(&mut self, canvas: &mut Canvas<'_>) {
        let bar = Rect::new(0.0, self.window.1 - STATUS_H, self.window.0, STATUS_H);
        canvas.fill(bar, c().sidebar);
        loog_ui::display::rule(canvas, Rect::new(0.0, bar.y, bar.w, 1.0), c().border);
        let mut left = self.draw_status_repository(canvas, bar);
        // A picture has no problems to count and no text to speak of.
        let picture = self.picture_in_front();
        if picture.is_none() {
            left = self.draw_status_problems(canvas, bar, left + GAP);
        }
        left += GAP;
        left += self.draw_clone_status(canvas, bar, left);

        let placed = super::widgets::place(&self.widgets.roots);
        left = self.draw_left_status_widgets(canvas, &placed.left_status, bar, left);
        let bell = self.draw_bell(canvas, bar);
        let after = self.draw_status_widgets(canvas, &placed.after_status, bar, bar.w - PAD - bell);
        let mut edge = self.draw_surface_status(canvas, bar, after);
        let items = match picture {
            Some(picture) => picture_items(&picture),
            None => self.status_items(),
        };
        for item in items.into_iter().rev() {
            edge = self.draw_status_item(canvas, bar, edge, item) - GAP;
        }
        edge = self.draw_status_widgets(canvas, &placed.before_status, bar, edge);
        self.draw_status_widgets(canvas, &placed.middle, bar, edge.max(left));
        self.draw_overlays(canvas, &placed.overlays);
        if let Some((origin, anchor, items)) = self.widgets.menu.take() {
            self.extension_menu(origin, anchor, &items);
            canvas.animate();
        }
    }

    /// The manage button, the branch and what there is to exchange with the
    /// remote. Returns where they end.
    fn draw_status_repository(&mut self, canvas: &mut Canvas<'_>, bar: Rect) -> f32 {
        let top = bar.y + (bar.h - CONTROL_H) / 2.0;
        let middle = bar.y + bar.h * 0.5;
        let manage = Rect::new(PAD, top, 24.0, CONTROL_H);
        marked(canvas, &mut self.controls.ui, manage, false, "", style(c().text_muted), icondata::VsSettingsGear);
        if self.language.services.as_ref().is_some_and(|services| services.needs_attention()) {
            canvas.round(Rect::new(manage.x + manage.w - 8.0, manage.y + 2.0, 6.0, 6.0), 3.0, c().warning);
        }
        self.hits.push(manage, Hit::Manage);
        let mut x = manage.x + manage.w + 4.0;

        let repository = self.git.repository();
        let dirty = !self.git.entries.is_empty();
        let (mut label, ink) = match self.branch() {
            Some(branch) if dirty => (format!("{branch}*"), c().warning),
            Some(branch) => (branch, c().text_muted),
            None => (tr("No Git").to_owned(), c().text_ghost),
        };
        if let Some(state) = repository.and_then(operation) {
            label = format!("{label} {state}");
        }
        let branch = ButtonStyle { gap: Some(5.0), ..style(ink) };
        let area = Rect::new(x, top, content(canvas, false, &label, branch) + 12.0, CONTROL_H);
        if repository.is_some() {
            marked(canvas, &mut self.controls.ui, area, false, &label, branch, icondata::LuGitBranch);
            self.hits.push(area, Hit::Branch);
        } else {
            // Nothing to switch between: the words alone.
            icons::draw(canvas, icondata::LuGitBranch, x + 6.0 + ICON / 2.0, middle, ICON, ink);
            words(canvas, x + 6.0 + ICON + 5.0, bar, ink, false, &label);
        }
        x += area.w;

        let busy = self.git.busy;
        for (what, icon, count, name) in self.sync_offers() {
            let count = (count > 0).then(|| count.to_string()).unwrap_or_default();
            let ink = if busy { c().text_ghost } else { c().accent };
            let exchange = ButtonStyle { gap: Some(2.0), disabled: busy, ..style(ink) };
            let area = Rect::new(x + 2.0, top, content(canvas, false, &count, exchange) + 8.0, CONTROL_H);
            marked(canvas, &mut self.controls.ui, area, false, &count, exchange, icon);
            if !busy {
                self.hits.push(area, Hit::Sync(what));
            }
            let id = loog_ui::kit::place_id(area, 34);
            loog_ui::surfaces::tooltip(canvas, &mut self.controls.ui, id, area, Side::Top, name, "");
            x = area.x + area.w;
        }

        if busy {
            let message = match self.git.syncing {
                Some(super::Sync::Fetch) => tr("Fetching…"),
                Some(super::Sync::Pull) => tr("Pulling…"),
                Some(super::Sync::Push) => tr("Pushing…"),
                None => tr("Working…"),
            };
            loog_ui::display::turning(canvas, &self.controls.ui, x + 8.0 + ICON / 2.0, middle, 5.0, c().accent);
            x += 8.0 + ICON + 5.0;
            x += words(canvas, x, bar, c().text_dim, false, message);
        }
        x
    }

    /// Errors, warnings and information of the file in front, each of which
    /// shows or hides the Problems panel.
    fn draw_status_problems(&mut self, canvas: &mut Canvas<'_>, bar: Rect, mut x: f32) -> f32 {
        let (errors, warnings, infos) = self.problem_counts();
        for (at, (icon, count, ink)) in [
            (icondata::VsError, errors, c().error_text),
            (icondata::VsWarning, warnings, c().warning),
            (icondata::VsInfo, infos, c().accent),
        ]
        .into_iter()
        .enumerate()
        {
            if at > 0 {
                x += GAP;
            }
            let ink = if count > 0 { ink } else { c().text_faint };
            let text = count.to_string();
            let severity = ButtonStyle { mark: Some(PROBLEM_ICON), gap: Some(4.0), ..style(ink) };
            let wide = content(canvas, false, &text, severity);
            let area = Rect::new(x - 4.0, bar.y + 2.0, wide + 8.0, bar.h - 4.0);
            marked(canvas, &mut self.controls.ui, area, false, &text, severity, icon);
            self.hits.push(area, Hit::Problems);
            x += wide;
        }
        x
    }

    /// Draws one item ending at `right`; returns where it starts.
    fn draw_status_item(&mut self, canvas: &mut Canvas<'_>, bar: Rect, right: f32, item: Item) -> f32 {
        if item.list {
            return self.draw_status_list(canvas, bar, right, item);
        }
        let text = measure(canvas, item.bold, &item.text);
        let mark = match item.icon {
            Some(_) if item.text.is_empty() => ICON,
            Some(_) => ICON + 6.0,
            None => 0.0,
        };
        let x = right - text - mark;
        // A mark alone is the library's icon button.
        if let (true, Some((icon, ink)), Some(hit)) = (item.text.is_empty(), item.icon, item.hit) {
            let area = Rect::new(x - 4.0, bar.y + 2.0, mark + 8.0, bar.h - 4.0);
            let id = loog_ui::kit::place_id(area, 34);
            let name = tr("Preview Background");
            loog_ui::forms::icon_button(canvas, &mut self.controls.ui, id, area, name, false, |canvas, x, y, _| {
                icons::draw(canvas, icon, x, y, ICON, ink);
            });
            self.hits.push(area, hit);
            return x;
        }
        let Some(hit) = item.hit else {
            words(canvas, x + mark, bar, item.ink, item.bold, &item.text);
            return x;
        };
        let area = Rect::new(x - 5.0, bar.y + 2.0, text + mark + 10.0, bar.h - 4.0);
        match item.icon {
            Some((icon, ink)) => {
                let marked_style = ButtonStyle { icon_ink: Some(ink), ..style(item.ink) };
                marked(canvas, &mut self.controls.ui, area, item.bold, &item.text, marked_style, icon);
            }
            None => canvas.font(face(item.bold), |canvas| {
                styled_face(canvas, &mut self.controls.ui, area, &item.text, style(item.ink));
            }),
        }
        self.hits.push(area, hit);
        x
    }

    fn draw_status_list(&mut self, canvas: &mut Canvas<'_>, bar: Rect, right: f32, item: Item) -> f32 {
        let style = ButtonStyle { icon: Some(Icon::ChevronUp), trailing: true, ..style(item.ink) };
        let ui = &mut self.controls.ui;
        let area = canvas.font(face(item.bold), |canvas| {
            let wide = button_width(canvas, &item.text, style).min(bar.w);
            let area = Rect::new(right - wide, bar.y + 2.0, wide, bar.h - 4.0);
            styled_face(canvas, ui, area, &item.text, style);
            area
        });
        if let Some(hit) = item.hit {
            self.hits.push(area, hit);
        }
        area.x
    }

    /// What is said about the file in front, left to right.
    fn status_items(&mut self) -> Vec<Item> {
        let mut items = Vec::new();
        if let Some(state) = self.language_state() {
            let ink = match state {
                ServiceState::Failed => c().error,
                ServiceState::Starting | ServiceState::Working => c().text_muted,
                ServiceState::Ready => c().text_dim,
                ServiceState::Idle | ServiceState::Stopped => c().text_faint,
            };
            let text = tr_with("Language Services: {state}", &[("state", tr(state.label()))]);
            let mut item = Item::new(text, ink);
            item.bold = state == ServiceState::Failed;
            item.icon = Some(service_mark(state));
            item.hit = Some(Hit::Status(StatusPart::Services));
            items.push(item);
        }
        if !self.session.pending().is_empty() {
            let keys = crate::features::keys::chord::Keystroke::sequence_label(self.session.pending());
            items.push(Item::new(format!("{keys} …"), c().accent).bold());
        }
        let left_out = crate::infrastructure::language_packs::resources().query_problem_count();
        if left_out > 0 {
            let text = tr_with("{count} highlight queries left out", &[("count", &left_out.to_string())]);
            items.push(Item::new(text, c().warning).bold());
        }

        let pane = self.workspace.active_pane();
        let diff = self.diff_shown().is_some();
        let Some(meta) = self.workspace.active_meta() else {
            // With nothing open, only what every file starts with is left.
            if self.workspace.active().is_none() {
                items.push(Item::new(tr_with("Spaces: {size}", &[("size", "2")]), c().text_dim));
                items.push(Item::new("UTF-8", c().text_dim));
            }
            return items;
        };
        let language = meta.lang.clone();
        let read_only = meta.read_only;
        let document = self
            .workspace
            .active_document()
            .and_then(|id| self.workspace.core.documents.get(&id));
        if read_only {
            items.push(Item::new(tr("Read-Only"), c().accent).bold());
        }
        if document.is_some_and(|document| document.missing_on_disk) {
            items.push(Item::new(tr("Deleted on Disk — Save Recreates"), c().error).bold());
        }
        if let Some(editor) = self.workspace.active_editor() {
            let (row, column) = editor.line_col();
            let position = tr_with(
                "Ln {line}, Col {column}",
                &[("line", &(row + 1).to_string()), ("column", &(column + 1).to_string())],
            );
            items.push(Item::new(position, c().text_muted));
            let settings = self.editor_settings(pane);
            let indent = if settings.use_tabs {
                tr_with("Tabs: {size}", &[("size", &settings.tab_width.to_string())])
            } else {
                tr_with("Spaces: {size}", &[("size", &settings.indent_size.to_string())])
            };
            let ending = if editor.line_ending() == "\r\n" { "CRLF" } else { "LF" };
            let format = document.map(|document| document.format().label()).unwrap_or_default();
            items.push(Item::new(indent, c().text_dim).opens(StatusPart::Indent));
            items.push(Item::new(ending, c().text_dim).opens(StatusPart::LineEnding));
            items.push(Item::new(format.to_string(), c().text_dim).opens(StatusPart::Encoding));
        } else if diff {
            items.push(Item::new(tr("Text Diff"), c().text_dim));
        }
        if self.workspace.active_editor().is_some() || diff {
            let item = Item::new(language.badge().to_owned(), language_ink(&language));
            items.push(item.bold().opens(StatusPart::Language));
        }
        items
    }
}
