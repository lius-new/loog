//! Vim execution: text objects.

use super::*;

impl Vim {
    // ---- Text objects ----------------------------------------------------------

    pub(super) fn eval_object(
        &self,
        buffer: &TextBuffer,
        offset: usize,
        object: TextObject,
        count: Option<usize>,
    ) -> Option<Selected> {
        let n = count.unwrap_or(1).max(1);
        match object {
            TextObject::Word { around, big } => object::word(buffer, offset, n, around, big),
            TextObject::Quote { around, quote } => object::quote(buffer, offset, quote, around),
            TextObject::Bracket {
                around,
                open,
                close,
            } => object::bracket(buffer, offset, open, close, n, around),
            TextObject::Paragraph { around } => object::paragraph(buffer, offset, n, around),
            TextObject::Sentence { around } => object::sentence(buffer, offset, n, around),
            TextObject::Tag { around } => object::tag(buffer, offset, n, around),
        }
    }

    /// A text object typed in Visual mode selects it.
    pub(super) fn select_object(
        &mut self,
        editor: &mut EditorMut<'_>,
        object: TextObject,
        count: Option<usize>,
    ) {
        let cursor = editor.cursor();
        let Some(selected) = self.eval_object(editor, cursor, object, count) else {
            self.failed = true;
            return;
        };
        if selected.range.is_empty() {
            return;
        }
        if selected.linewise {
            self.mode = Mode::Visual(VisualKind::Line);
        }
        let last = editor.prev_grapheme(selected.range.end);
        editor.set_selection(Selection::spanning(
            selected.range.start,
            last.max(selected.range.start),
        ));
    }

    // ---- Operators -------------------------------------------------------------

    pub(super) fn operate(
        &mut self,
        editor: &mut EditorMut<'_>,
        host: &mut dyn Host,
        command: &Command,
        operator: Operator,
        target: &Target,
    ) {
        let selection = editor.selection_state();
        let cursor = selection.cursor;
        let visual = match self.mode {
            Mode::Visual(kind) => Some(kind),
            _ => None,
        };
        let region = match target {
            Target::Visual => {
                let Some(kind) = visual else {
                    return;
                };
                visual_region(editor, selection, kind)
            }
            Target::Lines => match visual {
                Some(kind) => {
                    let (first, last) = visual_region(editor, selection, kind).lines(editor);
                    Region::Lines(first, last)
                }
                None => {
                    let line = editor.line_of(cursor);
                    let last =
                        (line + command.count.unwrap_or(1).max(1) - 1).min(editor.line_count() - 1);
                    Region::Lines(line, last)
                }
            },
            Target::Motion(motion) => {
                let Some(moved) = self.eval_motion(
                    editor,
                    selection,
                    host,
                    motion,
                    command.count,
                    Some(operator),
                ) else {
                    self.failed = true;
                    return;
                };
                motion_region(editor, cursor, moved)
            }
            Target::Object(object) => {
                let Some(selected) = self.eval_object(editor, cursor, *object, command.count)
                else {
                    self.failed = true;
                    return;
                };
                if selected.linewise {
                    let last = editor.line_of(
                        selected
                            .range
                            .end
                            .saturating_sub(1)
                            .max(selected.range.start),
                    );
                    Region::Lines(editor.line_of(selected.range.start), last)
                } else {
                    Region::Chars(selected.range)
                }
            }
        };
        if let Some(kind) = visual {
            self.remember_visual(editor, kind);
            self.mode = Mode::Normal;
        }
        let shifts = if visual.is_some() {
            command.count.unwrap_or(1).max(1)
        } else {
            1
        };
        self.apply_operator(editor, host, command, operator, region, shifts);
    }

    pub(super) fn apply_operator(
        &mut self,
        editor: &mut EditorMut<'_>,
        host: &mut dyn Host,
        command: &Command,
        operator: Operator,
        region: Region,
        shifts: usize,
    ) {
        let cursor = editor.cursor();
        match operator {
            Operator::Yank => {
                let register = region_register(editor, &region);
                self.store(command.register, register, Store::Yank, host);
                let offset = match region {
                    Region::Chars(ref range) => range.start,
                    Region::Lines(first, _) => {
                        if editor.line_of(cursor) == first {
                            cursor
                        } else {
                            motion::at_column(editor, first, editor.display_column(cursor))
                        }
                    }
                    Region::Block { first, left, .. } => {
                        editor.offset_at_display_column(first, left)
                    }
                };
                self.set_cursor(editor, offset);
            }
            Operator::Fold => {
                let (first, last) = region.lines(editor);
                host.request(Request::FoldLines { first, last });
                let offset = if editor.line_of(cursor) == first {
                    cursor
                } else {
                    motion::at_column(editor, first, editor.display_column(cursor))
                };
                self.set_cursor(editor, offset);
            }
            Operator::Delete => {
                let register = region_register(editor, &region);
                self.store(command.register, register, Store::Delete, host);
                let offset = self.delete_region(editor, &region);
                self.set_cursor(editor, offset);
            }
            Operator::Change => {
                let register = region_register(editor, &region);
                self.store(command.register, register, Store::Delete, host);
                let (offset, block) = self.change_region(editor, &region);
                self.start_insert(editor, offset, Some(command.clone()), 1, None, false);
                if let Some(session) = self.insert.as_mut() {
                    session.block = block;
                }
            }
            Operator::Indent | Operator::Outdent => {
                let (first, last) = region.lines(editor);
                self.shift_lines(editor, first, last, operator == Operator::Indent, shifts);
                let offset = first_non_blank(editor, first);
                self.set_cursor(editor, offset);
            }
            Operator::Lowercase | Operator::Uppercase | Operator::ToggleCase => {
                let ranges = region_ranges(editor, &region);
                let start = ranges.first().map_or(cursor, |range| range.start);
                let edits = ranges
                    .into_iter()
                    .filter_map(|range| {
                        let text = &editor.text()[range.clone()];
                        let changed = change_case(text, operator);
                        (changed != text).then(|| Edit::replace(range, changed))
                    })
                    .collect();
                let _ = editor.edit(EditKind::Other, edits, |_, _| Selection::caret(start));
                let offset = match region {
                    Region::Lines(first, _) if editor.line_of(cursor) != first => {
                        first_non_blank(editor, first)
                    }
                    Region::Lines(..) => cursor,
                    _ => start,
                };
                self.set_cursor(editor, offset);
            }
        }
    }

    /// Delete a region and return where the cursor goes.
    pub(super) fn delete_region(&mut self, editor: &mut EditorMut<'_>, region: &Region) -> usize {
        match *region {
            Region::Chars(ref range) => {
                let start = range.start;
                let _ = editor.edit(
                    EditKind::Other,
                    vec![Edit::delete(range.clone())],
                    |_, _| Selection::caret(start),
                );
                start
            }
            Region::Lines(first, last) => {
                let mut range = editor.line_start(first)..editor.line_range_with_break(last).end;
                let ends_without_break = range.end == editor.line_end(last);
                if ends_without_break && first > 0 {
                    range.start = editor.line_end(first - 1);
                }
                let _ = editor.edit(EditKind::Other, vec![Edit::delete(range)], |_, _| {
                    Selection::caret(0)
                });
                let line = first.min(editor.line_count() - 1);
                first_non_blank(editor, line)
            }
            Region::Block { .. } => {
                let ranges = region_ranges(editor, region);
                let Some(start) = ranges.first().map(|range| range.start) else {
                    return editor.cursor();
                };
                let edits = ranges.into_iter().map(Edit::delete).collect();
                let _ = editor.edit(EditKind::Other, edits, |_, _| Selection::caret(start));
                start
            }
        }
    }

    /// Delete a region for `c` and return where typing starts, with the block
    /// to replicate the typing onto.
    pub(super) fn change_region(
        &mut self,
        editor: &mut EditorMut<'_>,
        region: &Region,
    ) -> (usize, Option<crate::vim::BlockInsert>) {
        match *region {
            Region::Chars(ref range) => {
                let start = range.start;
                let _ = editor.edit(
                    EditKind::Other,
                    vec![Edit::delete(range.clone())],
                    |_, _| Selection::caret(start),
                );
                (start, None)
            }
            Region::Lines(first, last) => {
                let indent = leading_whitespace(editor, first);
                let start = editor.line_start(first);
                let range = start..editor.line_end(last);
                let _ = editor.edit(
                    EditKind::Other,
                    vec![Edit::replace(range, indent.clone())],
                    |_, _| Selection::caret(start),
                );
                (start + indent.len(), None)
            }
            Region::Block {
                first,
                last,
                left,
                right,
            } => {
                let start = self.delete_region(editor, region);
                let offset = if editor.line_of(start) == first {
                    start
                } else {
                    editor.offset_at_display_column(first, left)
                };
                let block = (last > first).then_some(crate::vim::BlockInsert {
                    lines: (first + 1, last),
                    column: left,
                    to_line_end: right == usize::MAX,
                });
                (offset, block)
            }
        }
    }

    pub(super) fn shift_lines(
        &mut self,
        editor: &mut EditorMut<'_>,
        first: usize,
        last: usize,
        indent: bool,
        times: usize,
    ) {
        let edits: Vec<Edit> = (first..=last)
            .filter_map(|line| {
                let start = editor.line_start(line);
                let content = editor.line(line);
                if indent {
                    return (!content.is_empty())
                        .then(|| Edit::insert(start, editor.options().indent().repeat(times)));
                }
                let mut remove = 0;
                for _ in 0..times {
                    let rest = &content[remove..];
                    remove += if rest.starts_with('\t') {
                        1
                    } else {
                        rest.chars()
                            .take(editor.options().indent_size)
                            .take_while(|c| *c == ' ')
                            .count()
                    };
                }
                (remove > 0).then(|| Edit::delete(start..start + remove))
            })
            .collect();
        let cursor = editor.cursor();
        let _ = editor.edit(EditKind::Other, edits, |changes, _| {
            Selection::caret(changes.map(cursor, Assoc::Before))
        });
    }

    pub(in crate::vim) fn store(
        &mut self,
        name: Option<char>,
        register: Register,
        how: Store,
        host: &mut dyn Host,
    ) {
        if let Err(error) =
            self.registers
                .store(name, register, how, self.options.system_clipboard, host)
        {
            self.show_message(error, true);
        }
    }

    pub(in crate::vim) fn read_register(
        &mut self,
        name: Option<char>,
        host: &mut dyn Host,
    ) -> Option<Register> {
        match self
            .registers
            .get(name, self.options.system_clipboard, host)
        {
            Ok(Some(register)) => Some(register),
            Ok(None) => {
                let name = name.unwrap_or('"');
                self.show_message(format!("E353: Nothing in register {name}"), true);
                None
            }
            Err(error) => {
                self.show_message(error, true);
                None
            }
        }
    }
}
