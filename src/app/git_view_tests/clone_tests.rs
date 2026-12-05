use super::*;
use crate::app::state::AppState;
use crate::ui::git::clone::*;
use lgui::prelude::State;

#[test]
fn long_repository_url_keeps_its_editing_tail_visible() {
    assert_eq!(visible_tail("abcdefgh", 5), "…efgh");
    assert_eq!(visible_tail("repo", 8), "repo");
}
