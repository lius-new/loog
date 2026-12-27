//! The desktop around the window: links, the tray icon and notifications,
//! dropped files, and where the window was.

use super::ffi::*;
use crate::desktop::{is_link, MenuItem, Tray};
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};

/// Posted by the tray icon to its window.
pub const WM_TRAY: u32 = 0x8000 + 3;
pub const WM_DROPFILES: u32 = 0x0233;
pub const WM_COMMAND: u32 = 0x0111;
/// The balloon or toast went away: clicked, closed or timed out.
pub const BALLOON_GONE: [u32; 3] = [0x403, 0x404, 0x405];

#[repr(C)]
struct NotifyIconData {
    size: u32,
    hwnd: HWND,
    id: u32,
    flags: u32,
    message: u32,
    icon: HANDLE,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid: [u8; 16],
    balloon_icon: HANDLE,
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: HWND,
        verb: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show: i32,
    ) -> isize;
    fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconData) -> i32;
    fn DragAcceptFiles(hwnd: HWND, accept: i32);
    fn DragQueryFileW(drop: HANDLE, index: u32, file: *mut u16, length: u32) -> u32;
    fn DragQueryPoint(drop: HANDLE, point: *mut POINT) -> i32;
    fn DragFinish(drop: HANDLE);
}

#[link(name = "user32")]
extern "system" {
    fn LoadIconW(instance: HANDLE, name: *const u16) -> HANDLE;
    fn CreatePopupMenu() -> HANDLE;
    fn AppendMenuW(menu: HANDLE, flags: u32, id: usize, text: *const u16) -> i32;
    fn DestroyMenu(menu: HANDLE) -> i32;
    fn TrackPopupMenu(menu: HANDLE, flags: u32, x: i32, y: i32, reserved: i32, hwnd: HWND, rect: *const c_void) -> i32;
    fn GetCursorPos(point: *mut POINT) -> i32;
    fn SetForegroundWindow(hwnd: HWND) -> i32;
}

/// The application's icon: resource 1 of the program, or the system's plain one.
pub fn app_icon() -> HANDLE {
    unsafe {
        let own = LoadIconW(GetModuleHandleW(null()), 1 as *const u16);
        if own.is_null() {
            // IDI_APPLICATION
            LoadIconW(null_mut(), 32512 as *const u16)
        } else {
            own
        }
    }
}

/// Hands an address, or in tests a file, to whatever opens it.
fn shell_open(hwnd: HWND, target: &str) -> bool {
    let (verb, target) = (wide("open"), wide(target));
    // SW_SHOWNORMAL; above 32 means it was taken.
    unsafe { ShellExecuteW(hwnd, verb.as_ptr(), target.as_ptr(), null(), null(), 1) > 32 }
}

/// Only web and mail addresses: anything else could run a program.
pub fn open_link(hwnd: HWND, address: &str) -> bool {
    is_link(address) && shell_open(hwnd, address)
}

fn fill(to: &mut [u16], text: &str) {
    let room = to.len() - 1;
    for (slot, unit) in to.iter_mut().zip(text.encode_utf16().take(room)) {
        *slot = unit;
    }
}

fn data(hwnd: HWND, id: u32) -> NotifyIconData {
    // SAFETY: integers, pointers and arrays, for which zero is unset.
    let mut data: NotifyIconData = unsafe { std::mem::zeroed() };
    data.size = size_of::<NotifyIconData>() as u32;
    data.hwnd = hwnd;
    data.id = id;
    data
}

/// An icon beside the clock, removed when dropped.
pub struct TrayIcon {
    hwnd: HWND,
    id: u32,
    pub tray: Tray,
}

impl TrayIcon {
    /// `None` if the shell refused, as it does while it is not running.
    pub fn show(hwnd: HWND, id: u32, tray: Tray) -> Option<TrayIcon> {
        let icon = TrayIcon { hwnd, id, tray };
        icon.add().then_some(icon)
    }

    /// Puts it there, again after the shell restarts.
    pub fn add(&self) -> bool {
        let mut d = data(self.hwnd, self.id);
        // NIF_MESSAGE | NIF_ICON | NIF_TIP
        d.flags = 0x1 | 0x2 | 0x4;
        d.message = WM_TRAY;
        d.icon = app_icon();
        fill(&mut d.tip, &self.tray.tooltip);
        unsafe {
            // NIM_ADD, or NIM_MODIFY if it is there already.
            Shell_NotifyIconW(0, &mut d) != 0 || Shell_NotifyIconW(1, &mut d) != 0
        }
    }

    pub fn notify(&self, title: &str, body: &str) -> bool {
        let mut d = data(self.hwnd, self.id);
        // NIF_INFO, NIIF_USER | NIIF_RESPECT_QUIET_TIME
        d.flags = 0x10;
        d.info_flags = 0x4 | 0x80;
        fill(&mut d.info_title, title);
        fill(&mut d.info, body);
        unsafe { Shell_NotifyIconW(1, &mut d) != 0 }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        let mut d = data(self.hwnd, self.id);
        unsafe { Shell_NotifyIconW(2, &mut d) };
    }
}

fn build_menu(items: &[MenuItem]) -> HANDLE {
    let menu = unsafe { CreatePopupMenu() };
    for item in items {
        let label = wide(&item.label);
        // MF_STRING, MF_CHECKED
        unsafe { AppendMenuW(menu, if item.checked { 0x8 } else { 0 }, item.id as usize, label.as_ptr()) };
    }
    menu
}

/// The tray's menu at the pointer. Blocks until closed; the chosen id, or 0.
pub fn show_menu(hwnd: HWND, items: &[MenuItem]) -> u32 {
    let menu = build_menu(items);
    let mut at = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut at);
        // Without this the menu would not close on a click elsewhere.
        SetForegroundWindow(hwnd);
        // TPM_RIGHTBUTTON | TPM_RETURNCMD
        let chosen = TrackPopupMenu(menu, 0x2 | 0x100, at.x, at.y, 0, hwnd, null());
        DestroyMenu(menu);
        chosen as u32
    }
}

pub fn accept_drops(hwnd: HWND) {
    unsafe { DragAcceptFiles(hwnd, 1) };
}

/// The point, in client pixels, and files of a `WM_DROPFILES`.
pub fn dropped(drop: HANDLE) -> ((i32, i32), Vec<std::path::PathBuf>) {
    let mut at = POINT { x: 0, y: 0 };
    let mut paths = Vec::new();
    unsafe {
        DragQueryPoint(drop, &mut at);
        for i in 0..DragQueryFileW(drop, u32::MAX, null_mut(), 0) {
            let length = DragQueryFileW(drop, i, null_mut(), 0);
            let mut name = vec![0u16; length as usize + 1];
            DragQueryFileW(drop, i, name.as_mut_ptr(), length + 1);
            name.pop();
            paths.push(std::path::PathBuf::from(String::from_utf16_lossy(&name)));
        }
        DragFinish(drop);
    }
    ((at.x, at.y), paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[link(name = "user32")]
    extern "system" {
        fn GetMenuItemCount(menu: HANDLE) -> i32;
        fn GetMenuState(menu: HANDLE, id: u32, flags: u32) -> u32;
        fn GetMenuStringW(menu: HANDLE, id: u32, out: *mut u16, max: i32, flags: u32) -> i32;
    }

    #[test]
    fn goal_d04_the_tray_menu_has_the_items() {
        let items = [
            MenuItem { id: 1, label: "显示窗口".into(), checked: false },
            MenuItem { id: 2, label: "静音".into(), checked: true },
        ];
        let menu = build_menu(&items);
        unsafe {
            assert_eq!(GetMenuItemCount(menu), 2);
            assert_eq!(GetMenuState(menu, 2, 0) & 0x8, 0x8, "ticked");
            assert_eq!(GetMenuState(menu, 1, 0) & 0x8, 0);
            let mut text = [0u16; 32];
            let n = GetMenuStringW(menu, 1, text.as_mut_ptr(), 32, 0);
            assert_eq!(String::from_utf16_lossy(&text[..n as usize]), "显示窗口");
            DestroyMenu(menu);
        }
    }

    #[link(name = "user32")]
    extern "system" {
        fn CreateWindowExW(
            extended: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, width: i32, height: i32,
            parent: HWND, menu: HANDLE, instance: HANDLE, parameter: *const c_void,
        ) -> HWND;
        fn DestroyWindow(hwnd: HWND) -> i32;
    }

    #[test]
    #[ignore = "shows a notification on the desktop"]
    fn goal_d05_the_shell_takes_a_notification() {
        let class = wide("STATIC");
        let hwnd = unsafe {
            CreateWindowExW(0, class.as_ptr(), null(), 0, 0, 0, 0, 0, null_mut(), null_mut(), null_mut(), null())
        };
        assert!(!hwnd.is_null());
        let tray = Tray { tooltip: "Loog 测试".into(), items: Vec::new() };
        let icon = TrayIcon::show(hwnd, 9, tray).expect("an icon beside the clock");
        assert!(icon.notify("Loog 测试通知", "自动化测试发出的一条通知"));
        // Whether it appears is the person's choice (quiet hours); say which.
        let began = Instant::now();
        let mut shown = false;
        while !shown && began.elapsed() < Duration::from_secs(3) {
            let mut message: MSG = unsafe { std::mem::zeroed() };
            while unsafe { PeekMessageW(&mut message, hwnd, 0, 0, 1) } != 0 {
                shown |= message.message == WM_TRAY && message.lParam as u32 & 0xffff == 0x402;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        println!("balloon shown: {shown}");
        drop(icon);
        unsafe { DestroyWindow(hwnd) };
    }

    #[test]
    #[ignore = "runs a script through the shell"]
    fn goal_d08_the_shell_opens_what_it_is_handed() {
        // A script that says it ran, standing in for the browser.
        let dir = std::env::temp_dir();
        let marker = dir.join(format!("loog-open-{}.txt", std::process::id()));
        let script = dir.join(format!("loog-open-{}.vbs", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let body = format!(
            "CreateObject(\"Scripting.FileSystemObject\").CreateTextFile(\"{}\").Write \"ok\"\r\n",
            marker.display()
        );
        std::fs::write(&script, body).expect("a script");
        assert!(shell_open(null_mut(), &script.to_string_lossy()));
        let began = Instant::now();
        while std::fs::read(&marker).map_or(true, |b| b != b"ok") {
            assert!(began.elapsed() < Duration::from_secs(20), "nothing opened it");
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = std::fs::remove_file(&marker);
        let _ = std::fs::remove_file(&script);
        assert!(!open_link(null_mut(), &script.to_string_lossy()), "not a link");
    }
}
