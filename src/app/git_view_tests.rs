#![allow(unused_imports)]
use crate::app::context::AppContext;
use crate::features::git::actions::*;
use crate::features::git::model::*;
use crate::features::git::*;
use crate::ui::components::input::InputState;
use crate::ui::git::confirm::{GitConfirm, GitConfirmAction};
use crate::ui::git::menu::{GitMenu, GitMenuTarget};
use crate::ui::git::panel::{CONFLICTS, STAGED, UNTRACKED};
use crate::ui::theme;
use lgui::core::*;
use lgui::prelude::*;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
#[path = "git_view_tests/branch_picker_tests.rs"]
mod branch_picker_tests;
#[path = "git_view_tests/clone_tests.rs"]
mod clone_tests;
#[path = "git_view_tests/confirm_tests.rs"]
mod confirm_tests;
#[path = "git_view_tests/menu_tests.rs"]
mod menu_tests;
#[path = "git_view_tests/panel_action_tests.rs"]
mod panel_action_tests;
#[path = "git_view_tests/panel_virtualization_tests.rs"]
mod panel_virtualization_tests;
#[path = "git_view_tests/stash_switch_tests.rs"]
mod stash_switch_tests;
