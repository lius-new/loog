//! Plain text on the Windows clipboard, and the key combinations that mean it.

use super::ffi::*;
use crate::input::{unix_lines, Key, Modifiers};
use std::ptr::copy_nonoverlapping;

const CF_UNICODETEXT: u32 = 13;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Chord {
    Copy,
    Cut,
    Paste,
}

/// Ctrl+C, X and V, and the older Insert and Delete forms.
pub fn chord(key: Key, mods: Modifiers) -> Option<Chord> {
    // Ctrl+Alt is AltGr, which types characters.
    if mods.alt || mods.meta {
        return None;
    }
    match (key, mods.ctrl, mods.shift) {
        (Key::Char('C') | Key::Insert, true, false) => Some(Chord::Copy),
        (Key::Char('X'), true, false) | (Key::Delete, false, true) => Some(Chord::Cut),
        (Key::Char('V'), true, false) | (Key::Insert, false, true) => Some(Chord::Paste),
        _ => None,
    }
}

/// Another program may be holding it for a moment.
fn open(hwnd: HWND) -> bool {
    (0..5).any(|attempt| unsafe {
        if attempt > 0 {
            Sleep(5);
        }
        OpenClipboard(hwnd) != 0
    })
}

/// Puts what `take` returns on the clipboard. `take` runs only once the
/// clipboard is open, so cut text is never removed with nowhere to go. Returns
/// `true` if it gave anything.
pub fn put(hwnd: HWND, take: impl FnOnce() -> Option<String>) -> bool {
    if !open(hwnd) {
        return false;
    }
    let text = take();
    unsafe {
        if let Some(text) = &text {
            let units = wide(&text.replace('\n', "\r\n"));
            // GMEM_MOVEABLE, as the clipboard requires; it then owns the block.
            let block = GlobalAlloc(0x0002, units.len() * 2);
            if !block.is_null() {
                copy_nonoverlapping(units.as_ptr(), GlobalLock(block).cast(), units.len());
                GlobalUnlock(block);
                EmptyClipboard();
                if SetClipboardData(CF_UNICODETEXT, block).is_null() {
                    GlobalFree(block);
                }
            }
        }
        CloseClipboard();
    }
    text.is_some()
}

/// The text on the clipboard, with lines ending in `\n`.
pub fn get(hwnd: HWND) -> Option<String> {
    if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) } == 0 || !open(hwnd) {
        return None;
    }
    let mut text = None;
    unsafe {
        let block = GetClipboardData(CF_UNICODETEXT);
        if !block.is_null() {
            let units = GlobalLock(block) as *const u16;
            if !units.is_null() {
                let all = std::slice::from_raw_parts(units, GlobalSize(block) / 2);
                let end = all.iter().position(|&u| u == 0).unwrap_or(all.len());
                text = Some(unix_lines(&String::from_utf16_lossy(&all[..end])));
                GlobalUnlock(block);
            }
        }
        CloseClipboard();
    }
    text.filter(|t| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords() {
        let held = |bits| Modifiers::from_bits(bits);
        let (shift, ctrl, alt) = (held(1), held(2), held(4 | 2));
        assert_eq!(chord(Key::Char('C'), ctrl), Some(Chord::Copy));
        assert_eq!(chord(Key::Insert, ctrl), Some(Chord::Copy));
        assert_eq!(chord(Key::Delete, shift), Some(Chord::Cut));
        assert_eq!(chord(Key::Insert, shift), Some(Chord::Paste));
        assert_eq!(chord(Key::Char('V'), alt), None, "AltGr");
        assert_eq!(chord(Key::Char('C'), held(0)), None);
        assert_eq!(chord(Key::Delete, held(0)), None);
    }
}
