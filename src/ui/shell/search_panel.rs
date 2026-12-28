//! The search section of the sidebar, under the file tree.

use super::super::icons;
use super::super::kit::text_top;
use super::super::search::{Row, MATCH_ROW};
use super::super::theme::c;
use super::panels::draw_field_marked;
use super::*;
use crate::features::localization::{tr, tr_with};
use crate::features::search::model::SearchKey;
use crate::features::search::{BufferSnapshot, FileMatches, Request};
use loog_render::{Key, Modifiers};
use loog_ui::core::id;
use loog_ui::display::{
    excerpt_row, fold_progress, folding, folding_within, heading_row, opened, section_bar, separator, virtual_list,
    Excerpt, Heading, Heights, List, Shape,
};
use loog_ui::forms::icon_button;
use loog_ui::kit::{disclosure_of, hot, Mark};
use std::path::Path;

const HEAD: f32 = 24.0;
const FIELD: f32 = 24.0;
/// The tree never shrinks below this while the section is open.
const MIN_TREE: f32 = 88.0;
/// The open section keeps room for its fields and a few rows.
const MIN_BODY: f32 = 66.0;
const META: f32 = 10.0;

/// What of the section a press lands on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SearchTool {
    Split,
    Refresh,
    Clear,
    Replace,
    Filters,
    ResetFilters,
    Include,
    Exclude,
    CollapseAll,
    Details,
    Thumb,
    /// The button of the chosen match's row.
    ReplaceMatch(usize),
}

impl Shell {
    /// How much of a sidebar `height` tall the section takes, its bar included.
    pub(super) fn search_section(&mut self, height: f32) -> f32 {
        let room = (height - MIN_TREE - HEAD).max(0.0);
        let body = (height * self.search.share - HEAD).max(MIN_BODY).min(room).floor();
        let p = opened(&mut self.controls.ui, id("search-open"), self.side == Side::Search);
        HEAD + (body * p).round()
    }

    /// The divider above the open section follows the pointer.
    pub(super) fn drag_search(&mut self, y: f32) {
        let height = self.window.1 - TITLE_H - STATUS_H;
        if height > 0.0 {
            let bottom = self.window.1 - STATUS_H;
            self.search.share = ((bottom - y) / height).clamp((HEAD + MIN_BODY) / height, 1.0);
        }
    }

    pub(super) fn open_search(&mut self) {
        let selected = self
            .workspace
            .active_editor()
            .and_then(|editor| editor.selected_text())
            .filter(|text| !text.contains('\n'))
            .map(str::to_owned);
        self.sidebar = true;
        self.side = Side::Search;
        self.focus = Focus::Query;
        if let Some(text) = selected {
            self.search.query.set(&text);
            self.run_search();
        }
        self.search.query.edit.select_all();
    }

    /// Searches, unless what the fields, the folders and the unsaved text say
    /// is what was last searched.
    pub(super) fn run_search(&mut self) {
        let roots: Vec<_> = self.explorer.roots().to_vec();
        let inside = |path: &Path| roots.iter().any(|root| path.starts_with(root));
        // Unsaved text is searched as it stands in the window.
        let unsaved: Vec<_> = self
            .workspace
            .core
            .documents
            .values()
            .filter(|document| document.is_dirty() && !document.buffer.is_file_backed())
            .filter(|document| document.meta.local_path().is_some_and(inside))
            .collect();
        let mut versions: Vec<_> = unsaved
            .iter()
            .filter_map(|document| {
                let path = document.meta.local_path()?.to_path_buf();
                Some((loog_workspace_api::ResourceRef::from(&path), document.buffer.version()))
            })
            .collect();
        versions.sort();
        let key = SearchKey {
            spec: self.search.spec(),
            roots: roots.iter().map(loog_workspace_api::ResourceRef::from).collect(),
            scopes: Vec::new(),
            versions,
            composing: [&self.search.query, &self.search.include, &self.search.exclude]
                .iter()
                .any(|field| !field.composing.is_empty()),
            refresh: self.search.refresh,
        };
        if !self.search.stale(&key) {
            return;
        }
        let buffers = unsaved
            .iter()
            .filter_map(|document| {
                Some(BufferSnapshot {
                    path: document.meta.local_path()?.to_path_buf(),
                    text: document.buffer.text_snapshot(),
                    version: document.buffer.version(),
                    pieces: None,
                })
            })
            .collect();
        let request = Request { spec: key.spec.clone(), roots, buffers };
        self.search.start(key, request, self.waker.clone());
    }

    pub(super) fn search_again(&mut self) {
        self.search.refresh += 1;
        self.run_search();
    }

    /// Enter in a field. Typing already searches, so only a search that was
    /// stopped starts over.
    fn submit_search(&mut self) {
        if self.search.model.status().cancelled {
            self.search.refresh += 1;
        }
        self.run_search();
    }

    pub(super) fn toggle_search_option(&mut self, index: usize) {
        let options = &mut self.search.options;
        match index {
            0 => options.case_sensitive = !options.case_sensitive,
            1 => options.whole_word = !options.whole_word,
            _ => options.regex = !options.regex,
        }
        self.run_search();
    }

    pub(super) fn toggle_search_filters(&mut self) {
        self.search.filters_open = !self.search.filters_open;
        if !self.search.filters_open && matches!(self.focus, Focus::SearchInclude | Focus::SearchExclude) {
            self.focus = Focus::Query;
        }
    }

    /// Moves to the next or previous match and shows it, keeping the keys on
    /// the list.
    pub(super) fn search_step(&mut self, by: isize) {
        if let Some(row) = self.search.step(by) {
            self.open_result(row, OpenMode::Preview);
            self.focus = Focus::Results;
        }
    }

    pub(super) fn open_result(&mut self, row: usize, mode: OpenMode) {
        let Some((path, range)) = self.search.target(row) else { return };
        self.search.choose(row);
        self.open_path(path, mode);
        if let Some(range) = range {
            self.select_range(range);
        }
    }

    pub(super) fn open_selected(&mut self) {
        if let Some(row) = self.search.chosen() {
            self.open_result(row, OpenMode::Permanent);
            self.focus = Focus::Text;
        }
    }

    /// A press on a row: a file folds, a match is shown, twice to keep it.
    pub(super) fn press_result(&mut self, row: usize, clicks: u8) {
        match self.search.rows.get(row) {
            Some(&Row::File(file)) => {
                self.search.toggle_file(file);
                self.focus = Focus::Results;
            }
            Some(Row::Match(..)) => {
                let mode = if clicks >= 2 { OpenMode::Permanent } else { OpenMode::Preview };
                self.open_result(row, mode);
                self.focus = if clicks < 2 { Focus::Results } else { Focus::Text };
            }
            None => {}
        }
    }

    pub(super) fn press_search_tool(&mut self, tool: SearchTool) {
        match tool {
            SearchTool::Split => self.drag = Some(Drag::SearchSplit),
            SearchTool::Refresh => {
                if !self.search.halt() {
                    self.search_again();
                }
            }
            SearchTool::Clear => {
                self.search.clear();
                self.focus = Focus::Query;
            }
            SearchTool::Replace => {
                self.search.replace_open = !self.search.replace_open;
                if self.search.replace_open {
                    self.focus = Focus::SearchReplace;
                } else if self.focus == Focus::SearchReplace {
                    self.focus = Focus::Query;
                }
            }
            SearchTool::Filters => self.toggle_search_filters(),
            SearchTool::ResetFilters => {
                self.search.include.set("");
                self.search.exclude.set("");
                self.run_search();
            }
            SearchTool::Include => self.focus = Focus::SearchInclude,
            SearchTool::Exclude => self.focus = Focus::SearchExclude,
            SearchTool::CollapseAll => self.search.toggle_all(),
            SearchTool::Details => self.search.details_open = !self.search.details_open,
            SearchTool::Thumb => {}
            SearchTool::ReplaceMatch(row) => self.replace_match(row),
        }
    }

    /// The keys of the section that the keymap does not bind.
    pub(super) fn search_key(&mut self, key: Key, mods: Modifiers) -> bool {
        // Those it binds come first, so that the rest edit the field.
        let bound = matches!(key, Key::Up | Key::Down | Key::Escape | Key::Enter) || mods.alt || mods.command();
        if bound && super::super::keys::pressed(key, mods).is_some_and(|stroke| self.stroke(stroke)) {
            return true;
        }
        match (self.focus, key) {
            (Focus::Query | Focus::SearchInclude | Focus::SearchExclude, Key::Enter) => self.submit_search(),
            (Focus::SearchReplace, Key::Enter) => {
                if let Some(row) = self.search.chosen() {
                    self.replace_match(row);
                }
            }
            (Focus::Results, _) => return false,
            (focus, Key::Tab) => {
                let mut order = vec![Focus::Query];
                if self.search.replace_open {
                    order.push(Focus::SearchReplace);
                }
                if self.search.filters_open {
                    order.extend([Focus::SearchInclude, Focus::SearchExclude]);
                }
                let at = order.iter().position(|&one| one == focus).unwrap_or(0);
                let by = if mods.shift { order.len() - 1 } else { 1 };
                self.focus = order[(at + by) % order.len()];
            }
            _ => return false,
        }
        true
    }

    /// The wheel over the list.
    pub(super) fn scroll_search(&mut self, by: f32) -> bool {
        let total: f32 = self.search.rows.iter().map(|row| row.height()).sum();
        let most = (total - self.search.viewport).max(0.0);
        let next = (self.search.scroll + by * MATCH_ROW * 3.0).clamp(0.0, most);
        std::mem::replace(&mut self.search.scroll, next) != next
    }

    /// The section's bar at the top of `area`, and what is under it when open.
    pub(super) fn draw_search_section(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        let open = self.side == Side::Search;
        let head = Rect::new(area.x, area.y, area.w, HEAD);
        separator(canvas, &mut self.controls.ui, id("search-rule"), Rect::new(area.x, area.y, area.w, 1.0));
        let text = !self.search.query.text().is_empty();
        let folder = !self.explorer.roots().is_empty();
        let buttons = open && area.w >= 200.0 && text;
        let target = Rect::new(head.x, head.y, head.w - if buttons { 64.0 } else { 0.0 }, HEAD);
        let status = self.search.model.status();
        let (running, failed, matches) = (status.running, status.error.is_some(), status.results.matches);
        let figure = if open && text && folder && !failed && matches > 0 { grouped(matches) } else { String::new() };
        let bar = id("search-section");
        section_bar(canvas, &mut self.controls.ui, bar, target, tr("Search"), &figure, UI_SIZE, open);
        self.hits.push(target, Hit::SideTab(Side::Search));
        if open {
            if buttons {
                let (ui, hits) = (&mut self.controls.ui, &mut self.hits);
                if running || !failed && folder {
                    let (icon, label) = if running {
                        (icondata::VsDebugStop, tr("Stop search"))
                    } else {
                        (icondata::VsRefresh, tr("Refresh search"))
                    };
                    let r = Rect::new(head.w - 56.0, head.y + 2.0, 22.0, 20.0);
                    tool_button(canvas, ui, hits, r, icon, label, false, Hit::SearchTool(SearchTool::Refresh));
                }
                let r = Rect::new(head.w - 30.0, head.y + 2.0, 22.0, 20.0);
                tool_button(canvas, ui, hits, r, icondata::VsClearAll, tr("Clear search"), false, Hit::SearchTool(SearchTool::Clear));
            }
        }
        // Opening or shutting, the body is laid out whole and shows as far as
        // the section has come.
        let full = {
            let height = self.window.1 - TITLE_H - STATUS_H;
            let room = (height - MIN_TREE - HEAD).max(0.0);
            (height * self.search.share - HEAD).max(MIN_BODY).min(room).floor()
        };
        if area.h <= HEAD {
            return;
        }
        let taken = self.hits.len();
        let was = self.controls.ui.look_only(!open);
        let body = Rect::new(area.x, area.y + HEAD, area.w, full);
        canvas.clip(area, |canvas| self.draw_search_body(canvas, body));
        self.controls.ui.look_only(was);
        if open {
            self.hits.cut_below(taken, area.y + area.h);
        } else {
            self.hits.truncate(taken);
        }
    }

    fn draw_search_body(&mut self, canvas: &mut Canvas<'_>, body: Rect) {
        // The divider above the section is dragged to size it.
        self.hits.push(Rect::new(body.x, body.y - HEAD - 3.0, body.w, 6.0), Hit::SearchTool(SearchTool::Split));
        self.run_search();

        let status = self.search.model.status();
        let (running, cancelled, error) = (status.running, status.cancelled, status.error.clone());

        self.hits.push(body, Hit::SearchArea);
        let footer = self.search_footer(true);
        let bottom = body.y + body.h - footer;
        // A short sidebar clips the controls rather than spilling over.
        let mut top = body.y + 8.0;
        let taken = self.hits.len();
        canvas.clip(body, |canvas| {
            top = self.draw_search_fields(canvas, body, top);
            top = self.draw_search_status(canvas, body, top, running, cancelled, error.as_deref());
        });
        self.hits.cut_below(taken, body.y + body.h);
        let list = Rect::new(body.x, (top + 2.0).min(bottom), body.w, (bottom - top - 2.0).max(0.0));
        self.draw_results(canvas, list, running, cancelled, error.is_some());
        if footer > 0.0 && bottom >= list.y {
            self.draw_search_footer(canvas, Rect::new(body.x, bottom, body.w, footer));
        }
    }

    /// The query, the replacement and the filters; where they end.
    fn draw_search_fields(&mut self, canvas: &mut Canvas<'_>, area: Rect, mut top: f32) -> f32 {
        let (left, right) = (area.x + 12.0, (area.x + area.w - 12.0).max(area.x + 12.0));
        let error = self.search.model.status().error.is_some();

        let side = self.search.options;
        // The arrow before the query opens the replacement under it.
        let arrow = Rect::new(left - 2.0, top, 18.0, FIELD);
        hot(&mut self.controls.ui, id("search-replace-toggle"), tr("Toggle replace"), arrow);
        let turned = Rect::new(left - 1.0, top + FIELD * 0.5 - 8.0, 16.0, 16.0);
        let ink = c().text_dim;
        disclosure_of(canvas, &mut self.controls.ui, id("search-replace-arrow"), turned, 14.0, ink, self.search.replace_open);
        self.hits.push(arrow, Hit::SearchTool(SearchTool::Replace));

        let query = Rect::new(left + 18.0, top, right - left - 18.0, FIELD);
        let options = query.w >= 132.0;
        let room = if options { 82.0 } else { 0.0 };
        let text = Rect::new(query.x, query.y, query.w - room, query.h);
        draw_field_marked(canvas, &mut self.controls.ui, &self.search.query, query, text, tr("Search"), self.focus == Focus::Query, error);
        self.hits.push(text, Hit::SearchField);
        if options {
            let on = [side.case_sensitive, side.whole_word, side.regex];
            let toggles = [
                (icondata::VsCaseSensitive, tr("Match case (Alt+C)")),
                (icondata::VsWholeWord, tr("Match whole word (Alt+W)")),
                (icondata::VsRegex, tr("Use regular expression (Alt+R)")),
            ];
            for (index, (icon, label)) in toggles.into_iter().enumerate() {
                let r = Rect::new(query.x + query.w - 82.0 + index as f32 * 26.0, top + 2.0, 24.0, FIELD - 4.0);
                tool_button(canvas, &mut self.controls.ui, &mut self.hits, r, icon, label, on[index], Hit::SearchOption(index));
            }
        }
        top += FIELD;

        // The replacement and, further down, the filters unfold.
        let open = self.search.replace_open;
        let block = Rect::new(left, top, right - left, FIELD + 4.0);
        let taken = self.hits.len();
        let (search, hits, focus) = (&self.search, &mut self.hits, self.focus);
        top += folding(canvas, &mut self.controls.ui, id("search-replace"), open, block, |canvas, ui| {
            let field = Rect::new(left + 18.0, block.y + 4.0, query.w, FIELD);
            let status = search.model.status();
            let ready = !status.running && status.error.is_none() && status.results.matches > 0;
            let text = Rect::new(field.x, field.y, field.w - if ready { 28.0 } else { 0.0 }, field.h);
            draw_field_marked(canvas, ui, &search.replacement, field, text, tr("Replace"), focus == Focus::SearchReplace, false);
            hits.push(text, Hit::SearchReplaceField);
            if ready {
                let r = Rect::new(field.x + field.w - 26.0, field.y + 2.0, 24.0, FIELD - 4.0);
                tool_button(canvas, ui, hits, r, icondata::VsReplaceAll, tr("Replace all"), false, Hit::SearchReplaceAll);
            }
        });
        if !open {
            self.hits.truncate(taken);
        }

        // The filters are behind a button under the query, with another to
        // clear them while any is set.
        let filtering = !self.search.include.text().trim().is_empty() || !self.search.exclude.text().trim().is_empty();
        let more = Rect::new(right - 24.0, top + 1.0, 24.0, 22.0);
        let (ui, hits) = (&mut self.controls.ui, &mut self.hits);
        tool_button(canvas, ui, hits, more, icondata::VsEllipsis, tr("Filters"), false, Hit::SearchTool(SearchTool::Filters));
        if filtering {
            let reset = Rect::new(right - 50.0, top + 1.0, 24.0, 22.0);
            tool_button(canvas, ui, hits, reset, icondata::VsClearAll, tr("Reset filters"), false, Hit::SearchTool(SearchTool::ResetFilters));
        }
        top += 24.0;
        let open = self.search.filters_open;
        // Two labelled fields and the rule under them.
        let block = Rect::new(left, top, right - left, (15.0 + FIELD + 8.0) * 2.0 + 5.0);
        let taken = self.hits.len();
        let (search, hits, keys) = (&self.search, &mut self.hits, self.focus);
        top += folding(canvas, &mut self.controls.ui, id("search-filters"), open, block, |canvas, ui| {
            let mut top = block.y;
            let fields = [
                (tr("Files to include"), "src/**, *.rs", &search.include, Focus::SearchInclude, SearchTool::Include),
                (tr("Files to exclude"), "target/**, *.lock", &search.exclude, Focus::SearchExclude, SearchTool::Exclude),
            ];
            for (name, placeholder, typed, focus, tool) in fields {
                let line = Rect::new(left + 18.0, top, query.w, 14.0);
                loog_ui::kit::label(canvas, ui, line, META, c().text_soft, name);
                top += 15.0;
                let field = Rect::new(left + 18.0, top, query.w, FIELD);
                draw_field_marked(canvas, ui, typed, field, field, placeholder, keys == focus, false);
                hits.push(field, Hit::SearchTool(tool));
                top += FIELD + 8.0;
            }
            separator(canvas, ui, id("search-filters-rule"), Rect::new(left, top, right - left, 1.0));
        });
        if !open {
            self.hits.truncate(taken);
        }
        top
    }

    /// The error or how much was found.
    fn draw_search_status(
        &mut self,
        canvas: &mut Canvas<'_>,
        area: Rect,
        mut top: f32,
        running: bool,
        cancelled: bool,
        error: Option<&str>,
    ) -> f32 {
        let (left, right) = (area.x + 12.0, area.x + area.w - 12.0);
        if let Some(error) = error {
            let line = Rect::new(left, top, right - left, 26.0);
            let said = error.lines().last().unwrap_or(error);
            canvas.text_fit(line.x, text_top(line, META + 1.0), line.w, META + 1.0, c().error, said);
            return top + 26.0;
        }
        if self.search.query.text().is_empty() || self.explorer.roots().is_empty() {
            return top;
        }
        let results = self.search.results().clone();
        let prefix = if running {
            tr("Searching… ")
        } else if cancelled {
            tr("Stopped · ")
        } else {
            ""
        };
        let (matches, files) = (grouped(results.matches), grouped(results.files.len()));
        let found = if area.w <= 260.0 {
            let one = if results.matches == 1 { tr("{matches} result") } else { tr("{matches} results") };
            one.replace("{matches}", &matches)
        } else {
            let form = match (results.matches == 1, results.files.len() == 1) {
                (true, _) => tr("{matches} result in {files} file"),
                (false, true) => tr("{matches} results in {files} file"),
                (false, false) => tr("{matches} results in {files} files"),
            };
            form.replace("{matches}", &matches).replace("{files}", &files)
        };
        let line = Rect::new(left, top, (right - 28.0 - left).max(0.0), 28.0);
        canvas.text_fit(line.x, text_top(line, META + 1.0), line.w, META + 1.0, c().text_soft, &format!("{prefix}{found}"));
        if !results.files.is_empty() {
            let r = Rect::new(right - 24.0, top + 3.0, 24.0, 22.0);
            let label = tr("Collapse or expand all results");
            tool_button(canvas, &mut self.controls.ui, &mut self.hits, r, icondata::VsCollapseAll, label, false, Hit::SearchTool(SearchTool::CollapseAll));
        }
        top += 28.0;
        if results.limit_hit {
            let line = Rect::new(left, top, right - left, 22.0);
            let said = tr("Result limit reached. Narrow your search.");
            canvas.text_fit(line.x, text_top(line, META), line.w, META, c().warning, said);
            top += 22.0;
        }
        top
    }

    fn draw_results(&mut self, canvas: &mut Canvas<'_>, area: Rect, running: bool, cancelled: bool, failed: bool) {
        self.search.viewport = area.h;
        // A file opening or closing shows part of the way.
        let turning = self.search.turning().map(|(first, count, path, closing)| {
            let name = id(&format!("search fold {closing} {}", path.context_key()));
            (first, count, closing, fold_progress(&mut self.controls.ui, name, closing))
        });
        let turning = match turning {
            Some((.., closing, p)) if p == if closing { 0.0 } else { 1.0 } => {
                self.search.settle();
                None
            }
            turning => turning.map(|(first, count, _, p)| (first, count, p)),
        };
        let results = self.search.results().clone();
        if results.matches == 0 {
            let said = if self.explorer.roots().is_empty() {
                tr("Open a folder to search.")
            } else if failed || self.search.query.text().is_empty() {
                ""
            } else if running {
                tr("Searching workspace…")
            } else if cancelled {
                tr("Search stopped.")
            } else if results.complete {
                tr("No results found.")
            } else {
                ""
            };
            let line = Rect::new(area.x + 16.0, area.y + 7.0, (area.w - 32.0).max(0.0), 24.0);
            if area.h >= 24.0 {
                canvas.text_fit(line.x, text_top(line, META + 1.0), line.w, META + 1.0, c().text_soft, said);
            }
            return;
        }
        let heights: Vec<f32> = self.search.rows.iter().map(|row| row.height()).collect();
        let chosen = self.search.chosen();
        let replacing = self.search.replace_open;
        let roots = self.explorer.roots().to_vec();
        let rows = &self.search.rows;
        let search = &self.search;
        let mut scroll = self.search.scroll;
        let mut buttons = Vec::new();
        let mut shown = Vec::new();
        let ui = &mut self.controls.ui;
        let mut draw = |canvas: &mut Canvas<'_>, below: f32| {
            buttons.clear();
            let list = List {
                area: Rect::new(area.x, area.y, area.w, area.h + below),
                rows: Heights::Each(&heights),
                shape: Shape::Edge,
                scrollbar: turning.is_none(),
            };
            let mark = |index| (chosen == Some(index)).then_some(Mark::Selected);
            shown = virtual_list(canvas, ui, id("search-results"), list, &mut scroll, mark, |canvas, ui, row| {
                let r = row.at;
                match rows[row.index] {
                    Row::File(file) => {
                        let matches = &results.files[file];
                        let turning = format!("search-file {}", matches.path.context_key());
                        let name = matches.name();
                        let folder = folder_of(matches, &roots);
                        let count = grouped(matches.matches.len());
                        let heading = Heading { name: &name, detail: &folder, count: &count, open: search.expanded(file) };
                        heading_row(canvas, ui, id(&turning), r, heading, |canvas, x, y| {
                            icons::file(canvas, &name, x, y, 14.0, c().text_soft);
                        });
                    }
                    Row::Match(file, at) => {
                        let found = &results.files[file].matches[at];
                        let selected = chosen == Some(row.index);
                        // Only the chosen row offers it, so the other previews
                        // keep their width.
                        let button = (selected && replacing)
                            .then(|| Rect::new(r.x + r.w - 34.0, r.y + 1.0, 22.0, MATCH_ROW - 2.0));
                        let number = (found.line + 1).to_string();
                        let excerpt = Excerpt {
                            number: &number,
                            text: &found.preview,
                            found: found.highlight.clone(),
                            lit: c().highlight(),
                            chosen: selected,
                            reserve: button.map_or(10.0, |button| r.x + r.w - button.x + 2.0),
                        };
                        excerpt_row(canvas, ui, r, excerpt);
                        if let Some(button) = button {
                            buttons.push((row.index, button));
                        }
                    }
                }
            });
        };
        match turning {
            Some((first, count, p)) => {
                let above: f32 = heights[..first].iter().sum();
                let block: f32 = heights[first..first + count].iter().sum();
                let top = area.y + above - self.search.scroll;
                folding_within(canvas, area, top, block, p, draw);
            }
            None => draw(canvas, 0.0),
        }
        self.search.scroll = scroll;
        // Rows part of the way are not where they are pressed.
        if turning.is_none() {
            for row in &shown {
                self.hits.push(row.seen, Hit::SearchRow(row.index));
            }
        } else {
            buttons.clear();
        }
        for (row, r) in buttons {
            if r.y >= area.y && r.y + r.h <= area.y + area.h {
                let hit = Hit::SearchTool(SearchTool::ReplaceMatch(row));
                tool_button(canvas, &mut self.controls.ui, &mut self.hits, r, icondata::VsReplace, tr("Replace"), false, hit);
            }
        }
        let total: f32 = heights.iter().sum();
        if let Some(thumb) = loog_ui::display::scrollbar(area, total, scroll) {
            self.hits.push(thumb, Hit::SearchTool(SearchTool::Thumb));
        }
    }

    /// Holding the thumb of the list `held` below its top, the pointer is at `y`.
    pub(super) fn drag_search_thumb(&mut self, y: f32, held: f32) {
        let Some(area) = self.hits.rect_of(&Hit::SearchArea) else { return };
        let track = Rect::new(area.x, area.y + area.h - self.search_footer(false) - self.search.viewport, area.w, self.search.viewport);
        let total: f32 = self.search.rows.iter().map(|row| row.height()).sum();
        if total > track.h && track.h > 0.0 {
            self.search.scroll = super::super::kit::thumb_offset(track, total, y, held).clamp(0.0, total - track.h);
        }
    }

    /// What was passed over, by why.
    fn search_passed(&self) -> Vec<(&'static str, usize)> {
        let results = self.search.results();
        [
            (tr("Binary files"), results.skipped_binary),
            (tr("Files larger than 4 MiB"), results.skipped_large),
            (tr("Unsupported encoding"), results.skipped_encoding),
            (tr("Unreadable files"), results.errors),
        ]
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .collect()
    }

    /// How tall the files passed over stand under the list, their details as
    /// far unfolded as they are; with `advance` not yet read this frame.
    fn search_footer(&mut self, advance: bool) -> f32 {
        let results = self.search.results();
        if self.search.model.status().error.is_some() || results.skipped == 0 && results.errors == 0 {
            return 0.0;
        }
        let details = self.search_passed().len() as f32 * 18.0 + 6.0;
        let open = self.search.details_open;
        let p = if advance {
            opened(&mut self.controls.ui, id("search-passed"), open)
        } else {
            f32::from(u8::from(open))
        };
        26.0 + (details * p).round()
    }

    fn draw_search_footer(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        separator(canvas, &mut self.controls.ui, id("search-passed-rule"), Rect::new(area.x, area.y, area.w, 1.0));
        let results = self.search.results().clone();
        let skipped = [("count", grouped(results.skipped)), ("unreadable", grouped(results.errors))];
        let skipped: Vec<(&str, &str)> = skipped.iter().map(|(name, value)| (*name, value.as_str())).collect();
        let label = if results.errors > 0 && results.skipped > 0 {
            tr_with("{count} skipped · {unreadable} unreadable", &skipped)
        } else if results.errors > 0 {
            tr_with("{unreadable} unreadable files", &skipped)
        } else {
            tr_with("{count} files skipped", &skipped)
        };
        let button = Rect::new(area.x + 12.0, area.y + 2.0, (area.w - 24.0).max(0.0), 22.0);
        let open = self.search.details_open;
        section_bar(canvas, &mut self.controls.ui, id("search-skip-details"), button, &label, "", META, open);
        self.hits.push(button, Hit::SearchTool(SearchTool::Details));
        // Shown as far as the footer has grown.
        if area.h <= 26.0 {
            return;
        }
        for (index, (label, count)) in self.search_passed().into_iter().enumerate() {
            let line = Rect::new(area.x + 30.0, area.y + 26.0 + index as f32 * 18.0, (area.w - 78.0).max(0.0), 18.0);
            if line.y + line.h > area.y + area.h {
                break;
            }
            canvas.text_fit(line.x, text_top(line, META), line.w, META, c().text_soft, label);
            let count = grouped(count);
            let wide = canvas.text_width(META, &count);
            canvas.text(area.x + area.w - 12.0 - wide, text_top(line, META), META, c().text_soft, &count);
        }
    }
}

/// A button of the section that is only an icon.
#[allow(clippy::too_many_arguments)]
fn tool_button(
    canvas: &mut Canvas<'_>,
    ui: &mut loog_ui::core::Ui,
    hits: &mut Hits<Hit>,
    r: Rect,
    icon: icondata::Icon,
    label: &'static str,
    on: bool,
    hit: Hit,
) {
    icon_button(canvas, ui, loog_ui::kit::place_id(r, 15), r, label, on, |canvas, x, y, ink| {
        icons::draw(canvas, icon, x, y, 14.0, ink);
    });
    hits.push(r, hit);
}

/// The folder of a found file, from the root it is in, which is named when the
/// workspace has more than one.
fn folder_of(file: &FileMatches, roots: &[std::path::PathBuf]) -> String {
    let (Some(path), Some(root)) = (file.path.local_path(), file.root.local_path()) else {
        return String::new();
    };
    // One side may carry Windows' verbatim prefix and the other not.
    let plain = |path: &Path| {
        let text = path.to_string_lossy();
        std::path::PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
    };
    let (path, root) = (plain(path), plain(root));
    let inside = path.strip_prefix(&root).ok();
    let parent = inside.unwrap_or(&path).parent().unwrap_or(Path::new(""));
    let mut folder = std::path::PathBuf::new();
    if roots.len() > 1 && inside.is_some() {
        folder.extend(root.file_name());
    }
    if !parent.as_os_str().is_empty() {
        folder.push(parent);
    }
    folder.to_string_lossy().replace('\\', "/")
}

/// A count with its thousands set apart.
fn grouped(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}
