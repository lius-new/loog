//! Windows 10+ backend: Win32 window, D3D11 rendering, GDI glyphs.

mod compositor;
mod d3d11;
mod ffi;
mod clipboard;
mod gdi;
mod sfnt;
mod uia;
mod uia_text;
mod system;
mod dialogs;
mod dwrite;
mod placement;
mod shell;
mod ime;
mod offscreen;
mod shaper;
mod wic;
mod window;

pub use d3d11::GpuPreference;
pub use offscreen::Offscreen;
pub use shaper::{TextShaper, MAX_LINE_BYTES};
pub use window::{modifiers_held, run, Config, Material};

/// The interface is set in the code face throughout.
const FONT: &str = "Cascadia Mono";

/// Committed memory private to this process, the figure Task Manager's
/// "commit size" shows.
pub fn private_bytes() -> u64 {
    let mut counters = ffi::PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<ffi::PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    unsafe {
        ffi::K32GetProcessMemoryInfo(ffi::GetCurrentProcess(), &mut counters, counters.cb);
    }
    counters.PrivateUsage as u64
}
