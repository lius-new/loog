use super::*;
use crate::app::state::AppState;
use crate::ui::git::stash_switch::*;
use lgui::prelude::State;

fn files(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn names_a_few_files_and_counts_the_rest() {
    assert_eq!(describe_files(&[]), "your files");
    assert_eq!(describe_files(&files(&["a"])), "a");
    assert_eq!(describe_files(&files(&["a", "b"])), "a and b");
    assert_eq!(describe_files(&files(&["a", "b", "c"])), "a, b and c");
    assert_eq!(
        describe_files(&files(&["a", "b", "c", "d", "e"])),
        "a, b, c and 2 more files"
    );
}
