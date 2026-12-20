//! Key bindings: keystrokes, the focus path, layered rules, and dispatch.
//!
//! Designed in `docs/architecture/keymap.md`. The engine here is generic: it
//! knows layers, scopes, facts and actions, and nothing about what the
//! application's scopes mean.

pub mod actions;
pub mod active;
pub mod chord;
pub mod edit;
pub mod focus_path;
pub mod load;
pub mod record;
pub mod resolve;
pub mod rules;
pub mod scope;
pub mod session;
pub mod when;

#[cfg(all(test, windows))]
mod parity_tests;
