//! Extension model: manifest, activation, command precedence, lifecycle and
//! trust rules. No GUI, file system, network or Wasm runtime lives here; the
//! runtime is in `infrastructure/extensions` and orchestration in
//! `app/extensions`.
pub mod activation;
pub mod command;
pub mod input;
pub mod lifecycle;
pub mod manifest;
pub mod motion;
pub(crate) mod preview;
pub mod providers;
pub mod range;
pub mod registry;
pub mod resource_paths;
pub mod savediff;
pub mod schema;
pub mod settings;
pub mod snippets;
pub mod trust;
pub mod ui;
