//! Where windows are: remembering it between runs, and whether others cover
//! one completely.

use super::ffi::*;
use std::ffi::c_void;
use std::ptr::null_mut;

/// The position and size when neither maximized nor minimized, and whether it
/// was left maximized.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

impl Placement {
    fn to_bytes(self) -> [u8; 20] {
        let mut out = [0; 20];
        let fields = [self.x, self.y, self.width, self.height, i32::from(self.maximized)];
        for (slot, value) in out.chunks_exact_mut(4).zip(fields) {
            slot.copy_from_slice(&value.to_le_bytes());
        }
        out
    }

    fn from_bytes(bytes: &[u8]) -> Option<Placement> {
        let mut fields = bytes.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]));
        let [x, y, width, height, maximized] = [fields.next()?, fields.next()?, fields.next()?, fields.next()?, fields.next()?];
        // Nothing a window could have had.
        let sane = (1..100_000).contains(&width) && (1..100_000).contains(&height);
        sane.then_some(Placement { x, y, width, height, maximized: maximized != 0 })
    }
}

#[link(name = "advapi32")]
extern "system" {
    fn RegSetKeyValueW(key: isize, subkey: *const u16, value: *const u16, kind: u32, data: *const c_void, size: u32) -> i32;
    fn RegGetValueW(key: isize, subkey: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut c_void, size: *mut u32) -> i32;
    #[cfg(test)]
    fn RegDeleteKeyW(key: isize, subkey: *const u16) -> i32;
}

const CURRENT_USER: isize = 0x8000_0001u32 as i32 as isize;

fn key(name: &str) -> Vec<u16> {
    wide(&format!(r"Software\Loog\Window\{name}"))
}

pub fn save(name: &str, placement: Placement) -> bool {
    let (key, value, bytes) = (key(name), wide("Placement"), placement.to_bytes());
    // REG_BINARY
    unsafe { RegSetKeyValueW(CURRENT_USER, key.as_ptr(), value.as_ptr(), 3, bytes.as_ptr().cast(), bytes.len() as u32) == 0 }
}

pub fn load(name: &str) -> Option<Placement> {
    let (key, value) = (key(name), wide("Placement"));
    let mut bytes = [0u8; 20];
    let mut size = bytes.len() as u32;
    // RRF_RT_REG_BINARY
    let status = unsafe {
        RegGetValueW(CURRENT_USER, key.as_ptr(), value.as_ptr(), 0x8, null_mut(), bytes.as_mut_ptr().cast(), &mut size)
    };
    (status == 0 && size == 20).then(|| Placement::from_bytes(&bytes)).flatten()
}

#[cfg(test)]
pub fn forget(name: &str) {
    unsafe { RegDeleteKeyW(CURRENT_USER, key(name).as_ptr()) };
}

#[link(name = "user32")]
extern "system" {
    fn MonitorFromRect(rect: *const RECT, flags: u32) -> HANDLE;
    fn GetWindow(hwnd: HWND, command: u32) -> HWND;
    fn IsWindowVisible(hwnd: HWND) -> i32;
    fn IsIconic(hwnd: HWND) -> i32;
    fn GetWindowRgnBox(hwnd: HWND, rect: *mut RECT) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> HANDLE;
    fn CombineRgn(out: HANDLE, a: HANDLE, b: HANDLE, mode: i32) -> i32;
    fn DeleteObject(object: HANDLE) -> i32;
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmGetWindowAttribute(hwnd: HWND, attribute: u32, data: *mut c_void, size: u32) -> i32;
}

/// Whether any of it is on a monitor, so a remembered place is still usable.
pub fn on_a_monitor(p: Placement) -> bool {
    let rect = RECT { left: p.x, top: p.y, right: p.x + p.width, bottom: p.y + p.height };
    // MONITOR_DEFAULTTONULL
    !unsafe { MonitorFromRect(&rect, 0) }.is_null()
}

/// What the eye sees of a window: its frame without the invisible resize border.
fn frame(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    // DWMWA_EXTENDED_FRAME_BOUNDS
    let got = unsafe { DwmGetWindowAttribute(hwnd, 9, (&mut r as *mut RECT).cast(), 16) };
    if got != 0 || r.right <= r.left {
        unsafe { GetWindowRect(hwnd, &mut r) };
    }
    r
}

/// Whether a window hides what is behind it: shown, on this desktop, opaque.
fn hides(hwnd: HWND) -> bool {
    unsafe {
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return false;
        }
        let mut cloaked = 0u32;
        // DWMWA_CLOAKED
        DwmGetWindowAttribute(hwnd, 14, (&mut cloaked as *mut u32).cast(), 4);
        // WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP may all
        // show what is behind, and so may a window of an odd shape.
        let style = GetWindowLongPtrW(hwnd, -20) as u32;
        let mut shape = RECT::default();
        cloaked == 0 && style & (0x0008_0000 | 0x20 | 0x0020_0000) == 0 && GetWindowRgnBox(hwnd, &mut shape) == 0
    }
}

/// Whether the windows above leave nothing of this one to be seen.
pub fn covered(hwnd: HWND) -> bool {
    unsafe {
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(hwnd, 14, (&mut cloaked as *mut u32).cast(), 4);
        // On another virtual desktop.
        if cloaked != 0 {
            return true;
        }
        let own = frame(hwnd);
        let left = CreateRectRgn(own.left, own.top, own.right, own.bottom);
        let mut above = GetWindow(hwnd, 3); // GW_HWNDPREV
        let mut covered = false;
        while !above.is_null() && !covered {
            if hides(above) {
                let r = frame(above);
                let other = CreateRectRgn(r.left, r.top, r.right, r.bottom);
                // RGN_DIFF; NULLREGION
                covered = CombineRgn(left, left, other, 4) == 1;
                DeleteObject(other);
            }
            above = GetWindow(above, 3);
        }
        DeleteObject(left);

        covered
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goal_d09_a_placement_is_stored_and_read_back() {
        let name = format!("test-{}", std::process::id());
        forget(&name);
        assert_eq!(load(&name), None);
        let p = Placement { x: -1200, y: 40, width: 800, height: 600, maximized: true };
        assert!(save(&name, p));
        assert_eq!(load(&name), Some(p));
        assert!(on_a_monitor(Placement { x: 10, y: 10, ..p }));
        assert!(!on_a_monitor(Placement { x: 90_000, y: 90_000, ..p }), "a monitor since unplugged");
        forget(&name);
        assert_eq!(load(&name), None);
        assert_eq!(Placement::from_bytes(&[0; 20]), None);
    }
}
