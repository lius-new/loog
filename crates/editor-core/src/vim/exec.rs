//! Carrying out Normal and Visual mode commands through the editing core.

use std::ops::Range;

use crate::text::{
    Assoc, Edit, EditKind, EditorMut, Selection, TextBuffer, display_width, grapheme_width,
};

use super::command::{
    self, Action, Command, Context, InsertKind, Motion, Operator, Parsed, Simple, Target,
    TextObject,
};
use super::motion::{self, MotionKind, Moved, first_non_blank, last_char, normal_position};
use super::object::{self, Selected};
use super::register::{Register, RegisterKind, Store};
use super::search;
use super::{
    Change, CommandLine, Host, InsertSession, Key, LastSearch, LastVisual, Mode, PendingSearch,
    Request, ViewKey, Vim, VisualExtent, VisualKind,
};

/// Macro playback nested deeper than this stops, so a register that plays
/// itself can not run away.
const MAX_MACRO_DEPTH: usize = 20;

/// The text an operator acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Region {
    Chars(Range<usize>),
    /// First and last line.
    Lines(usize, usize),
    /// Lines and display columns; `right` is `usize::MAX` for `$` blocks.
    Block {
        first: usize,
        last: usize,
        left: usize,
        right: usize,
    },
}

impl Region {
    fn lines(&self, buffer: &TextBuffer) -> (usize, usize) {
        match *self {
            Region::Chars(ref range) => (
                buffer.line_of(range.start),
                buffer.line_of(range.end.saturating_sub(1).max(range.start)),
            ),
            Region::Lines(first, last) | Region::Block { first, last, .. } => (first, last),
        }
    }
}

/// Display width of the character at `offset`, at least one column.
fn char_width(buffer: &TextBuffer, offset: usize) -> usize {
    buffer
        .grapheme_at(offset)
        .filter(|grapheme| !grapheme.starts_with(['\r', '\n']))
        .map_or(1, |grapheme| {
            grapheme_width(grapheme, buffer.display_column(offset)).max(1)
        })
}

/// The region a visual selection covers. The selection's anchor and cursor
/// are on the first and last selected characters.
pub(super) fn visual_region(buffer: &TextBuffer, selection: Selection, kind: VisualKind) -> Region {
    let anchor = selection.anchor.unwrap_or(selection.cursor);
    let cursor = selection.cursor;
    let (start, end) = (anchor.min(cursor), anchor.max(cursor));
    let to_line_end = selection.preferred_column == Some(usize::MAX);
    match kind {
        VisualKind::Char => {
            let end = if to_line_end && end == cursor {
                buffer.line_range_with_break(buffer.line_of(end)).end
            } else if end < buffer.len() {
                buffer.next_grapheme(end)
            } else {
                end
            };
            Region::Chars(start..end)
        }
        VisualKind::Line => Region::Lines(buffer.line_of(start), buffer.line_of(end)),
        VisualKind::Block => {
            let (anchor_column, cursor_column) =
                (buffer.display_column(anchor), buffer.display_column(cursor));
            let right = if to_line_end {
                usize::MAX
            } else {
                (anchor_column + char_width(buffer, anchor))
                    .max(cursor_column + char_width(buffer, cursor))
            };
            Region::Block {
                first: buffer.line_of(start),
                last: buffer.line_of(end),
                left: anchor_column.min(cursor_column),
                right,
            }
        }
    }
}

pub(super) fn visual_ranges(
    buffer: &TextBuffer,
    selection: Selection,
    kind: VisualKind,
) -> Vec<Range<usize>> {
    region_ranges(buffer, &visual_region(buffer, selection, kind))
}

/// The ranges of text a region covers, one per line for blocks.
fn region_ranges(buffer: &TextBuffer, region: &Region) -> Vec<Range<usize>> {
    match *region {
        Region::Chars(ref range) => vec![range.clone()],
        Region::Lines(first, last) => {
            let lines = buffer.line_start(first)..buffer.line_range_with_break(last).end;
            vec![lines]
        }
        Region::Block {
            first,
            last,
            left,
            right,
        } => (first..=last)
            .filter_map(|line| buffer.display_column_range(line, left, right))
            .collect(),
    }
}

/// The register an operator fills from `region`.
fn region_register(buffer: &TextBuffer, region: &Region) -> Register {
    match *region {
        Region::Chars(ref range) => {
            Register::new(&buffer.text()[range.clone()], RegisterKind::Char)
        }
        Region::Lines(first, last) => {
            let mut text = (first..=last)
                .map(|line| buffer.line(line))
                .collect::<Vec<_>>()
                .join("\n");
            text.push('\n');
            Register::new(text, RegisterKind::Line)
        }
        Region::Block {
            first,
            last,
            left,
            right,
        } => {
            let pieces: Vec<&str> = (first..=last)
                .map(|line| {
                    buffer
                        .display_column_range(line, left, right)
                        .map_or("", |range| &buffer.text()[range])
                })
                .collect();
            Register::new(pieces.join("\n"), RegisterKind::Block)
        }
    }
}

/// The end of an inclusive motion ending on `offset`: after its character,
/// but never past the line's content.
fn inclusive_end(buffer: &TextBuffer, offset: usize) -> usize {
    if offset < buffer.line_end(buffer.line_of(offset)) {
        buffer.next_grapheme(offset)
    } else {
        offset
    }
}

/// The region between `from` and a motion's target, with Vim's rules for
/// exclusive motions that end at the start of a line (`:h exclusive`).
fn motion_region(buffer: &TextBuffer, from: usize, moved: Moved) -> Region {
    let (start, end) = (from.min(moved.offset), from.max(moved.offset));
    match moved.kind {
        MotionKind::Linewise => Region::Lines(buffer.line_of(start), buffer.line_of(end)),
        MotionKind::Inclusive => Region::Chars(start..inclusive_end(buffer, end)),
        MotionKind::Exclusive => {
            let (start_line, end_line) = (buffer.line_of(start), buffer.line_of(end));
            if end > start && end_line > start_line && end == buffer.line_start(end_line) {
                let previous = end_line - 1;
                if start <= first_non_blank(buffer, start_line) {
                    return Region::Lines(start_line, previous);
                }
                return Region::Chars(start..buffer.line_end(previous));
            }
            Region::Chars(start..end)
        }
    }
}

fn spaces(count: usize) -> String {
    " ".repeat(count)
}

fn leading_whitespace(buffer: &TextBuffer, line: usize) -> String {
    buffer
        .line(line)
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect()
}

/// Escape a literal word for a Vim search pattern.
fn escape_pattern(word: &str) -> String {
    let mut escaped = String::new();
    for c in word.chars() {
        if "\\.*[]~^$/".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// Whether the motion is a jump that `''` and `<C-o>` return from.
fn is_jump(motion: &Motion) -> bool {
    matches!(
        motion,
        Motion::FirstLine
            | Motion::LastLine
            | Motion::MatchPair
            | Motion::ParagraphForward
            | Motion::ParagraphBackward
            | Motion::SearchNext { .. }
            | Motion::SearchWord { .. }
            | Motion::Search { .. }
            | Motion::ScreenTop
            | Motion::ScreenMiddle
            | Motion::ScreenBottom
            | Motion::Mark { .. }
    )
}

fn changes_text(command: &Command) -> bool {
    match &command.action {
        Action::Operate(operator, _) => operator.changes_text(),
        Action::Simple(simple) => matches!(
            simple,
            Simple::Insert(_)
                | Simple::DeleteChar { .. }
                | Simple::Substitute
                | Simple::SubstituteLine
                | Simple::DeleteToEnd
                | Simple::ChangeToEnd
                | Simple::Join { .. }
                | Simple::ToggleCaseChar
                | Simple::Put { .. }
                | Simple::ReplaceChar(_)
                | Simple::ReplaceMode
                | Simple::VisualInsert { .. }
                | Simple::Increment(_)
        ),
        _ => false,
    }
}

impl Vim {
    // ---- Dispatch --------------------------------------------------------------

    pub(super) fn process_keys(&mut self, editor: &mut EditorMut<'_>, host: &mut dyn Host) {
        let context = if matches!(self.mode, Mode::Visual(_)) {
            Context::Visual
        } else {
            Context::Normal
        };
        match command::parse(&self.keys, context, self.recording.is_some()) {
            Parsed::Incomplete => {}
            Parsed::Invalid => {
                self.keys.clear();
                self.failed = true;
            }
            Parsed::Done(command) => {
                self.keys.clear();
                self.run(editor, host, command);
            }
            Parsed::Search {
                register,
                count,
                operator,
                forward,
            } => {
                self.keys.clear();
                self.command_line = Some(CommandLine {
                    prefix: if forward { '/' } else { '?' },
                    text: String::new(),
                    search: Some(PendingSearch {
                        register,
                        count,
                        operator,
                    }),
                    visual_lines: None,
                });
            }
        }
        if self.one_command
            && self.keys.is_empty()
            && self.command_line.is_none()
            && self.mode == Mode::Normal
        {
            // `<C-o>` in Insert mode: back to typing after one command.
            self.one_command = false;
            self.mode = Mode::Insert;
            self.record_insert(None);
        }
    }

    /// Run a complete command: one undo step for changes, remembered for `.`.
    pub(super) fn run(
        &mut self,
        editor: &mut EditorMut<'_>,
        host: &mut dyn Host,
        command: Command,
    ) {
        let changes = changes_text(&command);
        if changes && !self.group_open {
            editor.begin_group();
            self.group_open = true;
        }
        let visual = self.visual_extent(editor);
        let version = editor.version();
        self.execute(editor, host, &command);
        if self.is_inserting() {
            if let Some(session) = self.insert.as_mut() {
                session.visual = visual;
            }
            return;
        }
        if self.one_command {
            return;
        }
        if self.group_open {
            editor.end_group();
            self.group_open = false;
        }
        if changes && editor.version() != version {
            self.last_change = Some(Change {
                command,
                insert: None,
                visual,
            });
        }
        self.normalize(editor);
    }

    /// Keep the selection consistent with the mode: a Normal-mode cursor sits
    /// on a character and has no anchor.
    pub(super) fn normalize(&mut self, editor: &mut EditorMut<'_>) {
        let selection = editor.selection_state();
        match self.mode {
            Mode::Normal => {
                let cursor = normal_position(editor, selection.cursor);
                if cursor != selection.cursor || selection.anchor.is_some() {
                    editor.set_selection(Selection {
                        cursor,
                        anchor: None,
                        preferred_column: selection.preferred_column,
                        wrap_affinity: Default::default(),
                    });
                }
            }
            Mode::Visual(_) if selection.anchor.is_none() => {
                editor.set_selection(Selection {
                    anchor: Some(selection.cursor),
                    ..selection
                });
            }
            _ => {}
        }
    }

    fn execute(&mut self, editor: &mut EditorMut<'_>, host: &mut dyn Host, command: &Command) {
        match &command.action {
            Action::Move(motion) => self.move_cursor(editor, host, motion, command.count),
            Action::Select(object) => self.select_object(editor, *object, command.count),
            Action::Operate(operator, target) => {
                self.operate(editor, host, command, *operator, target)
            }
            Action::Simple(simple) => self.simple(editor, host, command, simple),
        }
    }

    fn set_cursor(&self, editor: &mut EditorMut<'_>, offset: usize) {
        editor.set_selection(Selection::caret(normal_position(editor, offset)));
    }
}

mod changes;
mod commands;
mod marks;
mod motions;
mod operators;

/// The keyword under or after the cursor on its line, with its start.
fn word_under_cursor(buffer: &TextBuffer, cursor: usize) -> Option<(usize, String)> {
    let line = buffer.line_range(buffer.line_of(cursor));
    let mut start = cursor;
    while start < line.end && motion::class(buffer, start, false) != 2 {
        start = buffer.next_grapheme(start);
    }
    if start >= line.end {
        return None;
    }
    while start > line.start && motion::class(buffer, buffer.prev_grapheme(start), false) == 2 {
        start = buffer.prev_grapheme(start);
    }
    let mut end = start;
    while end < line.end && motion::class(buffer, end, false) == 2 {
        end = buffer.next_grapheme(end);
    }
    Some((start, buffer.text()[start..end].to_owned()))
}

fn change_case(text: &str, operator: Operator) -> String {
    match operator {
        Operator::Lowercase => text.to_lowercase(),
        Operator::Uppercase => text.to_uppercase(),
        _ => text
            .chars()
            .flat_map(|c| {
                if c.is_uppercase() {
                    c.to_lowercase().collect::<Vec<_>>()
                } else {
                    c.to_uppercase().collect::<Vec<_>>()
                }
            })
            .collect(),
    }
}
