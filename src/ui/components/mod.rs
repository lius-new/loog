//! Reusable, state-driven UI primitives.

pub(crate) mod button;
pub mod divider;
pub mod input;
pub mod loading_indicator;
pub mod multiline;
pub mod progress_ring;
pub mod resize_handle;
pub mod scrollbar;
pub mod search_field;
pub(crate) mod tab_motion;
pub(crate) mod tab_tooltip;
pub mod text;

pub(crate) mod dialog;
pub(crate) mod display;
pub(crate) mod item;
pub(crate) mod menu;
pub mod state_access;
pub(crate) mod toggle;
// Components no view uses yet keep `dead_code` quiet where they are declared;
// the gallery test renders every one of them.
#[allow(dead_code)]
pub(crate) mod data;
#[allow(dead_code)]
pub(crate) mod feedback;
#[allow(dead_code)]
pub(crate) mod form;
#[cfg(test)]
mod gallery_tests;
#[allow(dead_code)]
pub(crate) mod keys;
#[allow(dead_code)]
pub(crate) mod kit;
#[allow(dead_code)]
pub(crate) mod navigation;
#[allow(dead_code)]
pub(crate) mod overlay;
