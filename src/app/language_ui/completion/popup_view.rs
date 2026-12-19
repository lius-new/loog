//! The completion popup's rows, kind names and badges.

use super::*;

/// Rows beyond the ones on screen that still set the width of the list.
pub(super) const SAMPLE_ROWS: usize = 40;

/// How the list is drawn.
pub fn view(session: &Session) -> crate::ui::editor::popup::View {
    use crate::ui::editor::popup::{Row, View};
    // Only the rows on screen are built, as a long list (a server may offer thousands
    // of names) would otherwise be rebuilt and measured in full on every frame. The
    // first few more fix the width, so it does not change as the list scrolls.
    let first = session.scroll.min(session.shown.len());
    let last = (first + super::super::popup::VISIBLE).min(session.shown.len());
    let row = |shown: &Shown| {
        {
            let item = &session.data.entries[shown.entry].item;
            Row {
                label: item.label.clone(),
                detail: {
                    let detail = item
                        .label_detail
                        .clone()
                        .or_else(|| item.detail.clone())
                        .unwrap_or_default()
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .to_owned();
                    // Without a signature or source, name the kind, so the right
                    // edge of every row reads the same.
                    if detail.trim().is_empty() {
                        kind_name(item.kind).to_owned()
                    } else {
                        detail
                    }
                },
                badge: kind_badge(item.kind),
                matches: shown.positions.clone(),
                faint: item.deprecated,
                tag: if item.additional_edits.is_empty() {
                    ""
                } else {
                    "auto-import"
                },
            }
        }
    };
    let rows: Vec<Row> = session.shown[first..last].iter().map(row).collect();
    let sample: Vec<Row> = session.shown[..session.shown.len().min(SAMPLE_ROWS)]
        .iter()
        .map(row)
        .collect();
    View {
        panel: false,
        rows: rows.into(),
        offset: first,
        total: session.shown.len(),
        sample: if first == 0 {
            Default::default()
        } else {
            sample.into()
        },
        show_badge_column: session
            .shown
            .iter()
            .any(|shown| !kind_badge(session.data.entries[shown.entry].item.kind).is_empty()),
        selected: session.selected,
        scroll: session.scroll,
        visible: super::super::popup::VISIBLE,
        query: None,
        title: None,
        empty: String::new(),
        anchor: Some(session.data.word_start),
        footer: true,
        hint: crate::ui::editor::popup::Hint::ACCEPT,
        references: None,
        field: Default::default(),
    }
}

/// The name of a `CompletionItemKind`, for rows that have nothing else to say.
pub fn kind_name(kind: Option<u32>) -> &'static str {
    match kind {
        Some(1) => "text",
        Some(2) => "method",
        Some(3) => "function",
        Some(4) => "constructor",
        Some(5) => "field",
        Some(6) => "variable",
        Some(7) => "class",
        Some(8) => "interface",
        Some(9) => "module",
        Some(10) => "property",
        Some(11) => "unit",
        Some(12) => "value",
        Some(13) => "enum",
        Some(14) | Some(21) => "keyword",
        Some(15) => "snippet",
        Some(17) => "file",
        Some(19) => "folder",
        Some(20) => "member",
        Some(22) => "struct",
        Some(23) => "event",
        Some(24) => "operator",
        Some(25) => "type",
        _ => "",
    }
}

/// A short name for a `CompletionItemKind`.
pub fn kind_badge(kind: Option<u32>) -> &'static str {
    match kind {
        Some(1) => "t",
        Some(2) => "m",
        Some(3) => "fn",
        Some(4) => "c",
        Some(5) => "f",
        Some(6) => "v",
        Some(7) => "C",
        Some(8) => "I",
        Some(9) => "{}",
        Some(10) => "p",
        Some(11) => "u",
        Some(12) => "V",
        Some(13) => "E",
        Some(14) => "k",
        Some(15) => "sn",
        Some(17) => "F",
        Some(19) => "D",
        Some(20) => "e",
        Some(21) => "k",
        Some(22) => "S",
        Some(23) => "ev",
        Some(24) => "op",
        Some(25) => "T",
        _ => "",
    }
}
