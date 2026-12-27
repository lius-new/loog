//! The window host and GPU code, which executes a [`crate::Plan`]. Nothing
//! above this module is platform specific. Only Windows is implemented.

#[cfg(windows)]
pub mod win32;
