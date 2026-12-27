//! Loog on its own renderer: a first cut of the editor without lgui.
//!
//! Layer map:
//!   ui/            — what is on screen and how it answers input
//!   domain/        — framework-free types
//!   features/      — rules without I/O
//!   infrastructure/ — files, processes and other adapters
//!   crates/render  — window host, D3D11 renderer and text shaping
// Keep debug builds attached to the launching console so `cargo run` can be
// stopped with Ctrl+C. Test binaries also need a console for native PTY probes.
// Packaged release builds remain windowed and do not open a console window.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions), not(test)),
    windows_subsystem = "windows"
)]
// The MSVC linker reports the export library it makes because the bundled
// Tree-sitter C code exports its API; that line is not a problem.
#![allow(linker_messages)]
#![allow(dead_code)] // the data layer & palette expose an intentionally broad API

mod app;
mod domain;
mod features;
mod infrastructure;
#[cfg(all(windows, feature = "pool-alloc"))]
mod pool_alloc;
#[cfg(windows)]
mod ui;

/// Opt-in (--features pool-alloc): serves small allocations from a size-class pool, which keeps
/// memory lower than the system heap when blocks of many sizes are allocated and freed.
/// Not installed in test builds: the tests run many threads at once, and the pool's single lock
/// would make them contend. Its own tests drive it directly.
#[cfg(all(windows, feature = "pool-alloc", not(test)))]
#[global_allocator]
static ALLOCATOR: pool_alloc::PoolAlloc = pool_alloc::PoolAlloc;

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    ui::run(std::env::args_os().nth(1).map(Into::into))?;
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Loog's renderer is only implemented for Windows.");
}
