//! The find bar over a pane and the search panel in the sidebar.

use crate::features::localization::{tr, tr_with};
use super::super::find::Find;
use super::super::kit::{text_top, Field};
use super::*;
use crate::features::search::Request as SearchRequest;
use loog_editor_core::text::{EditKind, Selection};
use loog_render::{Key, Modifiers};

const FIND_WIDTH: f32 = 420.0;
const SEARCH_TOP: f32 = 128.0;
/// The toggles of a search, as their buttons read.
const OPTIONS: [&str; 3] = ["Aa", "ab", ".*"];

impl Shell {
    /// The field the typed text goes into, if it does not go into a document.
    pub(super) fn field(&mut self) -> Option<&mut Field> {
        let (page, recording) = (self.page_focus(), self.recording_keys());
        if let Some(palette) = &mut self.palette {
            return Some(&mut palette.field);
        }
        if self.popup.is_some() || self.dialog.is_some() {
            return None;
        }
        if let Some(prompt) = &mut self.prompt {
            return Some(&mut prompt.field);
        }
        match self.focus {
            Focus::Find => self.find.as_mut().map(|find| &mut find.query),
            Focus::Replace => self.find.as_mut().map(|find| &mut find.replacement),
            Focus::Query => Some(&mut self.search.query),
            Focus::SearchReplace => Some(&mut self.search.replacement),
            Focus::Commit => Some(&mut self.git.message),
            Focus::LogFilter => Some(&mut self.history.filter),
            Focus::Widget => self.widgets.field(),
            Focus::Text => match page? {
                crate::app::workspace::AppPage::Settings => Some(&mut self.pages.settings.search),
                crate::app::workspace::AppPage::Extensions => {
                    Some(&mut self.pages.extensions.search)
                }
                crate::app::workspace::AppPage::Keymap if !recording => {
                    Some(&mut self.pages.keymap.search)
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Call after the text of the focused field changed.
    pub(super) fn field_changed(&mut self) {
        if self.prompt.is_some() {
            return;
        }
        if let Some(palette) = &mut self.palette {
            palette.filter();
            return;
        }
        match self.focus {
            Focus::Find => self.select_match_near(),
            Focus::Query => self.run_search(),
            Focus::Widget => self.widget_typed(),
            Focus::Text => {
                self.pages.settings.scroll = 0.0;
                self.pages.keymap.scroll = 0.0;
            }
            _ => {}
        }
    }

    pub(super) fn open_find(&mut self, replacing: bool) {
        let selected = self
            .workspace
            .active_editor()
            .and_then(|editor| editor.selected_text())
            .filter(|text| !text.contains('\n'))
            .map(str::to_owned);
        let find = self.find.get_or_insert_with(Find::default);
        find.replacing |= replacing;
        if let Some(text) = selected {
            find.query.set(&text);
        }
        find.query.edit.select_all();
        self.focus = Focus::Find;
    }

    pub(super) fn close_find(&mut self) {
        self.find = None;
        if matches!(self.focus, Focus::Find | Focus::Replace) {
            self.focus = Focus::Text;
        }
    }

    /// Looks again for the matches in the document of the active pane.
    pub(super) fn refresh_matches(&mut self) {
        let Some(find) = &mut self.find else { return };
        let Some(id) = self.workspace.active_document() else {
            find.matches.clear();
            return;
        };
        let Some(document) = self.workspace.core.documents.get(&id) else { return };
        let buffer = &document.buffer;
        if buffer.is_file_backed() {
            find.matches.clear();
            find.problem = Some(tr("Large files cannot be searched yet").into());
            return;
        }
        find.update(id, buffer.version(), buffer.text());
    }

    fn select_range(&mut self, range: std::ops::Range<usize>) {
        let pane = self.workspace.active_pane();
        if let Some(mut editor) = self.workspace.editor_mut(pane) {
            editor.set_selection(Selection::spanning(range.start, range.end));
            self.follow = true;
        }
    }

    /// While typing the pattern: the first match from where the selection starts.
    fn select_match_near(&mut self) {
        self.refresh_matches();
        let Some(editor) = self.workspace.active_editor() else { return };
        let start = editor.selection().map_or(editor.cursor(), |r| r.start);
        if let Some(range) = self.find.as_ref().and_then(|f| f.step(start..start, true)) {
            self.select_range(range);
        }
    }

    pub(super) fn find_step(&mut self, forward: bool) {
        if self.find.is_none() {
            self.open_find(false);
        }
        self.refresh_matches();
        let Some(editor) = self.workspace.active_editor() else { return };
        let selected = editor.selection().unwrap_or(editor.cursor()..editor.cursor());
        if let Some(range) = self.find.as_ref().and_then(|f| f.step(selected, forward)) {
            self.select_range(range);
        }
    }

    pub(super) fn replace_one(&mut self) {
        self.refresh_matches();
        let (Some(find), Some(editor)) = (&self.find, self.workspace.active_editor()) else { return };
        let selected = editor.selection().unwrap_or(0..0);
        if find.position(&selected).is_some() {
            if let Some(new) = find.replacement_of(editor.text(), &selected) {
                self.edit(|editor| editor.replace(selected, &new, EditKind::Other));
            }
        }
        self.find_step(true);
    }

    pub(super) fn replace_all(&mut self) {
        self.refresh_matches();
        let (Some(find), Some(editor)) = (&self.find, self.workspace.active_editor()) else { return };
        let text = editor.text();
        let changes: Vec<_> = find
            .matches
            .iter()
            .filter_map(|range| Some((range.clone(), find.replacement_of(text, range)?)))
            .collect();
        let count = changes.len();
        if count == 0 || self.workspace.active_meta().is_some_and(|meta| meta.read_only) {
            return;
        }
        self.edit(|editor| {
            // From the end, so that the earlier ranges stay where they were.
            editor.begin_group();
            for (range, new) in changes.into_iter().rev() {
                // Refused only by a read-only document, ruled out above.
                let _ = editor.replace(range, &new, EditKind::Other);
            }
            editor.end_group();
        });
        self.message = Some(tr_with("Replaced {count} matches", &[("count", &count.to_string())]));
    }

    /// Keys of the find bar's fields; whether the key was one of them.
    pub(super) fn find_key(&mut self, key: Key, mods: Modifiers) -> bool {
        match key {
            Key::Escape => self.close_find(),
            Key::Enter if mods.ctrl && self.focus == Focus::Replace => self.replace_all(),
            Key::Enter if self.focus == Focus::Replace => self.replace_one(),
            Key::Enter => self.find_step(!mods.shift),
            Key::Tab if self.find.as_ref().is_some_and(|f| f.replacing) => {
                self.focus = if self.focus == Focus::Find { Focus::Replace } else { Focus::Find };
            }
            _ => return false,
        }
        true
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

    pub(super) fn run_search(&mut self) {
        let Some(root) = self.explorer.root().map(Path::to_path_buf) else {
            self.search.problem = Some(tr("Open a folder first").into());
            return;
        };
        // Unsaved text is searched as it stands in the window.
        let buffers = self
            .workspace
            .core
            .documents
            .values()
            .filter(|d| d.is_dirty() && !d.buffer.is_file_backed())
            .filter_map(|d| {
                Some(crate::features::search::BufferSnapshot {
                    path: d.meta.local_path()?.to_path_buf(),
                    text: d.buffer.text_snapshot(),
                    version: d.buffer.version(),
                    pieces: None,
                })
            })
            .collect();
        let spec = self.search.options.spec(self.search.query.text());
        let request = SearchRequest { spec, roots: vec![root], buffers };
        self.search.start(request, self.waker.clone());
    }

    pub(super) fn toggle_option(&mut self, index: usize, search: bool) {
        let options = if search {
            &mut self.search.options
        } else {
            let Some(find) = &mut self.find else { return };
            &mut find.options
        };
        match index {
            0 => options.case_sensitive = !options.case_sensitive,
            1 => options.whole_word = !options.whole_word,
            _ => options.regex = !options.regex,
        }
        if search {
            self.run_search();
        } else {
            self.select_match_near();
        }
    }

    pub(super) fn search_step(&mut self, by: isize) {
        let count = self.search.rows.len() as isize;
        if count == 0 {
            return;
        }
        let next = (self.search.selected as isize + by).clamp(0, count - 1) as usize;
        self.search.selected = next;
        let height = self.window.1 - TITLE_H - STATUS_H - SEARCH_TOP;
        let top = next as f32 * ROW_H;
        self.search.scroll = self.search.scroll.clamp((top + ROW_H - height).max(0.0), top);
    }

    pub(super) fn open_result(&mut self, row: usize, mode: OpenMode) {
        let Some((path, range)) = self.search.target(row) else { return };
        self.search.selected = row;
        self.open_path(path, mode);
        if let Some(range) = range {
            self.select_range(range);
        }
    }

    pub(super) fn search_key(&mut self, key: Key) -> bool {
        match (self.focus, key) {
            (Focus::Query, Key::Enter) => self.run_search(),
            (Focus::Query, Key::Down) if !self.search.rows.is_empty() => self.focus = Focus::Results,
            (Focus::Query, Key::Escape) => self.focus = Focus::Text,
            (Focus::Query, Key::Tab) => self.focus = Focus::SearchReplace,
            (Focus::SearchReplace, Key::Tab) => self.focus = Focus::Query,
            (Focus::SearchReplace, Key::Escape) => self.focus = Focus::Text,
            (Focus::SearchReplace, Key::Enter) => self.ask_replace_everywhere(),
            (Focus::Results, Key::Up) if self.search.selected == 0 => self.focus = Focus::Query,
            (Focus::Results, Key::Up) => self.search_step(-1),
            (Focus::Results, Key::Down) => self.search_step(1),
            (Focus::Results, Key::Enter) => {
                self.open_result(self.search.selected, OpenMode::Permanent);
            }
            (Focus::Results, Key::Escape) => self.focus = Focus::Query,
            _ => return false,
        }
        true
    }

    pub(super) fn draw_find(&mut self, canvas: &mut Canvas<'_>) {
        let pane = self.workspace.active_pane();
        let Some(area) = self.pane_area_of(pane) else { return };
        let focus = self.focus;
        let Some(find) = &self.find else { return };
        let width = FIND_WIDTH.min(area.w - 16.0);
        let height = if find.replacing { 68.0 } else { 36.0 };
        let bar = Rect::new(area.x + area.w - width - 12.0, area.y, width, height);
        canvas.outline(bar, 6.0, 1.0, c().surface, c().border);
        self.hits.push(bar, Hit::Panel);

        let field = Rect::new(bar.x + 22.0, bar.y + 4.0, (width - 254.0).max(80.0), 28.0);
        draw_field(canvas, &find.query, field, tr("Find"), focus == Focus::Find);
        self.hits.push(field, Hit::FindField);

        let open = Rect::new(bar.x + 2.0, field.y + 2.0, 18.0, 24.0);
        let arrow = if find.replacing { "▾" } else { "▸" };
        toggle(canvas, open, arrow, false, self.hover == Some(Hit::ReplaceToggle));
        self.hits.push(open, Hit::ReplaceToggle);

        let mut x = field.x + field.w + 4.0;
        let on = [find.options.case_sensitive, find.options.whole_word, find.options.regex];
        for (index, label) in OPTIONS.iter().enumerate() {
            let r = Rect::new(x, field.y + 2.0, 24.0, 24.0);
            toggle(canvas, r, tr(label), on[index], self.hover == Some(Hit::FindOption(index)));
            self.hits.push(r, Hit::FindOption(index));
            x += 26.0;
        }
        let selected = self.workspace.active_editor().and_then(|e| e.selection()).unwrap_or(0..0);
        let count = match (&find.problem, find.matches.len()) {
            (Some(_), _) => tr("Invalid").to_owned(),
            (None, 0) if find.query.text().is_empty() => String::new(),
            (None, 0) => tr("No results").to_owned(),
            (None, total) => match find.position(&selected) {
                Some(at) => format!("{at}/{total}"),
                None => tr_with("{count} matches", &[("count", &total.to_string())]),
            },
        };
        canvas.text_fit(x + 4.0, text_top(field, 12.0), 72.0, 12.0, c().text_muted, &count);
        x += 80.0;
        for (hit, label) in [(Hit::FindPrevious, "↑"), (Hit::FindNext, "↓"), (Hit::FindClose, "×")] {
            let r = Rect::new(x, field.y + 2.0, 22.0, 24.0);
            toggle(canvas, r, tr(label), false, self.hover == Some(hit));
            self.hits.push(r, hit);
            x += 24.0;
        }
        if find.replacing {
            let row = Rect::new(field.x, field.y + 32.0, field.w, 28.0);
            draw_field(canvas, &find.replacement, row, tr("Replace with"), focus == Focus::Replace);
            self.hits.push(row, Hit::ReplaceField);
            let mut x = row.x + row.w + 4.0;
            for (hit, label) in [(Hit::ReplaceOne, tr("Replace")), (Hit::ReplaceAll, tr("Replace all"))] {
                let w = canvas.text_width(12.0, label) + 16.0;
                let r = Rect::new(x, row.y + 2.0, w, 24.0);
                toggle(canvas, r, tr(label), false, self.hover == Some(hit));
                self.hits.push(r, hit);
                x += w + 4.0;
            }
        }
    }

    /// The search panel, below the sidebar's header.
    pub(super) fn draw_search(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        self.hits.push(area, Hit::SearchArea);
        let width = area.w;
        let field = Rect::new(8.0, area.y + 4.0, width - 16.0, 28.0);
        draw_field(canvas, &self.search.query, field, tr("Search in folder"), self.focus == Focus::Query);
        self.hits.push(field, Hit::SearchField);
        let replacing = Rect::new(8.0, area.y + 36.0, width - 16.0, 28.0);
        let focused = self.focus == Focus::SearchReplace;
        draw_field(canvas, &self.search.replacement, replacing, tr("Replace with"), focused);
        self.hits.push(replacing, Hit::SearchReplaceField);
        let label = tr("Replace all");
        let wide = canvas.text_width(12.0, label) + 16.0;
        let all = Rect::new(width - wide - 8.0, area.y + 68.0, wide, 22.0);
        let fill = if self.hover == Some(Hit::SearchReplaceAll) { c().active_tab } else { c().surface };
        canvas.round(all, 4.0, fill);
        canvas.text(all.x + 8.0, text_top(all, 12.0), 12.0, c().text_muted, label);
        self.hits.push(all, Hit::SearchReplaceAll);
        let options = self.search.options;
        let on = [options.case_sensitive, options.whole_word, options.regex];
        for (index, label) in OPTIONS.iter().enumerate() {
            let r = Rect::new(8.0 + index as f32 * 28.0, area.y + 68.0, 26.0, 22.0);
            toggle(canvas, r, tr(label), on[index], self.hover == Some(Hit::SearchOption(index)));
            self.hits.push(r, Hit::SearchOption(index));
        }
        let summary = self.search.problem.clone().unwrap_or_else(|| self.search.summary());
        let line = Rect::new(8.0, area.y + 92.0, width - 16.0, 18.0);
        canvas.text_fit(line.x, text_top(line, 12.0), line.w, 12.0, c().text_dim, &summary);

        let top = area.y + SEARCH_TOP - ROW_H;
        let list = Rect::new(0.0, top, width, area.y + area.h - top);
        let first = (self.search.scroll / ROW_H).floor() as usize;
        let last = (((self.search.scroll + list.h) / ROW_H).ceil() as usize).min(self.search.rows.len());
        for index in first..last {
            let r = Rect::new(0.0, list.y + index as f32 * ROW_H - self.search.scroll, width, ROW_H);
            let row = self.search.rows[index];
            let selected = self.search.selected == index && self.focus == Focus::Results;
            let hovered = self.hover == Some(Hit::SearchRow(index));
            let results = &self.search.results;
            canvas.clip(list, |canvas| {
                if selected {
                    canvas.fill(r, c().selection);
                } else if hovered {
                    canvas.fill(r, c().active_line);
                }
                let y = text_top(r, UI_SIZE);
                match row {
                    super::super::search::Row::File(file) => {
                        let name = results.files[file].name();
                        canvas.text_fit(12.0, y, width - 56.0, UI_SIZE, c().text, &name);
                        let count = results.files[file].matches.len().to_string();
                        let taken = canvas.text_width(12.0, &count);
                        canvas.text(width - taken - 12.0, y, 12.0, c().text_dim, &count);
                    }
                    super::super::search::Row::Match(file, at) => {
                        let found = &results.files[file].matches[at];
                        let preview = found.preview.trim_start();
                        let cut = found.preview.len() - preview.len();
                        let from = found.highlight.start.saturating_sub(cut).min(preview.len());
                        let to = found.highlight.end.saturating_sub(cut).min(preview.len());
                        if preview.is_char_boundary(from) && preview.is_char_boundary(to) {
                            let left = 24.0 + canvas.text_width(UI_SIZE, &preview[..from]);
                            let wide = canvas.text_width(UI_SIZE, &preview[from..to]);
                            canvas.fill(Rect::new(left, r.y + 2.0, wide, r.h - 4.0), c().highlight());
                        }
                        canvas.text_fit(24.0, y, width - 32.0, UI_SIZE, c().text_muted, preview);
                    }
                }
            });
            let upper = r.y.max(list.y);
            let lower = (r.y + r.h).min(list.y + list.h);
            self.hits.push(Rect::new(0.0, upper, width, lower - upper), Hit::SearchRow(index));
        }
    }
}

/// A field, with its caret only when it has the keys.
pub(super) fn draw_field(canvas: &mut Canvas<'_>, field: &Field, r: Rect, placeholder: &str, focused: bool) {
    if focused {
        field.draw(canvas, r, placeholder);
        return;
    }
    canvas.outline(r, 4.0, 1.0, c().bg, c().border);
    let (text, color) = match field.text() {
        "" => (placeholder, c().text_faint),
        text => (text, c().text),
    };
    canvas.text_fit(r.x + 8.0, text_top(r, UI_SIZE), r.w - 16.0, UI_SIZE, color, text);
}

fn toggle(canvas: &mut Canvas<'_>, r: Rect, label: &str, on: bool, hovered: bool) {
    if on {
        canvas.round(r, 4.0, c().selection);
    } else if hovered {
        canvas.round(r, 4.0, c().active_tab);
    }
    let taken = canvas.text_width(12.0, label);
    let color = if on { c().text_bright } else { c().text_muted };
    canvas.text(r.x + (r.w - taken) * 0.5, text_top(r, 12.0), 12.0, color, label);
}
