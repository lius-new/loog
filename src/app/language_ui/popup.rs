//! The list popup's contents and behaviour: what is in it, how typing filters
//! it, which row is selected, and what choosing a row means.
use super::field::{Caret, Edit};
use super::navigate::Place;
use crate::domain::document::DocumentStamp;
use crate::domain::identity::PaneId;
use crate::features::language_service::fuzzy::fuzzy;
use crate::features::language_service::reply::{CodeAction, Command, HierarchyItem};
use std::sync::Arc;

/// What a row stands for.
#[derive(Clone)]
pub enum Payload {
    /// Go there.
    Place(Place),
    PeekPlace(Place),
    Group(loog_workspace_api::ResourceRef),
    /// A heading the code-action list folds a named set of actions under. The
    /// actions that belong to it follow the heading, up to the next heading.
    Section(String),
    /// Run a code action of the server instance that offered it.
    Action {
        instance: u64,
        action: Arc<CodeAction>,
    },
    /// Run a server command.
    Command {
        instance: u64,
        command: Command,
    },
    Lens {
        instance: u64,
        lens: Arc<crate::features::language_service::reply::CodeLens>,
    },
    /// A call or type hierarchy item: show what it leads to.
    Hierarchy {
        instance: u64,
        item: Arc<HierarchyItem>,
        calls: bool,
    },
    /// A row that only informs (a disabled action, a heading).
    Nothing,
}

#[derive(Clone)]
pub struct Item {
    pub label: String,
    pub detail: String,
    pub badge: &'static str,
    pub payload: Payload,
    /// Shown dimmed; choosing it does nothing.
    pub faint: bool,
}

/// What the panel of places lists, which is what it calls them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listing {
    References,
    Definitions,
    Declarations,
    TypeDefinitions,
    Implementations,
}

impl Listing {
    /// The word at the right of the panel's header.
    pub fn heading(self) -> &'static str {
        match self {
            Self::References => "REFERENCES",
            Self::Definitions => "DEFINITIONS",
            Self::Declarations => "DECLARATIONS",
            Self::TypeDefinitions => "TYPE DEFINITIONS",
            Self::Implementations => "IMPLEMENTATIONS",
        }
    }

    /// What `count` of them are called, for the count in the key bar.
    pub fn noun(self, count: usize) -> &'static str {
        match (self, count == 1) {
            (Self::References, true) => "reference",
            (Self::References, false) => "references",
            (Self::Definitions, true) => "definition",
            (Self::Definitions, false) => "definitions",
            (Self::Declarations, true) => "declaration",
            (Self::Declarations, false) => "declarations",
            (Self::TypeDefinitions, true) => "type definition",
            (Self::TypeDefinitions, false) => "type definitions",
            (Self::Implementations, true) => "implementation",
            (Self::Implementations, false) => "implementations",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The panel of places: references, definitions and the other lookups that
    /// lead to several places.
    References,
    DocumentSymbols,
    WorkspaceSymbols,
    CodeActions,
    Rename,
    Hierarchy,
    CodeLenses,
    Problems,
}

impl Kind {
    pub fn is_panel(self) -> bool {
        matches!(self, Self::References | Self::Hierarchy | Self::Problems)
    }
}

#[derive(Clone)]
pub struct Popup {
    pub kind: Kind,
    pub pane: PaneId,
    pub stamp: DocumentStamp,
    /// Where it opens: next to this offset of the text, or at the top centre.
    pub anchor: Option<usize>,
    pub title: Option<String>,
    /// The text typed into the popup, if it has a field.
    pub query: Option<String>,
    pub items: Arc<[Item]>,
    /// The rows that pass the filter: index into `items` and matched characters.
    pub shown: Vec<(usize, Vec<usize>)>,
    pub selected: usize,
    pub scroll: usize,
    pub empty: String,
    /// The caret offset the popup was opened from (what a rename is about).
    pub origin: usize,
    /// Whether typing narrows the rows here; a server that searches itself
    /// (workspace symbols) is trusted to have done so.
    pub local_filter: bool,
    pub panel_focused: bool,
    /// Where the caret is in `query`, and what is selected.
    pub caret: Caret,
    /// What a `Kind::References` panel lists.
    pub listing: Listing,
    pub visible: usize,
    collapsed: std::collections::HashSet<loog_workspace_api::ResourceRef>,
    /// The code-action sections that are unfolded; the rest start folded.
    open_sections: std::collections::HashSet<String>,
}

/// Rows visible at once.
pub const VISIBLE: usize = 10;

impl Popup {
    pub fn new(
        kind: Kind,
        pane: PaneId,
        stamp: DocumentStamp,
        anchor: Option<usize>,
        items: Vec<Item>,
    ) -> Self {
        let mut popup = Self {
            kind,
            pane,
            stamp,
            anchor,
            title: None,
            query: None,
            items: items.into(),
            shown: Vec::new(),
            selected: 0,
            scroll: 0,
            empty: "No results".to_owned(),
            origin: 0,
            local_filter: true,
            panel_focused: true,
            caret: Caret::default(),
            listing: Listing::References,
            visible: VISIBLE,
            collapsed: Default::default(),
            open_sections: Default::default(),
        };
        popup.refilter();
        popup
    }

    pub fn with_origin(mut self, origin: usize) -> Self {
        self.origin = origin;
        self
    }

    /// A popup that is only a text field holding `text` (a rename box).
    pub fn with_text(mut self, text: String) -> Self {
        self.caret = Caret::at_end(&text);
        self.query = Some(text);
        self.local_filter = false;
        self.empty =
            crate::features::localization::tr("Type the new name, then press Enter").to_owned();
        self.refilter();
        self
    }

    pub fn with_listing(mut self, listing: Listing) -> Self {
        self.listing = listing;
        self
    }

    pub fn with_field(mut self) -> Self {
        self.query = Some(String::new());
        self.refilter();
        self
    }

    pub fn titled(mut self, title: impl Into<String>) -> Self {
        // Fixed titles are looked up; a title that is already text passes through.
        self.title = Some(crate::features::localization::tr_dynamic(&title.into()));
        self
    }

    /// Replaces the items (a workspace search that has new results), keeping the
    /// query.
    pub fn set_items(&mut self, items: Vec<Item>) {
        self.items = items.into();
        self.refilter();
    }

    /// Replaces the rows with an answer the server already ranked.
    pub fn set_items_keeping_order(&mut self, items: Vec<Item>) {
        self.local_filter = false;
        self.items = items.into();
        self.shown = (0..self.items.len()).map(|at| (at, Vec::new())).collect();
        self.selected = 0;
        self.scroll = 0;
    }

    /// Gives the references that had no text their line, found by file and
    /// one-based line number, keeping the selection and the scroll.
    pub fn fill_previews(
        &mut self,
        found: &std::collections::HashMap<(loog_workspace_api::ResourceRef, usize), String>,
    ) {
        let items: Vec<Item> = self
            .items
            .iter()
            .map(|item| {
                let mut item = item.clone();
                if item.label.is_empty()
                    && let Payload::Place(place) = &item.payload
                    && let Ok(line) = item.detail.parse::<usize>()
                    && let Some(text) = found.get(&(place.resource.clone(), line))
                {
                    item.label = text.clone();
                }
                item
            })
            .collect();
        let (selected, scroll) = (self.selected, self.scroll);
        self.items = items.into();
        self.refilter();
        let last = self.shown.len().saturating_sub(1);
        self.selected = selected.min(last);
        self.scroll = scroll.min(last);
    }

    pub fn set_query(&mut self, query: String) {
        self.caret = Caret::at_end(&query);
        self.query = Some(query);
        self.refilter();
    }

    /// The text and caret of the field, when it has one and takes the keys.
    fn field(&mut self) -> Option<(&mut String, &mut Caret)> {
        if !self.panel_focused {
            return None;
        }
        let query = self.query.as_mut()?;
        self.caret.clamp(query);
        Some((query, &mut self.caret))
    }

    /// Types at the caret, over the selection if there is one.
    pub fn type_text(&mut self, text: &str) -> bool {
        let Some((query, caret)) = self.field() else {
            return false;
        };
        caret.insert(query, text);
        self.refilter();
        true
    }

    pub fn backspace(&mut self) -> bool {
        self.edit(Edit::Backspace { word: false }).is_some()
    }

    /// Does a key that edits the field. `None` when there is no field taking
    /// keys; otherwise whether it was the text that changed, in which case the
    /// rows were filtered again.
    pub fn edit(&mut self, edit: Edit) -> Option<bool> {
        let (query, caret) = self.field()?;
        let changed = caret.apply(query, edit);
        if changed {
            self.refilter();
        }
        Some(changed)
    }

    /// What is selected in the field, for Copy.
    pub fn selected_text(&self) -> Option<String> {
        let mut caret = self.caret;
        let query = self.query.as_deref()?;
        caret.clamp(query);
        caret.selected(query).map(str::to_owned)
    }

    /// Takes the selected text out of the field, for Cut.
    pub fn cut(&mut self) -> Option<String> {
        let taken = self.selected_text()?;
        self.edit(Edit::Backspace { word: false })?;
        Some(taken)
    }

    /// Puts text from the clipboard at the caret, as one line.
    pub fn paste(&mut self, text: &str) -> bool {
        let line = super::field::one_line(text);
        !line.is_empty() && self.type_text(&line)
    }

    fn refilter(&mut self) {
        let typed = if self.local_filter {
            self.query.clone().unwrap_or_default()
        } else {
            String::new()
        };
        let mut shown: Vec<(usize, i32, Vec<usize>)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(at, item)| {
                if typed.is_empty() {
                    return Some((at, 0, Vec::new()));
                }
                let found = fuzzy(&typed, &item.label)?;
                Some((at, found.score, found.positions))
            })
            .collect();
        if self.kind.is_panel() {
            let mut group = None;
            let mut folded = false;
            let mut grouped = Vec::new();
            for (at, item) in self.items.iter().enumerate() {
                if let Payload::Group(path) = &item.payload {
                    group = Some(at);
                    folded = typed.is_empty() && self.collapsed.contains(path);
                    if typed.is_empty() {
                        grouped.push((at, 0, Vec::new()));
                    }
                    continue;
                }
                if !folded && let Some(row) = shown.iter().find(|(i, _, _)| *i == at) {
                    if let Some(g) = group
                        && grouped.last().is_none_or(|(i, _, _)| *i < g)
                    {
                        grouped.push((g, 0, Vec::new()));
                    }
                    grouped.push(row.clone());
                }
            }
            shown = grouped;
        }
        if self.kind == Kind::CodeActions {
            let mut folded = false;
            shown.retain(|(at, _, _)| match &self.items[*at].payload {
                Payload::Section(name) => {
                    folded = !self.open_sections.contains(name);
                    true
                }
                _ => !folded,
            });
        }
        if !typed.is_empty() && !self.kind.is_panel() {
            shown.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        }
        self.shown = shown.into_iter().map(|(at, _, hits)| (at, hits)).collect();
        self.selected = 0;
        self.scroll = 0;
    }

    /// How the popup is drawn.
    pub fn view(&self) -> crate::ui::editor::popup::View {
        use crate::ui::editor::popup::{Row, View};
        View {
            panel: self.kind.is_panel(),
            rows: self
                .shown
                .iter()
                .filter_map(|(at, hits)| {
                    let item = self.items.get(*at)?;
                    Some(Row {
                        label: item.label.clone(),
                        detail: item.detail.clone(),
                        badge: if let Payload::Group(path) = &item.payload {
                            if self.collapsed.contains(path) {
                                "▸"
                            } else {
                                "▾"
                            }
                        } else if let Payload::Section(name) = &item.payload {
                            if self.open_sections.contains(name) {
                                "▾"
                            } else {
                                "▸"
                            }
                        } else {
                            item.badge
                        },
                        matches: hits.clone(),
                        faint: item.faint,
                        tag: "",
                    })
                })
                .collect::<Vec<_>>()
                .into(),
            offset: 0,
            total: 0,
            sample: Default::default(),
            show_badge_column: true,
            selected: self.selected,
            scroll: self.scroll,
            visible: self.visible,
            query: self.query.clone(),
            title: self.title.clone(),
            empty: self.empty.clone(),
            anchor: self.anchor,
            footer: self.kind == Kind::CodeActions,
            hint: crate::ui::editor::popup::Hint::APPLY,
            field: {
                let mut caret = self.caret;
                if let Some(query) = &self.query {
                    caret.clamp(query);
                }
                crate::ui::editor::field::FieldView {
                    cursor: caret.cursor,
                    selection: caret.selection(),
                }
            },
            references: (self.kind == Kind::References).then(|| {
                crate::ui::editor::references::Info {
                    note: self.references_note(),
                    heading: self.listing.heading(),
                    focused: self.panel_focused,
                }
            }),
        }
    }

    /// The count in the references panel's bar: all uses, or how many pass the filter.
    fn references_note(&self) -> String {
        let is_use = |at: usize| {
            self.items
                .get(at)
                .is_some_and(|item| !matches!(item.payload, Payload::Group(_)))
        };
        let total = (0..self.items.len()).filter(|at| is_use(*at)).count();
        let shown = self.shown.iter().filter(|(at, _)| is_use(*at)).count();
        let noun = self.listing.noun(total);
        if self.query.as_deref().is_some_and(|query| !query.is_empty()) {
            format!("{shown} of {total} {noun}")
        } else {
            format!("{total} {noun}")
        }
    }

    pub fn selected_item(&self) -> Option<&Item> {
        self.shown
            .get(self.selected)
            .and_then(|(at, _)| self.items.get(*at))
    }

    pub fn select(&mut self, index: usize) {
        if self.shown.is_empty() {
            return;
        }
        self.selected = index.min(self.shown.len() - 1);
        self.keep_selection_visible();
    }

    pub fn move_by(&mut self, delta: isize) {
        let len = self.shown.len() as isize;
        if len == 0 {
            return;
        }
        // Wraps, like a menu.
        let next = (self.selected as isize + delta).rem_euclid(len);
        self.select(next as usize);
    }

    /// Moves without wrapping, for paging.
    pub fn page(&mut self, delta: isize) {
        let len = self.shown.len() as isize;
        if len == 0 {
            return;
        }
        let next = (self.selected as isize + delta).clamp(0, len - 1);
        self.select(next as usize);
    }

    pub fn scroll_by(&mut self, delta: isize) {
        let max = self.shown.len().saturating_sub(self.visible) as isize;
        self.scroll = (self.scroll as isize + delta).clamp(0, max) as usize;
    }

    fn keep_selection_visible(&mut self) {
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + self.visible {
            self.scroll = self.selected + 1 - self.visible;
        }
    }

    pub fn resize(&mut self, height: f32) {
        if self.kind.is_panel() {
            // The references panel has a header, a filter row and a key bar.
            let chrome = if self.kind == Kind::References {
                crate::ui::editor::references::CHROME_H
            } else {
                56.0
            };
            self.visible = (((height * 0.45).max(90.0).min((height - 8.0).max(0.0)) - chrome)
                / crate::ui::editor::popup::ROW_H)
                .floor()
                .max(1.0) as usize;
            self.keep_selection_visible();
        }
    }

    /// Unfolds or folds a section of the code-action list; the heading stays selected.
    pub fn toggle_section(&mut self, name: &str) {
        if !self.open_sections.remove(name) {
            self.open_sections.insert(name.to_owned());
        }
        self.refilter();
        self.selected = self
            .shown
            .iter()
            .position(|(at, _)| {
                self.items
                    .get(*at)
                    .is_some_and(|item| matches!(&item.payload, Payload::Section(n) if n == name))
            })
            .unwrap_or(0);
        self.scroll = self
            .scroll
            .min(self.shown.len().saturating_sub(self.visible));
        self.keep_selection_visible();
    }

    /// Folds or unfolds a file's group. The selection stays on its heading, so
    /// the highlight does not jump to the first row and the list does not scroll.
    pub fn toggle_group(&mut self, path: loog_workspace_api::ResourceRef) {
        let (selected, scroll) = (self.selected, self.scroll);
        if !self.collapsed.remove(&path) {
            self.collapsed.insert(path.clone());
        }
        self.refilter();
        let last = self.shown.len().saturating_sub(1);
        self.selected = self
            .shown
            .iter()
            .position(|(at, _)| {
                self.items.get(*at).is_some_and(
                    |item| matches!(&item.payload, Payload::Group(group) if *group == path),
                )
            })
            .unwrap_or(selected.min(last));
        self.scroll = scroll.min(self.shown.len().saturating_sub(self.visible));
        self.keep_selection_visible();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str) -> Item {
        Item {
            label: label.into(),
            detail: String::new(),
            badge: "",
            payload: Payload::Nothing,
            faint: false,
        }
    }

    fn popup(labels: &[&str]) -> Popup {
        Popup::new(
            Kind::DocumentSymbols,
            PaneId::new(1),
            DocumentStamp::new(
                crate::domain::identity::FileId::new(1),
                1,
                0,
                &loog_editor_core::text::TextBuffer::new(""),
            ),
            None,
            labels.iter().map(|l| item(l)).collect(),
        )
    }

    #[test]
    fn code_action_sections_start_folded_and_unfold_on_demand() {
        let heading = Item {
            payload: Payload::Section("More".into()),
            ..item("More")
        };
        let mut p = popup(&[]);
        p.kind = Kind::CodeActions;
        p.set_items(vec![item("plain"), heading, item("one"), item("two")]);
        let shown = |p: &Popup| -> Vec<String> {
            p.shown
                .iter()
                .map(|(at, _)| p.items[*at].label.clone())
                .collect()
        };
        assert_eq!(shown(&p), ["plain", "More"]);
        p.toggle_section("More");
        assert_eq!(shown(&p), ["plain", "More", "one", "two"]);
        assert_eq!(p.selected_item().unwrap().label, "More");
        p.toggle_section("More");
        assert_eq!(shown(&p), ["plain", "More"]);
    }

    #[test]
    fn without_a_query_every_row_shows_in_order() {
        let p = popup(&["b", "a", "c"]);
        assert_eq!(p.shown.len(), 3);
        assert_eq!(p.selected_item().unwrap().label, "b");
    }

    #[test]
    fn typing_filters_and_ranks_and_resets_the_selection() {
        let mut p = popup(&["hashmap_len", "HashMap", "other"]).with_field();
        p.move_by(1);
        assert_eq!(p.selected, 1);
        assert!(p.type_text("hm"));
        assert_eq!(p.shown.len(), 2);
        assert_eq!(p.selected, 0, "the selection returns to the best match");
        assert_eq!(p.selected_item().unwrap().label, "HashMap");
        assert!(p.backspace() && p.backspace());
        assert_eq!(p.shown.len(), 3);
    }

    #[test]
    fn a_popup_without_a_field_ignores_typing() {
        let mut p = popup(&["a"]);
        assert!(!p.type_text("x"));
        assert!(!p.backspace());
    }

    #[test]
    fn the_selection_wraps_and_the_list_scrolls_with_it() {
        let labels: Vec<String> = (0..30).map(|i| format!("row {i}")).collect();
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let mut p = popup(&refs);
        p.move_by(-1);
        assert_eq!(p.selected, 29);
        assert_eq!(p.scroll, 30 - VISIBLE);
        p.move_by(1);
        assert_eq!((p.selected, p.scroll), (0, 0));
        p.page(15);
        assert_eq!(p.selected, 15);
        assert!(p.scroll <= 15 && 15 < p.scroll + VISIBLE);
        p.page(1000);
        assert_eq!(p.selected, 29);
    }

    #[test]
    fn scrolling_with_the_wheel_is_bounded() {
        let labels: Vec<String> = (0..15).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let mut p = popup(&refs);
        p.scroll_by(100);
        assert_eq!(p.scroll, 15 - VISIBLE);
        p.scroll_by(-100);
        assert_eq!(p.scroll, 0);
    }

    #[test]
    fn an_empty_popup_has_nothing_to_select() {
        let mut p = popup(&[]);
        p.move_by(1);
        p.page(1);
        assert!(p.selected_item().is_none());
    }

    #[test]
    fn reference_groups_fold_and_filter_without_taking_editor_text_after_navigation() {
        let path = std::path::PathBuf::from("a.rs");
        let mut p = popup(&[]);
        p.kind = Kind::References;
        p.query = Some(String::new());
        let mut a = item("alpha");
        a.payload = Payload::Place(Place::bytes(path.clone(), 0..1));
        let mut b = item("beta");
        b.payload = Payload::Place(Place::bytes(path.clone(), 2..3));
        let mut header = item("a.rs");
        header.payload = Payload::Group(path.clone().into());
        p.set_items(vec![header, a, b]);
        assert_eq!(p.shown.len(), 3);
        p.toggle_group(path.into());
        assert_eq!(p.shown.len(), 1);
        assert_eq!(p.view().rows[0].badge, "▸");
        assert!(p.type_text("alpha"));
        assert_eq!(p.shown.len(), 2);
        assert_eq!(p.view().rows[1].label, "alpha");
        p.panel_focused = false;
        assert!(!p.type_text("editor text"));
        assert!(!p.backspace());
    }

    #[test]
    fn reference_lines_read_later_fill_their_rows_and_keep_the_selection() {
        use loog_workspace_api::ResourceRef;
        let path = std::path::PathBuf::from("b.rs");
        let resource = ResourceRef::from(path.clone());
        let mut header = item("b.rs");
        header.payload = Payload::Group(resource.clone());
        let mut rows = vec![header];
        for line in [3usize, 7] {
            let mut row = item("");
            row.detail = line.to_string();
            row.payload = Payload::Place(Place::bytes(path.clone(), 0..1));
            rows.push(row);
        }
        let mut p = popup(&[]);
        p.kind = Kind::References;
        p.set_items(rows);
        p.select(2);
        let found = [((resource, 7usize), "let x = 1;".to_owned())].into();
        p.fill_previews(&found);
        assert_eq!(p.selected, 2, "the selection stays on its row");
        let labels: Vec<_> = p.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["b.rs", "", "let x = 1;"]);
    }

    #[test]
    fn the_panel_names_what_it_lists_in_its_header_and_count() {
        let path = std::path::PathBuf::from("a.rs");
        let mut header = item("a.rs");
        header.payload = Payload::Group(path.clone().into());
        let mut row = item("use");
        row.payload = Payload::Place(Place::bytes(path, 0..1));
        let mut p = popup(&[]);
        p.kind = Kind::References;
        p.set_items(vec![header, row]);
        let info = |p: &Popup| p.view().references.unwrap();
        assert_eq!(
            (info(&p).heading, info(&p).note.as_str()),
            ("REFERENCES", "1 reference")
        );
        p.listing = Listing::TypeDefinitions;
        assert_eq!(
            (info(&p).heading, info(&p).note.as_str()),
            ("TYPE DEFINITIONS", "1 type definition")
        );
    }

    #[test]
    fn folding_and_unfolding_keep_the_selection_on_the_heading() {
        use loog_workspace_api::ResourceRef;
        let files =
            ["a.rs", "b.rs", "c.rs"].map(|name| ResourceRef::from(std::path::PathBuf::from(name)));
        let mut rows = Vec::new();
        for resource in &files {
            let mut header = item("file");
            header.payload = Payload::Group(resource.clone());
            rows.push(header);
            for line in 0..3 {
                let mut row = item("use");
                row.payload =
                    Payload::Place(Place::resource_bytes(resource.clone(), line..line + 1));
                rows.push(row);
            }
        }
        let mut p = popup(&[]);
        p.kind = Kind::References;
        p.visible = 4;
        p.set_items(rows);
        // The heading of the second file is row 4.
        p.select(4);
        p.toggle_group(files[1].clone());
        assert_eq!(p.selected, 4, "folding keeps the highlight on the heading");
        p.toggle_group(files[1].clone());
        assert_eq!(p.selected, 4, "unfolding does too");
        // Toggling a heading selects it, as clicking it does.
        p.toggle_group(files[0].clone());
        assert!(matches!(
            p.selected_item().map(|item| &item.payload),
            Some(Payload::Group(group)) if *group == files[0]
        ));
    }

    #[test]
    fn folding_one_environment_group_does_not_fold_the_same_path_elsewhere() {
        use loog_workspace_api::{EnvironmentKey, ResourceRef};
        let resources = ["one", "two"].map(|name| {
            ResourceRef::provided(EnvironmentKey::new("provider", name).unwrap(), "/work/a")
                .unwrap()
        });
        let mut rows = Vec::new();
        for resource in &resources {
            let mut header = item("a");
            header.payload = Payload::Group(resource.clone());
            let mut entry = item("definition");
            entry.payload = Payload::Place(Place::resource_bytes(resource.clone(), 0..1));
            rows.extend([header, entry]);
        }
        let mut p = popup(&[]);
        p.kind = Kind::References;
        p.set_items(rows);
        p.toggle_group(resources[0].clone());
        assert_eq!(p.shown.len(), 3);
        assert!(p.shown.iter().any(|(index, _)| *index == 3));
        assert!(!p.shown.iter().any(|(index, _)| *index == 1));
    }
}
