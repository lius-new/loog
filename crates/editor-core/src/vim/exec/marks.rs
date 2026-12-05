//! Vim execution: marks, jumps and macros.

use super::*;

impl Vim {
    // ---- Marks, jumps and macros -------------------------------------------------

    pub(super) fn set_mark(&mut self, offset: usize, name: char) {
        let Some(ViewKey { document, .. }) = self.view else {
            return;
        };
        if name.is_ascii_lowercase() || name == '\'' || name == '`' {
            let name = if name == '`' { '\'' } else { name };
            self.marks.insert((document, name), offset);
        } else {
            self.show_message(
                "E191: Argument must be a letter or forward/backward quote",
                true,
            );
        }
    }

    pub(super) fn mark(&mut self, buffer: &TextBuffer, name: char) -> Option<usize> {
        let ViewKey { document, .. } = self.view?;
        let name = if name == '`' { '\'' } else { name };
        match self.marks.get(&(document, name)) {
            Some(&offset) => Some(normal_position(buffer, offset.min(buffer.len()))),
            None => {
                self.show_message("E20: Mark not set", true);
                None
            }
        }
    }

    pub(crate) fn push_jump(&mut self, offset: usize) {
        let Some(ViewKey { document, .. }) = self.view else {
            return;
        };
        self.marks.insert((document, '\''), offset);
        self.jumps.truncate(self.jump_index);
        if self.jumps.last() != Some(&(document, offset)) {
            self.jumps.push((document, offset));
        }
        if self.jumps.len() > 100 {
            self.jumps.remove(0);
        }
        self.jump_index = self.jumps.len();
    }

    pub(super) fn jump(&mut self, editor: &mut EditorMut<'_>, steps: isize) {
        let Some(ViewKey { document, .. }) = self.view else {
            return;
        };
        let cursor = editor.cursor();
        if steps < 0 && self.jump_index == self.jumps.len() {
            // Remember where `<C-o>` started so `<C-i>` can come back.
            self.jumps.push((document, cursor));
        }
        let positions: Vec<usize> = (0..self.jumps.len())
            .filter(|&index| self.jumps[index].0 == document)
            .collect();
        let current = positions
            .iter()
            .position(|&index| index >= self.jump_index.min(self.jumps.len() - 1))
            .unwrap_or(positions.len().saturating_sub(1));
        let target = current as isize + steps;
        if target < 0 || target as usize >= positions.len() {
            self.failed = true;
            return;
        }
        self.jump_index = positions[target as usize];
        let offset = self.jumps[self.jump_index].1.min(editor.len());
        self.set_cursor(editor, offset);
    }

    pub(super) fn stop_recording(&mut self) {
        let Some((name, mut keys)) = self.recording.take() else {
            return;
        };
        // The `q` that stopped recording is not part of the macro.
        keys.pop();
        let text: String = keys.iter().map(Key::notation).collect();
        self.registers.set_recorded(name, text);
    }

    pub(super) fn play_macro(
        &mut self,
        editor: &mut EditorMut<'_>,
        host: &mut dyn Host,
        name: char,
        count: usize,
    ) {
        let text = match name {
            '@' => self
                .last_macro
                .and_then(|name| self.registers.named_text(name)),
            name => self.registers.named_text(name).or_else(|| {
                self.registers
                    .get(Some(name), false, host)
                    .ok()
                    .flatten()
                    .map(|register| register.text)
            }),
        };
        let Some(text) = text else {
            self.show_message(format!("E353: Nothing in register {name}"), true);
            return;
        };
        if self.macro_depth >= MAX_MACRO_DEPTH {
            self.show_message("E169: Command too recursive", true);
            self.failed = true;
            return;
        }
        self.last_macro = Some(name);
        let keys = Key::parse(&text);
        let recording = self.recording.take();
        self.macro_depth += 1;
        'count: for _ in 0..count {
            for &key in &keys {
                self.failed = false;
                self.feed(editor, host, key);
                if self.failed {
                    break 'count;
                }
            }
        }
        self.macro_depth -= 1;
        self.recording = recording;
    }
}
