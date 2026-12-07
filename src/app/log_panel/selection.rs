//! Text selection in the Output list: dragging within and across lines, and copying.
//!
//! Only the message column is selectable. The time and level columns are labels
//! drawn beside each line, not part of what a process wrote, so they are not copied.

use unicode_width::UnicodeWidthChar;

use super::*;

/// A position in the filtered line list: the line, and a character offset in its text.
pub type Position = (usize, usize);

/// What is selected, and in which view of which channel, so that a selection
/// does not carry over to other lines when the channel, level or filter changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    pub channel: ChannelId,
    pub level: Level,
    pub needle: String,
    pub anchor: Position,
    pub head: Position,
}

impl Selection {
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// The two ends in reading order.
    pub fn ordered(&self) -> (Position, Position) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    pub fn is_for(&self, channel: &ChannelId, level: Level, needle: &str) -> bool {
        &self.channel == channel && self.level == level && self.needle == needle
    }
}

/// Monospace cells a character covers: wide characters take two.
fn cells(c: char) -> usize {
    c.width().unwrap_or(0)
}

/// Cells before character `index` of `text`.
pub fn cells_before(text: &str, index: usize) -> usize {
    text.chars().take(index).map(cells).sum()
}

/// The character offset whose cell range holds `cell`, rounding to the nearer edge.
pub fn index_at_cell(text: &str, cell: f32) -> usize {
    let mut start = 0.0_f32;
    for (index, c) in text.chars().enumerate() {
        let width = cells(c) as f32;
        if cell < start + width / 2.0 {
            return index;
        }
        start += width;
    }
    text.chars().count()
}

/// The selected text of `lines`, which start at line `first` of the list.
/// Lines that fall outside `lines` are skipped.
pub fn selected_text(lines: &[&str], first: usize, from: Position, to: Position) -> String {
    let mut out = Vec::new();
    for line in from.0..=to.0 {
        let Some(text) = line.checked_sub(first).and_then(|i| lines.get(i)) else {
            continue;
        };
        let length = text.chars().count();
        let start = if line == from.0 {
            from.1.min(length)
        } else {
            0
        };
        let end = if line == to.0 {
            to.1.min(length)
        } else {
            length
        };
        out.push(
            text.chars()
                .skip(start)
                .take(end.saturating_sub(start))
                .collect::<String>(),
        );
    }
    out.join("\n")
}

/// The current selection if it still describes the lines the list shows.
pub fn current(app: &super::super::state::AppState) -> Option<Selection> {
    let panel = &app.log_panel;
    let selection = panel.selection.as_ref()?;
    let channels = output::hub().channels();
    let shown = panel.shown(&channels)?;
    let level = panel.level(&channels, Some(&shown));
    selection
        .is_for(&shown, level, panel.needle())
        .then(|| selection.clone())
}

/// The text of the current selection, if any.
pub fn text(app: &super::super::state::AppState) -> Option<String> {
    let selection = current(app).filter(|s| !s.is_empty())?;
    let (from, to) = selection.ordered();
    let (_, lines) = output::hub().window(
        &selection.channel,
        selection.level,
        &selection.needle,
        from.0,
        to.0 - from.0 + 1,
    );
    let owned: Vec<String> = lines.iter().map(|l| l.text.to_string()).collect();
    let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
    Some(selected_text(&refs, from.0, from, to))
}

/// Copies or clears the selection for the shortcuts of the Output context.
pub(crate) fn key_action(
    state: &AppContext,
    action: crate::features::keymap::action::Action,
    clipboard: lgui::services::ClipboardHandle,
) -> bool {
    use crate::features::keymap::action::Action;
    let app = state.get();
    if current(&app).is_none_or(|s| s.is_empty()) {
        return false;
    }
    match action {
        Action::Copy => {
            let Some(text) = text(&app) else {
                return false;
            };
            drop(app);
            if let Err(error) = clipboard.write_text(&text) {
                state.update(|app| app.show_error(format!("Clipboard: {error}")));
            }
            true
        }
        Action::SelectAll => {
            let Some(selection) = current(&app) else {
                return false;
            };
            let (total, _) =
                output::hub().window(&selection.channel, selection.level, &selection.needle, 0, 0);
            let (_, last) = output::hub().window(
                &selection.channel,
                selection.level,
                &selection.needle,
                total.saturating_sub(1),
                1,
            );
            let end = (
                total.saturating_sub(1),
                last.first().map_or(0, |l| l.text.chars().count()),
            );
            drop(app);
            state.update(move |app| {
                if let Some(s) = app.log_panel.selection.as_mut() {
                    s.anchor = (0, 0);
                    s.head = end;
                }
            });
            true
        }
        Action::Cancel => {
            drop(app);
            state.update(|app| app.log_panel.selection = None);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_within_a_line() {
        assert_eq!(selected_text(&["hello world"], 0, (0, 2), (0, 7)), "llo w");
    }

    #[test]
    fn copies_across_lines_keeping_newlines() {
        let lines = ["first line", "middle", "last line"];
        assert_eq!(
            selected_text(&lines, 0, (0, 6), (2, 4)),
            "line\nmiddle\nlast"
        );
    }

    #[test]
    fn offsets_past_the_end_stop_at_the_line() {
        assert_eq!(selected_text(&["ab", "cd"], 0, (0, 1), (1, 99)), "b\ncd");
    }

    #[test]
    fn windows_start_at_their_first_line() {
        assert_eq!(selected_text(&["b", "c"], 5, (5, 0), (6, 1)), "b\nc");
    }

    #[test]
    fn pixels_map_to_the_nearer_character_edge() {
        assert_eq!(index_at_cell("abcd", 0.4), 0);
        assert_eq!(index_at_cell("abcd", 0.6), 1);
        assert_eq!(index_at_cell("abcd", 99.0), 4);
        // A wide character covers two cells.
        assert_eq!(index_at_cell("中a", 1.2), 1);
        assert_eq!(cells_before("中a", 1), 2);
    }
}

/// Whether the Output list has text selected, for the key context.
pub(crate) fn has_selection(app: &super::super::state::AppState) -> bool {
    current(app).is_some_and(|s| !s.is_empty())
}
