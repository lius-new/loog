//! Framework-free types. Existing model transactions migrate in later phases.
pub(crate) mod action;
pub(crate) mod notification;
pub(crate) mod notification_center;

mod dirty;
pub mod document;
pub(crate) mod document_snapshot;
pub mod encoding;
pub(crate) mod extension_ui;
pub mod geometry;
pub(crate) mod identity;
pub(crate) mod language;
pub(crate) mod line_change;
pub mod media;
pub mod pane_layout;
pub(crate) mod preview;
pub(crate) mod recent;
pub mod view;
pub mod workspace;
pub mod workspace_session;

pub mod application_layout;

pub mod window_geometry;
