//! Vim execution: changes.

use super::*;

impl Vim {
    // ---- Changes ---------------------------------------------------------------

    pub(super) fn join(
        &mut self,
        editor: &mut EditorMut<'_>,
        count: usize,
        counted: bool,
        spaces: bool,
    ) {
        let (first, mut last) = match self.mode {
            Mode::Visual(kind) => {
                let lines = visual_region(editor, editor.selection_state(), kind).lines(editor);
                self.mode = Mode::Normal;
                lines
            }
            _ => {
                let line = editor.line_of(editor.cursor());
                (line, line + if counted { count.max(2) - 1 } else { 1 })
            }
        };
        if last == first {
            last += 1;
        }
        let last = last.min(editor.line_count() - 1);
        if last <= first {
            self.failed = true;
            return;
        }
        let mut edits = Vec::new();
        for line in first..last {
            let start = editor.line_end(line);
            let next = line + 1;
            let end = if spaces {
                first_non_blank(editor, next)
            } else {
                editor.line_start(next)
            };
            let current = editor.line(line);
            let following = &editor.text()[end..editor.line_end(next)];
            let separator = if !spaces
                || current.is_empty()
                || current.ends_with([' ', '\t'])
                || following.is_empty()
                || following.starts_with(')')
            {
                ""
            } else {
                " "
            };
            edits.push(Edit::replace(start..end, separator));
        }
        let join_point = edits.last().map_or(0, |edit| edit.range.start);
        let _ = editor.edit(EditKind::Other, edits, |changes, _| {
            Selection::caret(changes.map(join_point, Assoc::Before))
        });
    }

    pub(super) fn toggle_case_chars(&mut self, editor: &mut EditorMut<'_>, count: usize) {
        let cursor = editor.cursor();
        let end_of_line = editor.line_end(editor.line_of(cursor));
        if cursor >= end_of_line {
            self.failed = true;
            return;
        }
        let mut end = cursor;
        for _ in 0..count {
            if end >= end_of_line {
                break;
            }
            end = editor.next_grapheme(end);
        }
        let changed = change_case(&editor.text()[cursor..end], Operator::ToggleCase);
        let _ = editor.edit(
            EditKind::Other,
            vec![Edit::replace(cursor..end, changed)],
            |changes, buffer| {
                let end = changes.new_extent().map_or(cursor, |range| range.end);
                Selection::caret(end.min(last_char(buffer, buffer.line_of(cursor))))
            },
        );
    }

    pub(super) fn replace_chars(
        &mut self,
        editor: &mut EditorMut<'_>,
        count: usize,
        replacement: char,
    ) {
        let cursor = editor.cursor();
        let end_of_line = editor.line_end(editor.line_of(cursor));
        let mut end = cursor;
        for _ in 0..count {
            if end >= end_of_line {
                self.failed = true;
                return;
            }
            end = editor.next_grapheme(end);
        }
        if replacement == '\n' {
            let newline = editor.line_ending();
            let _ = editor.edit(
                EditKind::Other,
                vec![Edit::replace(cursor..end, newline)],
                |_, _| Selection::caret(cursor + newline.len()),
            );
            return;
        }
        let text = replacement.to_string().repeat(count);
        let _ = editor.edit(
            EditKind::Other,
            vec![Edit::replace(cursor..end, text.clone())],
            |_, _| Selection::caret(cursor + text.len() - replacement.len_utf8()),
        );
    }

    pub(super) fn replace_visual(&mut self, editor: &mut EditorMut<'_>, replacement: char) {
        let Mode::Visual(kind) = self.mode else {
            return;
        };
        let region = visual_region(editor, editor.selection_state(), kind);
        self.remember_visual(editor, kind);
        self.mode = Mode::Normal;
        let ranges = region_ranges(editor, &region);
        let start = ranges.first().map_or(editor.cursor(), |range| range.start);
        let edits = ranges
            .into_iter()
            .map(|range| {
                let text: String = editor.text()[range.clone()]
                    .chars()
                    .map(|c| {
                        if c == '\n' || c == '\r' {
                            c
                        } else {
                            replacement
                        }
                    })
                    .collect();
                Edit::replace(range, text)
            })
            .collect();
        let _ = editor.edit(EditKind::Other, edits, |_, _| Selection::caret(start));
        self.set_cursor(editor, start);
    }

    pub(super) fn put(
        &mut self,
        editor: &mut EditorMut<'_>,
        host: &mut dyn Host,
        name: Option<char>,
        before: bool,
        count: usize,
    ) {
        let Some(register) = self.read_register(name, host) else {
            self.failed = true;
            return;
        };
        let newline = editor.line_ending();
        let cursor = editor.cursor();
        let line = editor.line_of(cursor);
        match register.kind {
            RegisterKind::Char => {
                let text = register.text.repeat(count).replace('\n', newline);
                let at = if before || cursor >= editor.line_end(line) {
                    cursor
                } else {
                    editor.next_grapheme(cursor)
                };
                let multiline = text.contains('\n');
                let _ = editor.edit(
                    EditKind::Other,
                    vec![Edit::insert(at, text.clone())],
                    |_, buffer| {
                        Selection::caret(if multiline || text.is_empty() {
                            at
                        } else {
                            buffer.prev_grapheme(at + text.len())
                        })
                    },
                );
            }
            RegisterKind::Line => {
                let mut body = register.text.clone();
                if !body.ends_with('\n') {
                    body.push('\n');
                }
                let body = body.repeat(count).replace('\n', newline);
                let (at, text, target) = if before {
                    (editor.line_start(line), body, line)
                } else {
                    let end = editor.line_range_with_break(line).end;
                    if end == editor.line_end(line) {
                        let trimmed = body.strip_suffix(newline).unwrap_or(&body);
                        (end, format!("{newline}{trimmed}"), line + 1)
                    } else {
                        (end, body, line + 1)
                    }
                };
                let _ = editor.edit(
                    EditKind::Other,
                    vec![Edit::insert(at, text)],
                    |_, buffer| Selection::caret(first_non_blank(buffer, target)),
                );
            }
            RegisterKind::Block => self.put_block(editor, &register, before, count),
        }
    }

    pub(super) fn put_block(
        &mut self,
        editor: &mut EditorMut<'_>,
        register: &Register,
        before: bool,
        count: usize,
    ) {
        let pieces: Vec<String> = register
            .text
            .split('\n')
            .map(|piece| piece.repeat(count))
            .collect();
        let width = pieces
            .iter()
            .map(|piece| display_width(piece))
            .max()
            .unwrap_or(0);
        let cursor = editor.cursor();
        let line = editor.line_of(cursor);
        let column = editor.display_column(cursor)
            + if before || cursor >= editor.line_end(line) {
                0
            } else {
                char_width(editor, cursor)
            };
        let newline = editor.line_ending();
        let last = editor.line_count() - 1;
        let mut edits: Vec<Edit> = Vec::new();
        let mut appended = String::new();
        for (index, piece) in pieces.iter().enumerate() {
            let target = line + index;
            if target > last {
                appended.push_str(newline);
                appended.push_str(&spaces(column));
                appended.push_str(piece);
                continue;
            }
            let line_width = editor.line_display_width(target);
            let edit = if line_width < column {
                Edit::insert(
                    editor.line_end(target),
                    format!("{}{piece}", spaces(column - line_width)),
                )
            } else {
                let at = editor.offset_at_display_column(target, column);
                let padding = if at < editor.line_end(target) {
                    spaces(width - display_width(piece))
                } else {
                    String::new()
                };
                Edit::insert(at, format!("{piece}{padding}"))
            };
            edits.push(edit);
        }
        if !appended.is_empty() {
            let end = editor.len();
            match edits.last_mut() {
                Some(edit) if edit.range.start == end => edit.text.push_str(&appended),
                _ => edits.push(Edit::insert(end, appended)),
            }
        }
        let first_at = edits.first().map_or(cursor, |edit| edit.range.start);
        let _ = editor.edit(EditKind::Other, edits, |changes, _| {
            Selection::caret(changes.map(first_at, Assoc::Before))
        });
    }

    /// `p` in Visual mode: replace the selection with a register; the replaced
    /// text goes to the unnamed register.
    pub(super) fn visual_put(
        &mut self,
        editor: &mut EditorMut<'_>,
        host: &mut dyn Host,
        name: Option<char>,
        count: usize,
    ) {
        let Mode::Visual(kind) = self.mode else {
            return;
        };
        let Some(register) = self.read_register(name, host) else {
            self.failed = true;
            return;
        };
        let region = visual_region(editor, editor.selection_state(), kind);
        self.remember_visual(editor, kind);
        self.mode = Mode::Normal;
        let replaced = region_register(editor, &region);
        let newline = editor.line_ending();
        let body = register.text.repeat(count).replace('\n', newline);
        let edits = match (&region, register.kind) {
            (Region::Lines(first, last), _) => {
                let range = editor.line_start(*first)..editor.line_end(*last);
                let text = body.strip_suffix(newline).unwrap_or(&body).to_owned();
                vec![Edit::replace(range, text)]
            }
            (Region::Chars(range), RegisterKind::Line) => {
                let trimmed = body.strip_suffix(newline).unwrap_or(&body);
                vec![Edit::replace(
                    range.clone(),
                    format!("{newline}{trimmed}{newline}"),
                )]
            }
            _ => {
                let ranges = region_ranges(editor, &region);
                let Some(first) = ranges.first().cloned() else {
                    return;
                };
                let mut edits = vec![Edit::replace(first, body)];
                edits.extend(ranges.into_iter().skip(1).map(Edit::delete));
                edits
            }
        };
        let start = edits
            .first()
            .map_or(editor.cursor(), |edit| edit.range.start);
        let _ = editor.edit(EditKind::Other, edits, |_, _| Selection::caret(start));
        let line = editor.line_of(start);
        let offset = if register.kind == RegisterKind::Line {
            first_non_blank(
                editor,
                line + usize::from(matches!(region, Region::Chars(_))),
            )
        } else {
            start
        };
        self.set_cursor(editor, offset);
        self.store(None, replaced, Store::Delete, host);
    }

    pub(super) fn undo(&mut self, editor: &mut EditorMut<'_>, count: usize, redo: bool) {
        let mut restored = None;
        for _ in 0..count {
            let range = if redo { editor.redo() } else { editor.undo() };
            match range {
                Some(range) => restored = Some(range),
                None => break,
            }
        }
        match restored {
            Some(range) => self.set_cursor(editor, range.start),
            None => {
                self.failed = true;
                self.show_message(
                    if redo {
                        "Already at newest change"
                    } else {
                        "Already at oldest change"
                    },
                    false,
                );
            }
        }
    }

    /// `.`: repeat the last change at the cursor, typed text included.
    pub(super) fn repeat(
        &mut self,
        editor: &mut EditorMut<'_>,
        host: &mut dyn Host,
        count: Option<usize>,
    ) {
        let Some(change) = self.last_change.clone() else {
            self.failed = true;
            return;
        };
        let mut command = change.command.clone();
        if count.is_some() {
            command.count = count;
        }
        let opened = !self.group_open;
        if opened {
            editor.begin_group();
            self.group_open = true;
        }
        if let Some(extent) = change.visual {
            self.select_extent(editor, extent);
        }
        self.run(editor, host, command);
        if let Some(events) = change.insert
            && self.is_inserting()
        {
            for event in events {
                self.insert_event(editor, event);
            }
            self.finish_insert(editor, true);
        }
        if opened && self.group_open {
            editor.end_group();
            self.group_open = false;
        }
    }

    pub(super) fn increment(&mut self, editor: &mut EditorMut<'_>, delta: i64) {
        let cursor = editor.cursor();
        let range = editor.line_range(editor.line_of(cursor));
        let text = &editor.text()[range.clone()];
        let from = cursor - range.start;
        // The number under or after the cursor, with a minus sign directly
        // before it.
        let bytes = text.as_bytes();
        let mut start = if bytes.get(from).is_some_and(u8::is_ascii_digit) {
            from
        } else {
            let Some(found) = text[from..].find(|c: char| c.is_ascii_digit()) else {
                self.failed = true;
                return;
            };
            from + found
        };
        while start > 0 && bytes[start - 1].is_ascii_digit() {
            start -= 1;
        }
        let mut end = start;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        if start > 0 && bytes[start - 1] == b'-' {
            start -= 1;
        }
        let Ok(value) = text[start..end].parse::<i64>() else {
            self.failed = true;
            return;
        };
        let replacement = value.saturating_add(delta).to_string();
        let range = range.start + start..range.start + end;
        let at = range.start;
        let _ = editor.edit(
            EditKind::Other,
            vec![Edit::replace(range, replacement.clone())],
            |_, _| Selection::caret(at + replacement.len() - 1),
        );
    }
}
