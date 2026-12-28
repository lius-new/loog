//! The Extensions page: one list that a search widens to the registry, and
//! beside it everything about the selected extension.

use super::controls::{inks};
use loog_ui::display::virtual_list;
use loog_ui::surfaces::choice;
use loog_ui::kit::Mark;
use loog_ui::forms::Variant;
use crate::features::localization::{tr, tr_dynamic, tr_with};
use super::preview::{draw_markdown, parse_markdown, Type};
use super::*;
use crate::features::markdown::content::Markup;
use crate::features::markdown::model::{ContentFormat, MarkdownDocument};
use crate::ui::extensions_binding::{Action, Block, Contribution, DetailTab, Entry, Frame};
use crate::ui::kit::{text_top, Field};
use loog_render::{Fit, Image, ImageStyle};
use std::collections::HashMap;
use std::rc::Rc;

const LIST_W: f32 = 300.0;
const ROW: f32 = 30.0;
/// A match from the registry says what it is under its name.
const TALL_ROW: f32 = 46.0;
const MATCHES: usize = 8;
const PAD: f32 = 24.0;
const ICON: f32 = 56.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ExtensionHit {
    Blank,
    Search,
    /// A place in the list as it was drawn last.
    Row(usize),
    Act(Action),
    Tab(DetailTab),
    Cancel,
    Import,
    Refresh,
    Reload,
}

#[derive(Default)]
pub(crate) struct ExtensionsPage {
    pub(crate) frame: Option<Frame>,
    pub(crate) search: Field,
    pub(crate) selected: Option<String>,
    /// The extension whose installation waits to be accepted.
    pub(crate) confirming: Option<String>,
    pub(crate) tab: DetailTab,
    /// The ids of the list, as it was drawn last.
    pub(crate) listed: Vec<String>,
    list_scroll: f32,
    detail_scroll: f32,
    /// The registry extension whose details were last asked for.
    asked: Option<String>,
    documents: HashMap<(String, DetailTab), (Markup, Rc<Result<MarkdownDocument, String>>)>,
    icons: HashMap<u64, Image>,
}

impl ExtensionsPage {
    pub(crate) fn entry(&self, id: &str) -> Option<&Entry> {
        let frame = self.frame.as_ref()?;
        frame.installed.iter().chain(&frame.available).find(|entry| entry.id == id)
    }

    /// The rows the search leaves: a heading above a group, or an extension and
    /// whether it is one from the registry.
    fn rows(&self) -> Vec<Result<(String, bool), &'static str>> {
        let Some(frame) = &self.frame else { return Vec::new() };
        let query = self.search.text().trim();
        let mut installed: Vec<&Entry> =
            frame.installed.iter().filter(|entry| query.is_empty() || entry.matches(query)).collect();
        installed.sort_by_key(|entry| entry.name.to_lowercase());
        let mut rows = Vec::new();
        if query.is_empty() {
            let (attention, rest): (Vec<_>, Vec<_>) =
                installed.into_iter().partition(|entry| entry.failed());
            if !attention.is_empty() {
                rows.push(Err(tr("Needs attention")));
                rows.extend(attention.iter().map(|entry| Ok((entry.id.clone(), false))));
                rows.push(Err(tr("Installed")));
            }
            rows.extend(rest.iter().map(|entry| Ok((entry.id.clone(), false))));
            return rows;
        }
        rows.extend(installed.iter().map(|entry| Ok((entry.id.clone(), false))));
        let found: Vec<&Entry> = frame.available.iter().filter(|entry| entry.matches(query)).collect();
        if !found.is_empty() {
            rows.push(Err(tr("Available")));
            rows.extend(found.iter().take(MATCHES).map(|entry| Ok((entry.id.clone(), true))));
            if found.len() > MATCHES {
                rows.push(Err(tr("Keep typing to narrow the list")));
            }
        }
        rows
    }
}

/// Text a table cell of Markdown can hold.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

/// The body of the chosen tab, written as Markdown unless it already is a
/// document.
fn body(entry: &Entry, tab: DetailTab) -> Markup {
    if let Some(document) = entry.documentation(tab) {
        return document.content.clone();
    }
    let mut out = String::new();
    match tab {
        DetailTab::Details => {
            for block in &entry.readme {
                match block {
                    Block::Heading(text) => out.push_str(&format!("## {text}\n\n")),
                    Block::Paragraph(text) => out.push_str(&format!("{text}\n\n")),
                    Block::Bullets(items) => {
                        items.iter().for_each(|item| out.push_str(&format!("- {item}\n")));
                        out.push('\n');
                    }
                    Block::Code(lines) => {
                        out.push_str(&format!("```\n{}\n```\n\n", lines.join("\n")));
                    }
                }
            }
        }
        DetailTab::Contributions => {
            for Contribution::Table(table) in &entry.contributions {
                out.push_str(&format!("### {}\n\n", tr_dynamic(&table.title)));
                let head: Vec<String> = table.head.iter().map(|text| tr_dynamic(text)).collect();
                out.push_str(&format!("| {} |\n|---|---|---|\n", head.join(" | ")));
                for row in &table.rows {
                    let cells: Vec<String> = row.iter().map(|text| cell(text)).collect();
                    out.push_str(&format!("| {} |\n", cells.join(" | ")));
                }
                if table.more > 0 {
                    let more = tr_with("{count} more.", &[("count", &table.more.to_string())]);
                    out.push_str(&format!("\n{more}\n"));
                }
                out.push('\n');
            }
        }
        DetailTab::Changelog => {
            for release in &entry.changelog {
                out.push_str(&format!(
                    "## {} {}\n\n{}\n\n",
                    release.version, release.date, release.notes
                ));
            }
        }
    }
    if out.is_empty() {
        out.push_str(tr("Nothing here."));
    }
    Markup::markdown(out)
}

impl Shell {
    /// A button ending at `right`; says where the one before it ends.
    fn page_button(
        &mut self,
        canvas: &mut Canvas<'_>,
        hit: Hit,
        (right, top): (f32, f32),
        label: &str,
        main: bool,
    ) -> f32 {
        let width = canvas.text_width(UI_SIZE, label) + 24.0;
        let r = Rect::new(right - width, top, width, 28.0);
        let variant = if main { Variant::Default } else { Variant::Secondary };
        self.control(canvas, r, label, variant, hit);
        r.x - 8.0
    }

    /// Reads what the page lists again, and what the application wants of it.
    pub(super) fn refresh_extensions(&mut self) {
        let Some(services) = &self.language.services else { return };
        let page = &mut self.pages.extensions;
        page.frame = services.extension_frame();
        let (confirming, selected, search) = services.extension_wishes();
        page.confirming = confirming;
        if let Some(selected) = selected {
            page.selected = Some(selected);
        }
        if !search.is_empty() {
            page.search.set(&search);
        }
    }

    pub(super) fn open_extensions(&mut self) {
        self.open_page(crate::app::workspace::AppPage::Extensions);
        if let Some(services) = &self.language.services {
            services.refresh_registry(false);
        }
        self.refresh_extensions();
    }

    pub(super) fn extensions_click(&mut self, hit: ExtensionHit) {
        let page = &mut self.pages.extensions;
        match hit {
            ExtensionHit::Blank | ExtensionHit::Search => return,
            ExtensionHit::Row(row) => {
                if let Some(id) = page.listed.get(row) {
                    page.selected = Some(id.clone());
                    page.tab = DetailTab::Details;
                    page.detail_scroll = 0.0;
                }
                return;
            }
            ExtensionHit::Tab(tab) => {
                page.tab = tab;
                page.detail_scroll = 0.0;
                return;
            }
            _ => {}
        }
        let selected = page.selected.clone();
        let Some(services) = &self.language.services else { return };
        match (hit, selected) {
            (ExtensionHit::Cancel, _) => services.cancel_install(),
            (ExtensionHit::Refresh, _) => services.refresh_registry(true),
            (ExtensionHit::Reload, _) => services.reload_extensions(),
            (ExtensionHit::Import, _) => {
                self.requests.push(Request::PickPaths {
                    tag: IMPORT_EXTENSION,
                    folder: false,
                    multiple: false,
                    filters: Vec::new(),
                });
                return;
            }
            (ExtensionHit::Act(action), Some(id)) => match action {
                Action::Enable => services.set_enabled(&id, true),
                Action::Disable => services.set_enabled(&id, false),
                Action::Reload => services.reload_extensions(),
                Action::Uninstall => services.uninstall(&id),
                Action::Install | Action::Update => services.install(&id),
                Action::Pin => services.set_pinned(&id, true),
                Action::Unpin => services.set_pinned(&id, false),
                Action::Rollback => services.roll_back(&id),
            },
            _ => return,
        }
        self.serve();
        self.refresh_extensions();
    }

    /// Moves the selection through the list.
    pub(super) fn extensions_step(&mut self, by: isize) {
        let page = &mut self.pages.extensions;
        if page.listed.is_empty() {
            return;
        }
        let at = page.listed.iter().position(|id| Some(id) == page.selected.as_ref());
        let next = at.map_or(0, |at| at as isize + by);
        let next = next.clamp(0, page.listed.len() as isize - 1) as usize;
        page.selected = Some(page.listed[next].clone());
        page.tab = DetailTab::Details;
        page.detail_scroll = 0.0;
    }

    pub(super) fn extensions_wheel(&mut self, x: f32, pane: PaneId, down: f32) -> bool {
        let Some(area) = self.pane_area_of(pane) else { return false };
        let page = &mut self.pages.extensions;
        let scroll = if x < area.x + LIST_W.min(area.w * 0.45) {
            &mut page.list_scroll
        } else {
            &mut page.detail_scroll
        };
        // The drawing keeps both within their contents.
        let next = (*scroll + down * ROW_H * 3.0).max(0.0);
        std::mem::replace(scroll, next) != next
    }

    pub(super) fn draw_extensions(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, area: Rect) {
        if self.pages.extensions.frame.is_none() {
            self.refresh_extensions();
        }
        let hit = move |hit| Hit::Extensions(pane, hit);
        self.hits.push(area, hit(ExtensionHit::Blank));
        let width = LIST_W.min(area.w * 0.45);
        let list = Rect::new(area.x, area.y, width, area.h);
        canvas.fill(list, c().sidebar);
        canvas.fill(Rect::new(list.x + list.w, list.y, 1.0, list.h), c().border);

        let search = Rect::new(list.x + 10.0, list.y + 10.0, list.w - 20.0, 30.0);
        let typing = self.page_typing(pane);
        self.pages.extensions.search.draw_box(canvas, &mut self.controls.ui, search, tr("Search extensions"), typing);
        self.hits.push(search, hit(ExtensionHit::Search));

        // The buttons stack upwards when their words do not fit on one line.
        let actions = [
            (tr("Install from File…"), ExtensionHit::Import),
            (tr("Refresh Catalog"), ExtensionHit::Refresh),
            (tr("Reload"), ExtensionHit::Reload),
        ];
        let widths = actions.map(|(label, _)| canvas.text_width(UI_SIZE, label) + 24.0);
        let room = list.w - 20.0;
        let (mut lines, mut used) = (1, 0.0);
        let placed = widths.map(|wide| {
            if used > 0.0 && used + wide > room {
                lines += 1;
                used = 0.0;
            }
            let at = (lines - 1, used);
            used += wide + 8.0;
            at
        });
        let tall = 12.0 + lines as f32 * 28.0 + (lines - 1) as f32 * 6.0;
        let foot = Rect::new(list.x, list.y + list.h - tall, list.w, tall);
        for ((label, what), (line, taken)) in actions.into_iter().zip(placed) {
            let right = foot.x + foot.w - 10.0 - taken;
            let top = foot.y + 6.0 + (lines - 1 - line) as f32 * 34.0;
            self.page_button(canvas, hit(what), (right, top), label, false);
        }

        let rows = self.pages.extensions.rows();
        let ids: Vec<String> =
            rows.iter().filter_map(|row| row.as_ref().ok().map(|(id, _)| id.clone())).collect();
        if self.pages.extensions.selected.as_ref().is_none_or(|id| !ids.contains(id)) {
            self.pages.extensions.selected = ids.first().cloned();
        }
        self.pages.extensions.listed = ids;
        let inside = Rect::new(list.x, search.y + search.h + 8.0, list.w, foot.y - search.y - search.h - 8.0);
        let height = |row: &Result<(String, bool), &str>| match row {
            Ok((_, true)) => TALL_ROW,
            _ => ROW,
        };
        let heights: Vec<f32> = rows.iter().map(height).collect();
        // Which extension each row is, the headings being none.
        let mut at = 0;
        let numbers: Vec<Option<usize>> = rows
            .iter()
            .map(|row| {
                row.as_ref().ok().map(|_| {
                    at += 1;
                    at - 1
                })
            })
            .collect();
        let (page, hits) = (&mut self.pages.extensions, &mut self.hits);
        let selected = page.selected.clone();
        let mark = |index: usize| {
            numbers[index]?;
            let (id, _) = rows[index].as_ref().ok()?;
            if selected.as_ref() == Some(id) {
                Some(Mark::Current)
            } else {
                None
            }
        };
        let o = loog_ui::display::List {
            area: inside,
            rows: loog_ui::display::Heights::Each(&heights),
            shape: loog_ui::display::Shape::Edge,
            scrollbar: true,
        };
        let mut scroll = page.list_scroll;
        let shown = virtual_list(canvas, &mut self.controls.ui, loog_ui::core::id("extensions_page-0"), o, &mut scroll, mark, |canvas, _, row| {
            let r = row.at;
            let (id, listed) = match &rows[row.index] {
                Err(heading) => {
                    canvas.text(r.x + 14.0, r.y + 10.0, 11.0, c().text_faint, heading);
                    return;
                }
                Ok((id, listed)) => (id, *listed),
            };
            let Some(entry) = page.entry(id).cloned() else { return };
            let icon = Rect::new(r.x + 12.0, r.y + 7.0, 16.0, 16.0);
            draw_icon(canvas, &mut page.icons, &entry, icon);
            let enabled = entry.installed.as_ref().is_none_or(|installed| installed.enabled);
            let color = if enabled { c().text } else { c().text_faint };
            canvas.text_fit(r.x + 36.0, r.y + 6.0, r.w - 62.0, UI_SIZE, color, &entry.name);
            // Only what is out of the ordinary is marked.
            if entry.failed() {
                canvas.text(r.x + r.w - 22.0, r.y + 6.0, UI_SIZE, c().error, "✕");
            } else if entry.installed.as_ref().is_some_and(|installed| installed.update.is_some()) {
                canvas.text(r.x + r.w - 22.0, r.y + 6.0, UI_SIZE, c().accent, "↑");
            }
            if listed {
                canvas.text_fit(r.x + 36.0, r.y + 25.0, r.w - 46.0, 11.0, c().text_dim, &entry.tagline);
            }
        });
        page.list_scroll = scroll;
        if page.frame.is_none() {
            canvas.text(inside.x + 14.0, inside.y + 6.0, UI_SIZE, c().text_muted, tr("Extensions are loading…"));
        }
        for row in shown {
            if let Some(number) = numbers[row.index] {
                hits.push(row.seen, hit(ExtensionHit::Row(number)));
            }
        }

        let detail = Rect::new(list.x + list.w + 1.0, area.y, area.w - list.w - 1.0, area.h);
        self.draw_extension(canvas, pane, detail);
    }

    fn draw_extension(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, area: Rect) {
        let hit = move |hit| Hit::Extensions(pane, hit);
        let page = &self.pages.extensions;
        let problem = page.frame.as_ref().and_then(|frame| frame.registry.problem.clone());
        let Some(entry) = page.selected.as_ref().and_then(|id| page.entry(id)).cloned() else {
            let note = problem.unwrap_or_else(|| tr("Search to find extensions to install").into());
            canvas.text(area.x + PAD, area.y + PAD, UI_SIZE, c().text_muted, &note);
            return;
        };
        let listed = page
            .frame
            .as_ref()
            .is_some_and(|frame| frame.available.iter().any(|other| other.id == entry.id));
        let installing = page
            .frame
            .as_ref()
            .is_some_and(|frame| frame.registry.installing.contains(&entry.id));
        let confirming = page.confirming.as_ref() == Some(&entry.id);
        let asks = page
            .frame
            .as_ref()
            .and_then(|frame| frame.asks.get(&entry.id))
            .cloned()
            .unwrap_or_default();
        let tab = page.tab;
        // A registry extension's readme and contents are fetched when looked at.
        if listed && page.asked.as_ref() != Some(&entry.id) {
            if let Some(services) = &self.language.services {
                services.load_details(&entry.id);
                self.pages.extensions.asked = Some(entry.id.clone());
            }
        }

        let (left, width) = (area.x + PAD, (area.w - PAD * 2.0).max(1.0));
        let icon = Rect::new(left, area.y + PAD, ICON, ICON);
        draw_icon(canvas, &mut self.pages.extensions.icons, &entry, icon);

        // What can be done, from the right of the header.
        let mut actions: Vec<(&str, Action, bool)> = Vec::new();
        match &entry.installed {
            None => {
                let label = if confirming { tr("Confirm Install") } else { tr("Install") };
                if !installing {
                    actions.push((label, Action::Install, true));
                }
            }
            Some(installed) => {
                if installed.update.is_some() && !installing {
                    let label = if confirming { tr("Confirm Update") } else { tr("Update") };
                    actions.push((label, Action::Update, true));
                }
                if entry.failed() {
                    actions.push((tr("Try again"), Action::Reload, false));
                }
                if installed.enabled {
                    actions.push((tr("Disable"), Action::Disable, false));
                } else {
                    actions.push((tr("Enable"), Action::Enable, true));
                }
                if !installed.bundled {
                    actions.push((tr("Uninstall"), Action::Uninstall, false));
                }
                if installed.previous.is_some() {
                    actions.push((tr("Roll Back"), Action::Rollback, false));
                }
                if installed.pinned {
                    actions.push((tr("Allow Updates"), Action::Unpin, false));
                }
            }
        }
        let mut right = area.x + area.w - PAD;
        for (label, action, main) in actions.into_iter().rev() {
            let target = hit(ExtensionHit::Act(action));
            right = self.page_button(canvas, target, (right, area.y + PAD), label, main);
        }
        if confirming {
            let target = hit(ExtensionHit::Cancel);
            right = self.page_button(canvas, target, (right, area.y + PAD), tr("Cancel"), false);
        }
        let named = (right - icon.x - ICON - 16.0).max(1.0);
        let x = icon.x + ICON + 16.0;
        canvas.text_fit(x, icon.y + 2.0, named, 20.0, c().text_bright, &entry.name);
        let state = match &entry.installed {
            _ if installing => tr("Installing…"),
            None => tr("Not installed"),
            Some(_) if entry.failed() => tr("Could not start"),
            Some(installed) if installed.enabled => tr("Enabled"),
            Some(_) => tr("Disabled"),
        };
        let line = format!("{}  {}  {state}", entry.publisher, entry.version);
        canvas.text_fit(x, icon.y + 32.0, width - ICON - 16.0, 12.0, c().text_dim, &line);

        let mut y = icon.y + ICON + 14.0;
        if !entry.tagline.is_empty() {
            canvas.text_fit(left, y, width, UI_SIZE, c().text_soft, &entry.tagline);
            y += 24.0;
        }
        if let Some(installed) = &entry.installed {
            let notice = installed
                .error
                .as_ref()
                .map(|notice| (notice, c().error))
                .or_else(|| installed.warning.as_ref().map(|notice| (notice, c().warning)));
            if let Some((notice, color)) = notice {
                canvas.text_fit(left, y, width, UI_SIZE, color, &notice.title);
                y += 20.0;
                canvas.text_fit(left, y, width, 12.0, c().text_muted, &notice.body);
                y += 22.0;
            }
            if let Some(update) = &installed.update {
                let note = format!(
                    "{}  {}",
                    tr_with("Update to {version}", &[("version", &update.version.to_string())]),
                    update.notes
                );
                canvas.text_fit(left, y, width, 12.0, c().text_muted, &note);
                y += 22.0;
            }
        }
        if confirming {
            canvas.text(left, y, UI_SIZE, c().warning, tr("Before installing, check what it will do:"));
            y += 22.0;
            for ask in &asks {
                canvas.text_fit(left + 12.0, y, width - 12.0, UI_SIZE, c().text, ask);
                y += 20.0;
            }
            y += 6.0;
        }

        y += 6.0;
        let count = entry.contribution_count();
        let contents = if count > 0 { format!("{} {count}", tr("Contributions")) } else { tr("Contributions").into() };
        let mut tab_right = left + width;
        for (of, label) in [(DetailTab::Changelog, tr("Changelog")), (DetailTab::Contributions, contents.as_str())] {
            let wide = canvas.text_width(UI_SIZE, label);
            tab_right -= wide;
            let r = Rect::new(tab_right, y, wide, 24.0);
            let one = loog_ui::surfaces::Choice { label, chosen: tab == of, ink: c().text_dim };
            choice(canvas, &mut self.controls.ui, &inks(), r, UI_SIZE, loog_ui::surfaces::Switcher::Words, &one, false);
            self.hits.push(r, hit(ExtensionHit::Tab(of)));
            tab_right -= 18.0;
        }
        let r = Rect::new(left, y, canvas.text_width(UI_SIZE, tr("Details")), 24.0);
        let chosen = tab == DetailTab::Details;
        let one = loog_ui::surfaces::Choice { label: tr("Details"), chosen, ink: c().text_dim };
        choice(canvas, &mut self.controls.ui, &inks(), r, UI_SIZE, loog_ui::surfaces::Switcher::Words, &one, false);
        self.hits.push(r, hit(ExtensionHit::Tab(DetailTab::Details)));
        y += 28.0;
        canvas.fill(Rect::new(left, y, width, 1.0), c().border);
        y += 1.0;

        // Who it is stays at the foot.
        let foot = area.y + area.h - 30.0;
        canvas.fill(Rect::new(left, foot, width, 1.0), c().border);
        let mut about = vec![entry.id.clone(), entry.categories.join(", ")];
        if let Some(installed) = &entry.installed {
            about.push(installed.location.clone());
        }
        about.retain(|part| !part.is_empty());
        canvas.text_fit(left, foot + 8.0, width, 11.0, c().text_faint, &about.join("   ·   "));

        let inside = Rect::new(area.x, y, area.w, (foot - y).max(0.0));
        let markup = body(&entry, tab);
        let key = (entry.id.clone(), tab);
        let parsed = match self.pages.extensions.documents.get(&key) {
            Some((of, parsed)) if *of == markup => parsed.clone(),
            _ => {
                let parsed = Rc::new(parse_markdown(markup.text.clone(), ContentFormat::Markdown));
                self.pages.extensions.documents.insert(key, (markup, parsed.clone()));
                parsed
            }
        };
        let scroll = self.pages.extensions.detail_scroll;
        let markdown = self.settings.markdown;
        let set = Type { body: UI_SIZE, leading: f32::from(markdown.line_height) * UI_SIZE / f32::from(markdown.font_size) };
        let code = &mut self.code;
        let mut height = 0.0;
        canvas.clip(inside, |canvas| {
            if let Ok(document) = parsed.as_ref() {
                let at = (left, inside.y + 12.0 - scroll, width.min(760.0));
                height = draw_markdown(canvas, code, document, at, set) + 24.0;
            }
        });
        let scroll = scroll.min((height - inside.h).max(0.0));
        self.pages.extensions.detail_scroll = self.controls.bar(canvas, "bar extension", inside, height, scroll);
    }
}

/// The extension's artwork, or its initial on a plain square.
fn draw_icon(canvas: &mut Canvas<'_>, icons: &mut HashMap<u64, Image>, entry: &Entry, r: Rect) {
    if let Some(art) = &entry.icon_image {
        let image = icons.entry(art.identity).or_insert_with(|| Image::encoded(art.bytes.to_vec()));
        let style = ImageStyle { fit: Fit::Contain, radius: 0.0, tint: Color::WHITE };
        canvas.image(r, image, style);
        return;
    }
    canvas.round(r, 3.0, c().surface);
    let initial: String = entry.name.chars().take(1).collect();
    let size = r.h * 0.55;
    let wide = canvas.text_width(size, &initial);
    canvas.text(r.x + (r.w - wide) * 0.5, text_top(r, size), size, c().text_muted, &initial);
}
