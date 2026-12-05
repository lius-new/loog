//! Vim execution: single commands.

use super::*;

impl Vim {
    // ---- Single commands -------------------------------------------------------

    pub(super) fn simple(
        &mut self,
        editor: &mut EditorMut<'_>,
        host: &mut dyn Host,
        command: &Command,
        simple: &Simple,
    ) {
        let count = command.count.unwrap_or(1).max(1);
        let visual = matches!(self.mode, Mode::Visual(_));
        match simple {
            Simple::Insert(kind) => self.insert_command(editor, command, *kind),
            Simple::Visual(kind) => self.toggle_visual(editor, *kind),
            Simple::DeleteChar { before } => {
                let motion = if *before { Motion::Left } else { Motion::Right };
                self.operate_shortcut(
                    editor,
                    host,
                    command,
                    Operator::Delete,
                    Target::Motion(motion),
                );
            }
            Simple::Substitute => self.substitute_chars(editor, host, command),
            Simple::SubstituteLine => {
                self.operate_shortcut(editor, host, command, Operator::Change, Target::Lines)
            }
            Simple::DeleteToEnd => self.operate_shortcut(
                editor,
                host,
                command,
                Operator::Delete,
                Target::Motion(Motion::LineEnd),
            ),
            Simple::ChangeToEnd => self.operate_shortcut(
                editor,
                host,
                command,
                Operator::Change,
                Target::Motion(Motion::LineEnd),
            ),
            Simple::YankLine => {
                self.operate_shortcut(editor, host, command, Operator::Yank, Target::Lines)
            }
            Simple::Join { spaces } => self.join(editor, count, command.count.is_some(), *spaces),
            Simple::ToggleCaseChar => self.toggle_case_chars(editor, count),
            Simple::Put { before } => {
                if visual {
                    self.visual_put(editor, host, command.register, count);
                } else {
                    self.put(editor, host, command.register, *before, count);
                }
            }
            Simple::Undo => self.undo(editor, count, false),
            Simple::Redo => self.undo(editor, count, true),
            Simple::Repeat => self.repeat(editor, host, command.count),
            Simple::ReplaceChar(replacement) => {
                if visual {
                    self.replace_visual(editor, *replacement);
                } else {
                    self.replace_chars(editor, count, *replacement);
                }
            }
            Simple::ReplaceMode => {
                let cursor = editor.cursor();
                self.start_insert(editor, cursor, Some(command.clone()), count, None, true);
            }
            Simple::CommandLine => self.open_command_line(editor, command),
            Simple::Escape if visual => self.exit_visual(editor),
            Simple::Escape => {}
            Simple::ScrollCursor(to) => host.request(Request::Scroll((*to).into())),
            Simple::Fold { open, all } => host.request(Request::Fold {
                open: *open,
                all: *all,
            }),
            Simple::Language(command) => host.request(Request::Language(*command)),
            Simple::SwapVisualEnds => {
                let selection = editor.selection_state();
                if let Some(anchor) = selection.anchor {
                    editor.set_selection(Selection::spanning(selection.cursor, anchor));
                }
            }
            Simple::ReselectVisual => self.reselect_visual(editor),
            Simple::VisualInsert { append } => self.visual_insert(editor, command, *append),
            Simple::SetMark(name) => self.set_mark(editor.cursor(), *name),
            Simple::RecordMacro(name) => {
                self.recording = Some((*name, Vec::new()));
            }
            Simple::StopRecording => self.stop_recording(),
            Simple::PlayMacro(name) => self.play_macro(editor, host, *name, count),
            Simple::PlayLastMacro => match self.last_macro {
                Some(name) => self.play_macro(editor, host, name, count),
                None => self.show_message("E748: No previously used register", true),
            },
            Simple::JumpOlder => self.jump(editor, -(count as isize)),
            Simple::JumpNewer => self.jump(editor, count as isize),
            Simple::Increment(delta) => self.increment(editor, delta * count as i64),
        }
    }

    /// Runs a one-key shorthand (`x`, `D`, `yy`...) as the operator command it stands for.
    pub(super) fn operate_shortcut(
        &mut self,
        editor: &mut EditorMut<'_>,
        host: &mut dyn Host,
        command: &Command,
        operator: Operator,
        target: Target,
    ) {
        let full = Command {
            register: command.register,
            count: command.count,
            action: Action::Operate(operator, target.clone()),
        };
        self.operate(editor, host, &full, operator, &target);
    }

    /// `s`: changes the characters under the cursor.
    pub(super) fn substitute_chars(
        &mut self,
        editor: &mut EditorMut<'_>,
        host: &mut dyn Host,
        command: &Command,
    ) {
        let selection = editor.selection_state();
        let cursor = selection.cursor;
        let region = self
            .eval_motion(
                editor,
                selection,
                host,
                &Motion::Right,
                command.count,
                Some(Operator::Change),
            )
            .map_or(Region::Chars(cursor..cursor), |moved| {
                motion_region(editor, cursor, moved)
            });
        self.apply_operator(editor, host, command, Operator::Change, region, 1);
    }

    /// `:`: opens the command line, pre-filled with the range for a count or a visual selection.
    pub(super) fn open_command_line(&mut self, editor: &mut EditorMut<'_>, command: &Command) {
        let visual_lines = match self.mode {
            Mode::Visual(kind) => {
                let lines = visual_region(editor, editor.selection_state(), kind).lines(editor);
                self.exit_visual(editor);
                Some(lines)
            }
            _ => None,
        };
        let text = match (visual_lines, command.count) {
            (Some(_), _) => "'<,'>".to_owned(),
            (None, Some(1)) => ".".to_owned(),
            (None, Some(count)) => format!(".,.+{}", count - 1),
            (None, None) => String::new(),
        };
        self.command_line = Some(CommandLine {
            prefix: ':',
            text,
            search: None,
            visual_lines,
        });
    }

    pub(super) fn insert_command(
        &mut self,
        editor: &mut EditorMut<'_>,
        command: &Command,
        kind: InsertKind,
    ) {
        let cursor = editor.cursor();
        let line = editor.line_of(cursor);
        let offset = match kind {
            InsertKind::Before => cursor,
            InsertKind::After => {
                if cursor < editor.line_end(line) {
                    editor.next_grapheme(cursor)
                } else {
                    cursor
                }
            }
            InsertKind::LineStart => first_non_blank(editor, line),
            InsertKind::LineEnd => editor.line_end(line),
            InsertKind::LineBelow => self.open_line(editor, line, true),
            InsertKind::LineAbove => self.open_line(editor, line, false),
        };
        let count = command.count.unwrap_or(1).max(1);
        self.start_insert(
            editor,
            offset,
            Some(command.clone()),
            count,
            Some(kind),
            false,
        );
    }

    /// Open a line below or above `line` with its indentation; returns where
    /// typing starts.
    pub(in crate::vim) fn open_line(
        &mut self,
        editor: &mut EditorMut<'_>,
        line: usize,
        below: bool,
    ) -> usize {
        if below {
            editor.set_cursor(editor.line_end(line));
            crate::normal::enter(editor);
            return editor.cursor();
        }
        let indent = leading_whitespace(editor, line);
        let newline = editor.line_ending();
        let at = editor.line_start(line);
        let text = format!("{indent}{newline}");
        let caret = at + indent.len();
        let _ = editor.edit(EditKind::Other, vec![Edit::insert(at, text)], |_, _| {
            Selection::caret(caret)
        });
        caret
    }

    pub(in crate::vim) fn start_insert(
        &mut self,
        editor: &mut EditorMut<'_>,
        offset: usize,
        repeat: Option<Command>,
        count: usize,
        kind: Option<InsertKind>,
        replace: bool,
    ) {
        editor.set_selection(Selection::caret(offset));
        self.mode = if replace { Mode::Replace } else { Mode::Insert };
        self.replaced.clear();
        self.insert = Some(InsertSession {
            repeat,
            events: Vec::new(),
            count: count.max(1),
            kind,
            block: None,
            visual: None,
        });
    }

    pub(super) fn toggle_visual(&mut self, editor: &mut EditorMut<'_>, kind: VisualKind) {
        match self.mode {
            Mode::Visual(current) if current == kind => self.exit_visual(editor),
            Mode::Visual(_) => self.mode = Mode::Visual(kind),
            _ => {
                let cursor = editor.cursor();
                self.mode = Mode::Visual(kind);
                editor.set_selection(Selection::spanning(cursor, cursor));
            }
        }
    }

    pub(in crate::vim) fn exit_visual(&mut self, editor: &mut EditorMut<'_>) {
        if let Mode::Visual(kind) = self.mode {
            self.remember_visual(editor, kind);
        }
        self.mode = Mode::Normal;
        let cursor = editor.cursor();
        self.set_cursor(editor, cursor);
    }

    pub(super) fn remember_visual(&mut self, editor: &EditorMut<'_>, kind: VisualKind) {
        let selection = editor.selection_state();
        if let Some(ViewKey { document, .. }) = self.view {
            self.last_visual = Some(LastVisual {
                document,
                kind,
                anchor: selection.anchor.unwrap_or(selection.cursor),
                cursor: selection.cursor,
            });
        }
    }

    pub(super) fn reselect_visual(&mut self, editor: &mut EditorMut<'_>) {
        let Some(last) = self
            .last_visual
            .filter(|last| Some(last.document) == self.view.map(|view| view.document))
        else {
            self.failed = true;
            return;
        };
        self.mode = Mode::Visual(last.kind);
        editor.set_selection(Selection::spanning(
            last.anchor.min(editor.len()),
            last.cursor.min(editor.len()),
        ));
    }

    /// The size of the current visual selection, for repeating with `.`.
    pub(super) fn visual_extent(&self, editor: &EditorMut<'_>) -> Option<VisualExtent> {
        let Mode::Visual(kind) = self.mode else {
            return None;
        };
        let selection = editor.selection_state();
        let region = visual_region(editor, selection, kind);
        let (first, last) = region.lines(editor);
        let width = match region {
            Region::Chars(ref range) if first == last => {
                editor.text()[range.clone()].chars().count()
            }
            Region::Chars(ref range) => editor.display_column(range.end),
            Region::Block { left, right, .. } => right.saturating_sub(left),
            Region::Lines(..) => 0,
        };
        Some(VisualExtent {
            kind,
            lines: last - first + 1,
            width,
            to_line_end: selection.preferred_column == Some(usize::MAX),
        })
    }

    /// Select text of `extent`'s size at the cursor, for repeating a visual
    /// operator.
    pub(in crate::vim) fn select_extent(
        &mut self,
        editor: &mut EditorMut<'_>,
        extent: VisualExtent,
    ) {
        let cursor = editor.cursor();
        let line = editor.line_of(cursor);
        let last_line = (line + extent.lines - 1).min(editor.line_count() - 1);
        let end = match extent.kind {
            VisualKind::Char if extent.lines == 1 => {
                let mut end = cursor;
                for _ in 1..extent.width {
                    end = editor.next_grapheme(end).min(last_char(editor, line));
                }
                end
            }
            VisualKind::Char => {
                motion::at_column(editor, last_line, extent.width.saturating_sub(1))
            }
            VisualKind::Line => editor.line_start(last_line),
            VisualKind::Block => {
                let column = editor.display_column(cursor) + extent.width.saturating_sub(1);
                motion::at_column(editor, last_line, column)
            }
        };
        self.mode = Mode::Visual(extent.kind);
        editor.set_selection(Selection {
            cursor: end,
            anchor: Some(cursor),
            preferred_column: extent.to_line_end.then_some(usize::MAX),
            wrap_affinity: Default::default(),
        });
    }
}
