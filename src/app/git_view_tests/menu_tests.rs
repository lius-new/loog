use super::*;
use crate::app::state::AppState;
use crate::ui::git::menu::*;
use crate::ui::git::panel::UNSTAGED;
use lgui::prelude::State;

fn labels(target: &GitMenuTarget, app: &AppState) -> Vec<String> {
    entries(target, &app.git, &GitStoreSnapshot::default())
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::Item { label, .. } => Some(label),
            Entry::Separator | Entry::Message(_) => None,
        })
        .collect()
}

fn file(section: u8) -> GitMenuTarget {
    GitMenuTarget::File {
        repository: PathBuf::from("repo"),
        path: PathBuf::from("src/main.rs"),
        section,
    }
}

#[test]
fn file_menus_offer_the_section_actions() {
    let app = AppState::new();
    assert!(
        !labels(&file(STAGED), &app)
            .iter()
            .any(|label| label == "Discard Changes" || label.contains("Stage"))
    );
    let unstaged = labels(&file(UNSTAGED), &app);
    assert!(
        unstaged.iter().any(|label| label == "Discard Changes")
            && !unstaged.iter().any(|label| label.contains("Stage"))
    );
    assert!(
        labels(&file(UNTRACKED), &app)
            .iter()
            .any(|label| label == "Delete File")
    );
    let conflicts = labels(&file(CONFLICTS), &app);
    assert!(
        conflicts.iter().any(|label| label == "Keep Current (Ours)")
            && conflicts.iter().any(|label| label == "Mark as Resolved")
    );
}

#[test]
fn tag_remote_menu_handles_empty_errors_and_replaced_requests() {
    let app = AppState::new();
    let mut menu = GitMenu {
        pos: (0.0, 0.0),
        target: GitMenuTarget::TagPushRemotes {
            repository: "repo".into(),
            name: "v1.0".into(),
            request: 2,
            remotes: None,
        },
        hover: None,
    };
    assert!(!menu.finish_tag_remotes(1, Ok(vec!["stale".into()])));
    assert!(
        matches!(&entries(&menu.target, &app.git, &GitStoreSnapshot::default())[0], Entry::Message(message) if message == "Loading remotes…")
    );
    assert!(menu.finish_tag_remotes(2, Ok(Vec::new())));
    assert!(
        matches!(&entries(&menu.target, &app.git, &GitStoreSnapshot::default())[0], Entry::Message(message) if message == "No remotes configured.")
    );
    assert!(menu.finish_tag_remotes(2, Err("Could not load remotes.".into())));
    assert!(
        matches!(&entries(&menu.target, &app.git, &GitStoreSnapshot::default())[0], Entry::Message(message) if message == "Could not load remotes.")
    );
    menu.target = GitMenuTarget::Tags {
        repository: "other".into(),
        name: "v2.0".into(),
    };
    assert!(!menu.finish_tag_remotes(2, Ok(vec!["origin".into()])));
}

#[test]
fn history_commit_menu_offers_open_tag_creation_and_revert() {
    let target = GitMenuTarget::HistoryCommit {
        repository: PathBuf::from("repo"),
        oid: "abc".into(),
    };
    assert_eq!(
        labels(&target, &AppState::new()),
        [
            "Open Commit Changes",
            "New Tag…",
            "Revert Commit",
            "Copy Loog Link"
        ]
    );
}

#[test]
fn commit_menu_reflects_the_options() {
    let mut app = AppState::new();
    app.git.ui.commit_amend = true;
    let entries = entries(
        &GitMenuTarget::Commit,
        &app.git,
        &GitStoreSnapshot::default(),
    );
    let checked = entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Item {
                label,
                checked: Some(checked),
                ..
            } => Some((label.as_str(), *checked)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(checked, [("Amend Last Commit", true), ("Sign Off", false)]);
}
