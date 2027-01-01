//! The find bar over a pane and the search panel in the sidebar.

use super::super::icons;
use loog_ui::display::opened;
use loog_ui::kit::disclosure_of;
use crate::features::localization::{tr, tr_with};
use super::super::find::Find;
use super::super::kit::{text_top, Field};
use super::*;
use loog_editor_core::text::{EditKind, Selection};
use loog_render::{Key, Modifiers};

const FIND_WIDTH: f32 = 340.0;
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
        if self.language.picker.as_ref().is_some_and(|picker| picker.field.is_some()) {
            return self.language.picker.as_mut().and_then(|picker| picker.field.as_mut());
        }
        if let Some(panel) = &mut self.highlighting {
            return Some(&mut panel.field);
        }
        if let Some(prompt) = &mut self.prompt {
            return Some(&mut prompt.field);
        }
        if let Some(hub) = &mut self.hub {
            return Some(&mut hub.query);
        }
        match self.focus {
            Focus::Find => self.find.as_mut().map(|find| &mut find.query),
            Focus::Replace => self.find.as_mut().map(|find| &mut find.replacement),
            Focus::Query => Some(&mut self.search.query),
            Focus::SearchReplace => Some(&mut self.search.replacement),
            Focus::SearchInclude => Some(&mut self.search.include),
            Focus::SearchExclude => Some(&mut self.search.exclude),
            Focus::Commit => Some(&mut self.git.message),
            Focus::LogFilter => Some(&mut self.history.filter),
            Focus::Todo => self.todo.as_mut().filter(|todo| todo.editing).map(|todo| &mut todo.input),
            Focus::OutputFilter => Some(&mut self.dock.filter),
            Focus::Widget => self.widgets.field(),
            Focus::TerminalFind => self.terminals.find.as_mut().map(|find| &mut find.field),
            Focus::TerminalRename => self.terminals.rename.as_mut().map(|(_, field)| field),
            // Only while the page with the card is the one in front.
            Focus::Form if self.workspace.core.pane_page(self.workspace.active_pane()) == Some(crate::app::workspace::AppPage::Settings) => {
                self.pages.settings.cards.field()
            }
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
        if self.hub.is_some() {
            return self.hub_typed();
        }
        if self.language.picker.is_some() {
            self.picker_typed();
            return;
        }
        match self.focus {
            Focus::Find => self.select_match_near(),
            Focus::Query | Focus::SearchInclude | Focus::SearchExclude => self.run_search(),
            Focus::Widget => self.widget_typed(),
            Focus::TerminalFind => self.search_terminal(),
            Focus::Form => self.pages.settings.cards.typed(),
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
        if let Some(find) = self.find.take() {
            self.find_leaving = Some(find);
        }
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

    pub(super) fn select_range(&mut self, range: std::ops::Range<usize>) {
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

    pub(super) fn toggle_option(&mut self, index: usize) {
        let Some(find) = &mut self.find else { return };
        match index {
            0 => find.options.case_sensitive = !find.options.case_sensitive,
            1 => find.options.whole_word = !find.options.whole_word,
            _ => find.options.regex = !find.options.regex,
        }
        self.select_match_near();
    }

    /// The find bar over the top right of the active pane, in the look of the
    /// terminal's: a floating surface of bare fields, which comes and goes.
    pub(super) fn draw_find(&mut self, canvas: &mut Canvas<'_>) {
        let open = self.find.is_some();
        // Asked in every frame, so that it also comes in the first time.
        let p = opened(&mut self.controls.ui, loog_ui::core::id("find bar"), open);
        if !open && p <= 0.0 {
            self.find_leaving = None;
            return;
        }
        let Some(area) = self.pane_area_of(self.workspace.active_pane()) else { return };
        let taken = self.hits.len();
        // While it goes, it is only looked at.
        let was = self.controls.ui.look_only(!open);
        canvas.clip(area, |canvas| {
            loog_ui::kit::settle(canvas, p, 8.0, |canvas| self.draw_find_bar(canvas, area));
        });
        self.controls.ui.look_only(was);
        if !open {
            self.hits.truncate(taken);
        }
    }

    fn draw_find_bar(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        const ROW: f32 = 30.0;
        const BUTTON: f32 = 22.0;
        const GAP: f32 = 2.0;
        const COUNT: f32 = 76.0;
        /// Keeps the bar clear of the document's scrollbar.
        const RIGHT: f32 = 14.0;
        const TOP: f32 = 8.0;
        let focus = self.focus;
        let Some(find) = self.find.as_ref().or(self.find_leaving.as_ref()) else { return };
        let width = FIND_WIDTH.min((area.w - RIGHT * 2.0).max(0.0));
        let unfolded = opened(&mut self.controls.ui, loog_ui::core::id("find-replace"), find.replacing);
        let height = ROW + (ROW * unfolded).round();
        let bar = Rect::new(area.x + area.w - RIGHT - width, area.y + TOP, width, height);
        loog_ui::kit::surface(canvas, &self.controls.ui, bar);
        self.controls.block(bar);
        self.hits.push(bar, Hit::Panel);
        let level = bar.y + (ROW - BUTTON) * 0.5;

        let fold = Rect::new(bar.x + 3.0, level, 18.0, BUTTON);
        let id = loog_ui::core::id("find fold");
        loog_ui::forms::icon_button(canvas, &mut self.controls.ui, id, fold, tr("Toggle Replace"), false, |_, _, _, _| {});
        let turned = Rect::new(fold.x + 1.0, fold.y + 3.0, 16.0, 16.0);
        let name = loog_ui::core::id("find-replace-arrow");
        disclosure_of(canvas, &mut self.controls.ui, name, turned, 14.0, c().text_dim, find.replacing);
        self.hits.push(fold, Hit::ReplaceToggle);

        let selected = self.workspace.active_editor().and_then(|e| e.selection()).unwrap_or(0..0);
        let (count, missed) = match (&find.problem, find.matches.len()) {
            (Some(_), _) => (tr("Invalid").to_owned(), true),
            (None, 0) if find.query.text().is_empty() => (String::new(), false),
            (None, 0) => (tr("No results").to_owned(), true),
            (None, total) => match find.position(&selected) {
                Some(at) => (format!("{at}/{total}"), false),
                None => (tr_with("{count} matches", &[("count", &total.to_string())]), false),
            },
        };
        // The buttons from the right edge, the options against them, and the
        // count, which takes room only when it says something.
        let buttons = bar.x + bar.w - 4.0 - 3.0 * BUTTON - 2.0 * GAP;
        let options = buttons - 3.0 * (BUTTON + GAP);
        let wide = if count.is_empty() { 0.0 } else { canvas.text_width(12.0, &count).min(COUNT) + 8.0 };
        let from = fold.x + fold.w;
        let field = Rect::new(from, bar.y + 3.0, (options - wide - from).max(40.0), ROW - 6.0);
        find.query.draw_bare(canvas, &mut self.controls.ui, field, tr("Find"), focus == Focus::Find);
        self.hits.push(field, Hit::FindField);

        let on = [find.options.case_sensitive, find.options.whole_word, find.options.regex];
        let mut x = options;
        let names = [tr("Match Case"), tr("Match Whole Word"), tr("Use Regular Expression")];
        for (index, label) in OPTIONS.iter().enumerate() {
            let r = Rect::new(x, level, BUTTON, BUTTON);
            let id = loog_ui::core::part(loog_ui::core::id("find option"), index);
            loog_ui::forms::icon_button(canvas, &mut self.controls.ui, id, r, names[index], on[index], move |canvas, cx, cy, ink| {
                let wide = canvas.text_width(12.0, label);
                let line = Rect::new(cx - wide * 0.5, cy - BUTTON * 0.5, wide, BUTTON);
                canvas.text(line.x, text_top(line, 12.0), 12.0, ink.fade(0.85), label);
            });
            self.hits.push(r, Hit::FindOption(index));
            x += BUTTON + GAP;
        }

        let ink = if missed { c().error } else { c().text_muted };
        if wide > 0.0 {
            let line = Rect::new(options - wide, bar.y, wide, ROW);
            canvas.text_fit(line.x + 2.0, text_top(line, 12.0), wide - 7.0, 12.0, ink, &count);
        }

        let mut x = buttons;
        for (hit, icon, name) in [
            (Hit::FindPrevious, icondata::VsChevronUp, tr("Previous Match")),
            (Hit::FindNext, icondata::VsChevronDown, tr("Next Match")),
            (Hit::FindClose, icondata::VsClose, tr("Close")),
        ] {
            let r = Rect::new(x, level, BUTTON, BUTTON);
            let id = loog_ui::kit::place_id(r, 44);
            loog_ui::forms::icon_button(canvas, &mut self.controls.ui, id, r, name, false, move |canvas, x, y, ink| {
                icons::draw(canvas, icon, x, y, 14.0, ink.fade(0.75));
            });
            self.hits.push(r, hit);
            x += BUTTON + GAP;
        }

        // The replacement shows as far as the bar has grown, and takes presses
        // only while it is open.
        if unfolded > 0.0 {
            let taken = self.hits.len();
            let was = self.controls.ui.look_only(!find.replacing);
            canvas.clip(bar, |canvas| {
                loog_ui::display::rule(canvas, Rect::new(bar.x + 1.0, bar.y + ROW, bar.w - 2.0, 1.0), c().border);
                let labels = [(Hit::ReplaceOne, tr("Replace")), (Hit::ReplaceAll, tr("Replace all"))];
                let taken: f32 = labels.iter().map(|(_, label)| canvas.text_width(12.0, label) + 16.0 + GAP).sum();
                let room = (bar.x + bar.w - 4.0 - taken - 4.0 - field.x).max(40.0);
                let row = Rect::new(field.x, bar.y + ROW + 3.0, room, ROW - 6.0);
                let focused = focus == Focus::Replace;
                find.replacement.draw_bare(canvas, &mut self.controls.ui, row, tr("Replace with"), focused);
                self.hits.push(row, Hit::ReplaceField);
                let mut x = row.x + row.w + 4.0;
                for (hit, label) in labels {
                    let w = canvas.text_width(12.0, label) + 16.0;
                    let r = Rect::new(x, bar.y + ROW + (ROW - BUTTON) * 0.5, w, BUTTON);
                    let style = loog_ui::forms::ButtonStyle { size: loog_ui::forms::Size::Xs, ..super::controls::quiet() };
                    super::controls::styled_face(canvas, &mut self.controls.ui, r, label, style);
                    self.hits.push(r, hit);
                    x += w + GAP;
                }
            });
            self.controls.ui.look_only(was);
            if !find.replacing {
                self.hits.truncate(taken);
            }
        }
    }
}

/// A field, with its caret only when it has the keys.
pub(super) fn draw_field(canvas: &mut Canvas<'_>, ui: &mut loog_ui::core::Ui, field: &Field, r: Rect, placeholder: &str, focused: bool) {
    field.draw_box(canvas, ui, r, placeholder, focused);
}

/// A field whose box is `r` and whose words stay within `text`, edged when it
/// has the keys or is in error.
pub(super) fn draw_field_marked(
    canvas: &mut Canvas<'_>,
    ui: &mut loog_ui::core::Ui,
    field: &Field,
    r: Rect,
    text: Rect,
    placeholder: &str,
    focused: bool,
    invalid: bool,
) {
    let entry = loog_ui::forms::Entry { invalid, ..Default::default() };
    loog_ui::forms::field_frame(canvas, ui, loog_ui::kit::place_id(r, 16), r, entry, focused);
    field.draw_bare(canvas, ui, text, placeholder, focused);
}
