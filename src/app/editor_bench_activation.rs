//! Prevent a benchmark window from taking foreground keyboard focus on Windows.

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HCBT_ACTIVATE, HHOOK, SetWindowsHookExW, UnhookWindowsHookEx, WH_CBT,
};

pub(super) struct NoActivation(HHOOK);

impl NoActivation {
    pub(super) fn install() -> std::io::Result<Self> {
        // Thread-local: only windows created by this benchmark event loop are affected.
        let hook = unsafe {
            SetWindowsHookExW(
                WH_CBT,
                Some(deny_activation),
                std::ptr::null_mut(),
                GetCurrentThreadId(),
            )
        };
        if hook.is_null() {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(Self(hook))
        }
    }
}

impl Drop for NoActivation {
    fn drop(&mut self) {
        unsafe { UnhookWindowsHookEx(self.0) };
    }
}

unsafe extern "system" fn deny_activation(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HCBT_ACTIVATE as i32 {
        return 1;
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}
