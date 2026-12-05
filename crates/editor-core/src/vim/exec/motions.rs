//! Vim execution: motions.

use super::*;

/// What every motion family reads about the selection and the pending command.
#[derive(Clone, Copy)]
pub(super) struct MotionCx<'a> {
    buffer: &'a TextBuffer,
    selection: Selection,
    cursor: usize,
    n: usize,
    line: usize,
    last: usize,
    pending: bool,
    count: Option<usize>,
    operator: Option<Operator>,
}

impl MotionCx<'_> {
    /// The column vertical motions aim for: the remembered one, else the cursor's.
    pub(super) fn column(&self) -> usize {
        self.selection
            .preferred_column
            .unwrap_or_else(|| self.buffer.display_column(self.cursor))
    }

    pub(super) fn vertical(&self, target: usize) -> Moved {
        Moved {
            offset: motion::at_column(self.buffer, target, self.column()),
            kind: MotionKind::Linewise,
            column: Some(self.column()),
        }
    }
}

impl Vim {
    // ---- Motions ---------------------------------------------------------------

    pub(super) fn move_cursor(
        &mut self,
        editor: &mut EditorMut<'_>,
        host: &mut dyn Host,
        motion: &Motion,
        count: Option<usize>,
    ) {
        let selection = editor.selection_state();
        let display_move = match motion {
            Motion::DisplayUp => Some(crate::normal::Movement::Up),
            Motion::DisplayDown => Some(crate::normal::Movement::Down),
            Motion::HalfPageDown => Some(crate::normal::Movement::PageDown(
                count.unwrap_or((host.page_lines() / 2).max(1)),
            )),
            Motion::HalfPageUp => Some(crate::normal::Movement::PageUp(
                count.unwrap_or((host.page_lines() / 2).max(1)),
            )),
            Motion::PageDown => Some(crate::normal::Movement::PageDown(
                count.unwrap_or(1) * host.page_lines().saturating_sub(2).max(1),
            )),
            Motion::PageUp => Some(crate::normal::Movement::PageUp(
                count.unwrap_or(1) * host.page_lines().saturating_sub(2).max(1),
            )),
            _ => None,
        };
        if let Some(movement) = display_move
            && let Some(map) = host.display_map(editor.buffer())
        {
            let mut after = selection;
            let steps = if matches!(motion, Motion::DisplayUp | Motion::DisplayDown) {
                count.unwrap_or(1).min(map.len())
            } else {
                1
            };
            for _ in 0..steps {
                after = map.navigate(editor.buffer(), after, movement, false);
            }
            after.cursor = normal_position(editor, after.cursor);
            after.anchor = matches!(self.mode, Mode::Visual(_))
                .then(|| selection.anchor.unwrap_or(selection.cursor));
            editor.set_selection(after);
            editor.set_wrap_affinity(after.wrap_affinity);
            return;
        }
        let Some(moved) = self.eval_motion(editor, selection, host, motion, count, None) else {
            self.failed = true;
            return;
        };
        if is_jump(motion) {
            self.push_jump(selection.cursor);
        }
        let visual = matches!(self.mode, Mode::Visual(_));
        let cursor = normal_position(editor, moved.offset);
        let preferred_column = match moved.kind {
            MotionKind::Linewise if moved.column.is_none() => None,
            _ => moved.column,
        };
        editor.set_selection(Selection {
            cursor,
            anchor: if visual {
                Some(selection.anchor.unwrap_or(selection.cursor))
            } else {
                None
            },
            preferred_column,
            wrap_affinity: Default::default(),
        });
    }

    /// Where `motion` goes from the selection's cursor, or `None` when it
    /// can not move (which makes an operator do nothing).
    pub(in crate::vim) fn eval_motion(
        &mut self,
        buffer: &TextBuffer,
        selection: Selection,
        host: &mut dyn Host,
        motion: &Motion,
        count: Option<usize>,
        operator: Option<Operator>,
    ) -> Option<Moved> {
        let cursor = selection.cursor;
        let cx = MotionCx {
            buffer,
            selection,
            cursor,
            n: count.unwrap_or(1).max(1),
            line: buffer.line_of(cursor),
            last: buffer.line_count() - 1,
            pending: operator.is_some(),
            count,
            operator,
        };
        match motion {
            Motion::Left | Motion::Right => Self::char_motion(&cx, motion),
            Motion::WrapLeft | Motion::WrapRight => Self::wrap_motion(&cx, motion),
            Motion::Up | Motion::Down | Motion::DisplayUp | Motion::DisplayDown => {
                Self::vertical_motion(&cx, host, motion)
            }
            Motion::WordStart { .. }
            | Motion::WordBack { .. }
            | Motion::WordEnd { .. }
            | Motion::WordEndBack { .. } => Self::word_motion(&cx, motion),
            Motion::LineStart
            | Motion::FirstNonBlank
            | Motion::LineEnd
            | Motion::NextLineFirstNonBlank
            | Motion::PrevLineFirstNonBlank
            | Motion::CurrentLineFirstNonBlank
            | Motion::FirstLine
            | Motion::LastLine => Self::line_motion(&cx, motion),
            Motion::Find { .. }
            | Motion::RepeatFind { .. }
            | Motion::MatchPair
            | Motion::ParagraphForward
            | Motion::ParagraphBackward => self.jump_motion(&cx, motion),
            Motion::SearchNext { .. } | Motion::SearchWord { .. } | Motion::Search { .. } => {
                self.search_motion(&cx, motion)
            }
            Motion::HalfPageDown
            | Motion::HalfPageUp
            | Motion::PageDown
            | Motion::PageUp
            | Motion::ScreenTop
            | Motion::ScreenMiddle
            | Motion::ScreenBottom => Self::page_motion(&cx, host, motion),
            Motion::Mark { .. } => self.mark_motion(&cx, motion),
        }
    }

    pub(super) fn char_motion(cx: &MotionCx<'_>, motion: &Motion) -> Option<Moved> {
        let MotionCx {
            buffer,
            cursor,
            n,
            line,
            pending,
            ..
        } = *cx;
        Some(match motion {
            Motion::Left => {
                let start = buffer.line_start(line);
                if cursor <= start {
                    return None;
                }
                let mut offset = cursor;
                for _ in 0..n {
                    if offset <= start {
                        break;
                    }
                    offset = buffer.prev_grapheme(offset);
                }
                Moved::exclusive(offset)
            }
            Motion::Right => {
                let limit = if pending {
                    buffer.line_end(line)
                } else {
                    last_char(buffer, line)
                };
                if cursor >= limit {
                    return None;
                }
                let mut offset = cursor;
                for _ in 0..n {
                    if offset >= limit {
                        break;
                    }
                    offset = buffer.next_grapheme(offset).min(limit);
                }
                Moved::exclusive(offset)
            }
            _ => unreachable!("char_motion handles only its own motions"),
        })
    }

    pub(super) fn wrap_motion(cx: &MotionCx<'_>, motion: &Motion) -> Option<Moved> {
        let MotionCx {
            buffer,
            cursor,
            n,
            last,
            pending,
            ..
        } = *cx;
        Some(match motion {
            Motion::WrapLeft => {
                let mut offset = cursor;
                for _ in 0..n {
                    let here = buffer.line_of(offset);
                    if offset == buffer.line_start(here) {
                        if here == 0 {
                            break;
                        }
                        offset = if pending {
                            buffer.line_end(here - 1)
                        } else {
                            last_char(buffer, here - 1)
                        };
                    } else {
                        offset = buffer.prev_grapheme(offset);
                    }
                }
                if offset == cursor {
                    return None;
                }
                Moved::exclusive(offset)
            }
            Motion::WrapRight => {
                let mut offset = cursor;
                for _ in 0..n {
                    let here = buffer.line_of(offset);
                    let end = if pending {
                        buffer.line_end(here)
                    } else {
                        last_char(buffer, here)
                    };
                    if offset >= end {
                        if here == last {
                            break;
                        }
                        offset = buffer.line_start(here + 1);
                    } else {
                        offset = buffer.next_grapheme(offset);
                    }
                }
                if offset == cursor {
                    return None;
                }
                Moved::exclusive(offset)
            }
            _ => unreachable!("wrap_motion handles only its own motions"),
        })
    }

    pub(super) fn vertical_motion(
        cx: &MotionCx<'_>,
        host: &mut dyn Host,
        motion: &Motion,
    ) -> Option<Moved> {
        let MotionCx {
            buffer,
            selection,
            cursor,
            n,
            line,
            last,
            ..
        } = *cx;
        let vertical = |target: usize| cx.vertical(target);
        Some(match motion {
            Motion::DisplayUp | Motion::DisplayDown if host.display_map(buffer).is_some() => {
                let map = host.display_map(buffer).unwrap();
                let mut after = selection;
                let movement = if *motion == Motion::DisplayUp {
                    crate::normal::Movement::Up
                } else {
                    crate::normal::Movement::Down
                };
                for _ in 0..n.min(map.len()) {
                    after = map.navigate(buffer, after, movement, false);
                }
                Moved {
                    offset: after.cursor,
                    kind: MotionKind::Exclusive,
                    column: after.preferred_column,
                }
            }
            Motion::Up | Motion::DisplayUp => {
                if line == 0 {
                    return None;
                }
                vertical(host.display_map(buffer).map_or_else(
                    || line.saturating_sub(n),
                    |map| map.adjacent_line(buffer, cursor, false, n),
                ))
            }
            Motion::Down | Motion::DisplayDown => {
                if line == last {
                    return None;
                }
                vertical(host.display_map(buffer).map_or_else(
                    || (line + n).min(last),
                    |map| map.adjacent_line(buffer, cursor, true, n),
                ))
            }
            _ => unreachable!("vertical_motion handles only its own motions"),
        })
    }

    pub(super) fn word_motion(cx: &MotionCx<'_>, motion: &Motion) -> Option<Moved> {
        let MotionCx {
            buffer,
            cursor,
            n,
            pending,
            operator,
            ..
        } = *cx;
        Some(match motion {
            Motion::WordStart { big } => {
                if operator == Some(Operator::Change) && motion::class(buffer, cursor, *big) != 0 {
                    // `cw` changes to the end of the word, like `ce`.
                    Moved::inclusive(motion::word_end(buffer, cursor, n, *big, true))
                } else {
                    let offset = motion::word_forward(buffer, cursor, n, *big, pending);
                    if offset == cursor {
                        return None;
                    }
                    Moved::exclusive(offset)
                }
            }
            Motion::WordBack { big } => {
                let offset = motion::word_back(buffer, cursor, n, *big);
                if offset == cursor {
                    return None;
                }
                Moved::exclusive(offset)
            }
            Motion::WordEnd { big } => {
                Moved::inclusive(motion::word_end(buffer, cursor, n, *big, false))
            }
            Motion::WordEndBack { big } => {
                Moved::inclusive(motion::word_end_back(buffer, cursor, n, *big))
            }
            _ => unreachable!("word_motion handles only its own motions"),
        })
    }

    pub(super) fn line_motion(cx: &MotionCx<'_>, motion: &Motion) -> Option<Moved> {
        let MotionCx {
            buffer,
            n,
            line,
            last,
            count,
            ..
        } = *cx;
        Some(match motion {
            Motion::LineStart => Moved {
                offset: buffer.line_start(line),
                kind: MotionKind::Exclusive,
                column: Some(0),
            },
            Motion::FirstNonBlank => Moved::exclusive(first_non_blank(buffer, line)),
            Motion::LineEnd => {
                let target = line + n - 1;
                if target > last {
                    return None;
                }
                Moved {
                    offset: last_char(buffer, target),
                    kind: MotionKind::Inclusive,
                    column: Some(usize::MAX),
                }
            }
            Motion::NextLineFirstNonBlank => {
                if line + n > last {
                    return None;
                }
                Moved::linewise(first_non_blank(buffer, line + n))
            }
            Motion::PrevLineFirstNonBlank => {
                if line < n {
                    return None;
                }
                Moved::linewise(first_non_blank(buffer, line - n))
            }
            Motion::CurrentLineFirstNonBlank => {
                Moved::linewise(first_non_blank(buffer, (line + n - 1).min(last)))
            }
            Motion::FirstLine => {
                let target = count.map_or(0, |count| count.saturating_sub(1)).min(last);
                Moved::linewise(first_non_blank(buffer, target))
            }
            Motion::LastLine => {
                let target = count
                    .map_or(last, |count| count.saturating_sub(1))
                    .min(last);
                Moved::linewise(first_non_blank(buffer, target))
            }
            _ => unreachable!("line_motion handles only its own motions"),
        })
    }

    pub(super) fn jump_motion(&mut self, cx: &MotionCx<'_>, motion: &Motion) -> Option<Moved> {
        let MotionCx {
            buffer,
            cursor,
            n,
            count,
            ..
        } = *cx;
        Some(match motion {
            Motion::Find { kind, target } => {
                self.last_find = Some((*kind, *target));
                let offset = motion::find_in_line(buffer, cursor, *kind, *target, n, false)?;
                match kind {
                    command::FindKind::To | command::FindKind::Till => Moved::inclusive(offset),
                    _ => Moved::exclusive(offset),
                }
            }
            Motion::RepeatFind { reverse } => {
                let (kind, target) = self.last_find?;
                let kind = if *reverse { kind.reversed() } else { kind };
                let offset = motion::find_in_line(buffer, cursor, kind, target, n, true)?;
                match kind {
                    command::FindKind::To | command::FindKind::Till => Moved::inclusive(offset),
                    _ => Moved::exclusive(offset),
                }
            }
            Motion::MatchPair => match count {
                Some(percent) => {
                    let target =
                        ((buffer.line_count() * percent.min(100)).div_ceil(100)).saturating_sub(1);
                    Moved::linewise(first_non_blank(buffer, target))
                }
                None => Moved::inclusive(motion::match_pair(buffer, cursor)?),
            },
            Motion::ParagraphForward | Motion::ParagraphBackward => {
                let moved =
                    motion::paragraph(buffer, cursor, n, *motion == Motion::ParagraphForward);
                if moved.offset == cursor {
                    return None;
                }
                moved
            }
            _ => unreachable!("jump_motion handles only its own motions"),
        })
    }

    pub(super) fn search_motion(&mut self, cx: &MotionCx<'_>, motion: &Motion) -> Option<Moved> {
        let MotionCx {
            buffer, cursor, n, ..
        } = *cx;
        Some(match motion {
            Motion::SearchNext { reverse } => {
                let Some(search) = self.search.clone() else {
                    self.show_message("E35: No previous regular expression", true);
                    return None;
                };
                let forward = search.forward != *reverse;
                Moved::exclusive(self.find_pattern(buffer, cursor, &search.pattern, forward, n)?)
            }
            Motion::SearchWord { forward } => {
                let Some((start, word)) = word_under_cursor(buffer, cursor) else {
                    self.show_message("E348: No string under cursor", true);
                    return None;
                };
                let pattern = format!("\\<{}\\>", escape_pattern(&word));
                self.set_search(pattern.clone(), *forward);
                let from = if *forward { cursor } else { start };
                Moved::exclusive(self.find_pattern(buffer, from, &pattern, *forward, n)?)
            }
            Motion::Search { pattern, forward } => {
                Moved::exclusive(self.find_pattern(buffer, cursor, pattern, *forward, n)?)
            }
            _ => unreachable!("search_motion handles only its own motions"),
        })
    }

    pub(super) fn page_motion(
        cx: &MotionCx<'_>,
        host: &mut dyn Host,
        motion: &Motion,
    ) -> Option<Moved> {
        let MotionCx {
            buffer,
            n,
            line,
            last,
            count,
            ..
        } = *cx;
        let vertical = |target: usize| cx.vertical(target);
        Some(match motion {
            Motion::HalfPageDown | Motion::HalfPageUp | Motion::PageDown | Motion::PageUp => {
                let page = host.page_lines().max(1);
                let lines = match motion {
                    Motion::HalfPageDown | Motion::HalfPageUp => count.unwrap_or((page / 2).max(1)),
                    _ => n * page.saturating_sub(2).max(1),
                };
                let down = matches!(motion, Motion::HalfPageDown | Motion::PageDown);
                if (down && line == last) || (!down && line == 0) {
                    return None;
                }
                let target = if down {
                    (line + lines).min(last)
                } else {
                    line.saturating_sub(lines)
                };
                vertical(target)
            }
            Motion::ScreenTop | Motion::ScreenMiddle | Motion::ScreenBottom => {
                if let Some(map) = host.display_map(buffer) {
                    let visible = host.visible_display_rows();
                    let first = visible.start.min(map.len() - 1);
                    let end = visible.end.clamp(first + 1, map.len());
                    let row = match motion {
                        Motion::ScreenTop => (first + n - 1).min(end - 1),
                        Motion::ScreenMiddle => first + (end - first - 1) / 2,
                        _ => end.saturating_sub(n).max(first),
                    };
                    return Some(Moved::linewise(first_non_blank(
                        buffer,
                        map.source_line(row),
                    )));
                }
                let visible = host.visible_lines();
                let first = visible.start.min(last);
                let end = visible.end.clamp(first + 1, last + 1);
                let target = match motion {
                    Motion::ScreenTop => (first + n - 1).min(end - 1),
                    Motion::ScreenMiddle => first + (end - first - 1) / 2,
                    _ => end.saturating_sub(n).max(first),
                };
                Moved::linewise(first_non_blank(buffer, target))
            }
            _ => unreachable!("page_motion handles only its own motions"),
        })
    }

    pub(super) fn mark_motion(&mut self, cx: &MotionCx<'_>, motion: &Motion) -> Option<Moved> {
        let MotionCx { buffer, .. } = *cx;
        Some(match motion {
            Motion::Mark { name, linewise } => {
                let offset = self.mark(buffer, *name)?;
                if *linewise {
                    Moved::linewise(first_non_blank(buffer, buffer.line_of(offset)))
                } else {
                    Moved::exclusive(offset)
                }
            }
            _ => unreachable!("mark_motion handles only its own motions"),
        })
    }

    pub(super) fn set_search(&mut self, pattern: String, forward: bool) {
        self.registers.last_search = Some(pattern.clone());
        self.search = Some(LastSearch { pattern, forward });
    }

    pub(super) fn find_pattern(
        &mut self,
        buffer: &TextBuffer,
        from: usize,
        pattern: &str,
        forward: bool,
        count: usize,
    ) -> Option<usize> {
        let regex =
            match search::compile(pattern, self.options.ignore_case, self.options.smart_case) {
                Ok(regex) => regex,
                Err(error) => {
                    self.show_message(error, true);
                    return None;
                }
            };
        self.highlight_search = true;
        match search::find(buffer.text(), &regex, from, forward, count) {
            Some(found) => {
                if found.wrapped {
                    self.show_message(
                        if forward {
                            "search hit BOTTOM, continuing at TOP"
                        } else {
                            "search hit TOP, continuing at BOTTOM"
                        },
                        false,
                    );
                }
                Some(found.start)
            }
            None => {
                self.show_message(format!("E486: Pattern not found: {pattern}"), true);
                None
            }
        }
    }
}
