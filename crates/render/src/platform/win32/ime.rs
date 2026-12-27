//! The input method. Committed text becomes events; text still being composed
//! is handed to the application to draw itself, and only the candidate list is
//! the system's.

use super::ffi::*;
use crate::scene::PxRect;
use std::ptr::null_mut;

pub const WM_IME_STARTCOMPOSITION: u32 = 0x010D;
pub const WM_IME_ENDCOMPOSITION: u32 = 0x010E;
pub const WM_IME_COMPOSITION: u32 = 0x010F;
pub const WM_IME_SETCONTEXT: u32 = 0x0281;

const GCS_COMPSTR: u32 = 0x0008;
const GCS_CURSORPOS: u32 = 0x0080;
const GCS_RESULTSTR: u32 = 0x0800;

pub fn without_composition_window(lparam: isize) -> isize {
    // ISC_SHOWUICOMPOSITIONWINDOW
    lparam & !(0x8000_0000u32 as isize)
}

pub fn enable(hwnd: HWND, on: bool) {
    // IACE_DEFAULT restores the window's own context; none at all disables.
    unsafe { ImmAssociateContextEx(hwnd, null_mut(), if on { 0x10 } else { 0 }) };
}

/// Puts the candidate list beside the caret without covering it.
pub fn place(hwnd: HWND, caret: PxRect) {
    let area = RECT { left: caret.x0, top: caret.y0, right: caret.x1, bottom: caret.y1 };
    unsafe {
        let context = ImmGetContext(hwnd);
        if context.is_null() {
            return;
        }
        // CFS_POINT
        let composition = COMPOSITIONFORM {
            dwStyle: 0x0002,
            ptCurrentPos: POINT { x: caret.x0, y: caret.y0 },
            rcArea: area,
        };
        ImmSetCompositionWindow(context, &composition);
        // CFS_EXCLUDE
        let candidates = CANDIDATEFORM {
            dwIndex: 0,
            dwStyle: 0x0080,
            ptCurrentPos: POINT { x: caret.x0, y: caret.y1 },
            rcArea: area,
        };
        ImmSetCandidateWindow(context, &candidates);
        ImmReleaseContext(hwnd, context);
    }
}

#[derive(Default)]
pub struct Update {
    pub committed: String,
    /// The text being composed and the caret in it, in characters.
    pub composing: Option<(String, usize)>,
}

/// What a `WM_IME_COMPOSITION` with these flags carries.
pub fn read(hwnd: HWND, flags: isize) -> Update {
    let flags = flags as u32;
    let mut update = Update::default();
    unsafe {
        let context = ImmGetContext(hwnd);
        if context.is_null() {
            return update;
        }
        if flags & GCS_RESULTSTR != 0 {
            update.committed = String::from_utf16_lossy(&string(context, GCS_RESULTSTR));
        }
        if flags & GCS_COMPSTR != 0 {
            let units = string(context, GCS_COMPSTR);
            // The position is the return value itself, in UTF-16 units.
            let at = ImmGetCompositionStringW(context, GCS_CURSORPOS, null_mut(), 0).max(0);
            update.composing = Some(composed(&units, at as usize));
        }
        ImmReleaseContext(hwnd, context);
    }
    update
}

unsafe fn string(context: HANDLE, index: u32) -> Vec<u16> {
    let bytes = ImmGetCompositionStringW(context, index, null_mut(), 0).max(0);
    let mut units = vec![0u16; bytes as usize / 2];
    ImmGetCompositionStringW(context, index, units.as_mut_ptr().cast(), bytes as u32);
    units
}

/// The text and a caret counted in characters rather than UTF-16 units.
fn composed(units: &[u16], caret: usize) -> (String, usize) {
    let before = String::from_utf16_lossy(&units[..caret.min(units.len())]);
    (String::from_utf16_lossy(units), before.chars().count())
}

#[cfg(test)]
mod tests {
    use super::composed;

    #[test]
    fn caret_is_counted_in_characters() {
        let units: Vec<u16> = "你𠮷好".encode_utf16().collect();
        assert_eq!(composed(&units, 0).1, 0);
        assert_eq!(composed(&units, 3).1, 2);
        assert_eq!(composed(&units, 99).1, 3);
    }
}
