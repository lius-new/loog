//! Reads the system's preferences. A change arrives as a window message, after
//! which they are read again.

use super::ffi::*;
use crate::preferences::{Contrast, Preferences};
use crate::style::Color;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;

pub const WM_SETTINGCHANGE: u32 = 0x001A;
pub const WM_THEMECHANGED: u32 = 0x031A;
pub const WM_SYSCOLORCHANGE: u32 = 0x0015;
pub const WM_POWERBROADCAST: u32 = 0x0218;

#[repr(C)]
struct HighContrast {
    size: u32,
    flags: u32,
    scheme: *mut u16,
}

#[repr(C)]
#[derive(Default)]
struct PowerStatus {
    line: u8,
    battery: u8,
    percent: u8,
    saver: u8,
    life: u32,
    full_life: u32,
}

#[link(name = "user32")]
extern "system" {
    fn SystemParametersInfoW(action: u32, param: u32, data: *mut c_void, flags: u32) -> i32;
    fn GetSysColor(index: i32) -> u32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetSystemPowerStatus(status: *mut PowerStatus) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    fn RegGetValueW(
        key: isize,
        subkey: *const u16,
        value: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut c_void,
        size: *mut u32,
    ) -> i32;
}

/// Whether applications are asked to be dark.
fn dark() -> bool {
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = wide("AppsUseLightTheme");
    let (mut light, mut size) = (1u32, 4u32);
    // HKEY_CURRENT_USER, RRF_RT_REG_DWORD
    let status = unsafe {
        RegGetValueW(0x8000_0001u32 as i32 as isize, key.as_ptr(), name.as_ptr(), 0x10, null_mut(), (&mut light as *mut u32).cast(), &mut size)
    };
    status == 0 && light == 0
}

fn contrast() -> Option<Contrast> {
    let mut high = HighContrast { size: size_of::<HighContrast>() as u32, flags: 0, scheme: null_mut() };
    // SPI_GETHIGHCONTRAST; HCF_HIGHCONTRASTON
    let read = unsafe { SystemParametersInfoW(0x42, high.size, (&mut high as *mut HighContrast).cast(), 0) };
    (read != 0 && high.flags & 1 != 0).then(system_colors)
}

/// The colours the current theme gives windows, their text and selections.
pub fn system_colors() -> Contrast {
    // 0x00BBGGRR
    let color = |index| {
        let c = unsafe { GetSysColor(index) };
        Color::rgb((c & 0xff) << 16 | (c & 0xff00) | (c >> 16 & 0xff))
    };
    Contrast {
        background: color(5),
        foreground: color(8),
        highlight: color(13),
        highlight_text: color(14),
        disabled: color(17),
        link: color(26),
    }
}

/// SPI_GETCLIENTAREAANIMATION: the "show animations" switch.
fn animations() -> bool {
    let mut on = 1i32;
    let read = unsafe { SystemParametersInfoW(0x1042, 0, (&mut on as *mut i32).cast(), 0) };
    read == 0 || on != 0
}

fn power_saving() -> bool {
    let mut status = PowerStatus::default();
    let read = unsafe { GetSystemPowerStatus(&mut status) };
    // Unplugged, or battery saver on.
    read != 0 && (status.line == 0 || status.saver == 1)
}

pub fn read() -> Preferences {
    Preferences { dark: dark(), contrast: contrast(), reduced_motion: !animations(), power_saving: power_saving() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn powershell(script: &str) -> String {
        let out = Command::new("powershell").args(["-NoProfile", "-Command", script]).output().expect("powershell");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[test]
    fn goal_d06_the_system_theme_is_read() {
        let light = powershell(
            "(Get-ItemProperty 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize' -ErrorAction SilentlyContinue).AppsUseLightTheme",
        );
        assert_eq!(read().dark, light == "0", "AppsUseLightTheme = {light:?}");
    }

    #[test]
    fn goal_e04_the_animation_switch_is_read() {
        let on = powershell(
            "Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SystemInformation]::UIEffectsEnabled | Out-Null; \
             Add-Type -MemberDefinition '[DllImport(\"user32.dll\")] public static extern bool SystemParametersInfo(uint a, uint b, ref int c, uint d);' -Name N -Namespace U; \
             $v = 1; [U.N]::SystemParametersInfo(0x1042, 0, [ref]$v, 0) | Out-Null; $v",
        );
        assert_eq!(read().reduced_motion, on == "0", "client area animation = {on:?}");
    }

    #[test]
    fn goal_f04_system_colours_are_read_in_the_right_order() {
        let expected = powershell(
            "Add-Type -AssemblyName System.Drawing; $c = [System.Drawing.SystemColors]; \
             ($c::Window, $c::WindowText, $c::Highlight, $c::HighlightText, $c::GrayText | ForEach-Object { '{0:x2}{1:x2}{2:x2}' -f $_.R, $_.G, $_.B }) -join ' '",
        );
        let c = system_colors();
        let read: Vec<String> = [c.background, c.foreground, c.highlight, c.highlight_text, c.disabled]
            .iter()
            .map(|c| {
                let [r, g, b, _] = c.to_f32().map(|v| (v * 255.0).round() as u8);
                format!("{r:02x}{g:02x}{b:02x}")
            })
            .collect();
        assert_eq!(read.join(" "), expected);
    }

    #[test]
    fn goal_e03_the_power_source_is_read() {
        let line = powershell(
            "Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SystemInformation]::PowerStatus.PowerLineStatus",
        );
        // Battery saver can ask for less power while plugged in.
        if line == "Offline" {
            assert!(read().power_saving);
        }
        let mut status = PowerStatus::default();
        assert_ne!(unsafe { GetSystemPowerStatus(&mut status) }, 0);
        assert_eq!(status.line == 0, line == "Offline", "line status {} against {line:?}", status.line);
    }
}
