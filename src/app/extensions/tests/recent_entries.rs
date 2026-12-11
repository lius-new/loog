use super::*;

fn recent_fixture(name: &str, capability: bool, activation: bool) -> Fixture {
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["capabilities"] = if capability {
        serde_json::json!(["recent"])
    } else {
        serde_json::json!(["events"])
    };
    manifest["activation"] = if activation {
        serde_json::json!([{"kind": "recent-entry"}])
    } else {
        serde_json::json!([{"kind": "event", "name": "workspace.restore"}])
    };
    manifest["contributes"] = serde_json::json!({});
    let mut f = fixture_with(name, "", 0..0, &manifest.to_string());
    f.app = AppState::new();
    f
}

fn remember(key: &str, label: &str) -> loog_extension_host::RecentRequest {
    loog_extension_host::RecentRequest::Remember {
        key: key.into(),
        entry: loog_extension_host::RecentEntryWords {
            label: label.into(),
            detail: Some("a remote place".into()),
            icon: None,
        },
    }
}

fn generation_of(f: &Fixture) -> u64 {
    f.service.packages["example.tools"].lifecycle.generation()
}

/// An extension that is running, so its events are accepted.
fn started(f: &mut Fixture) -> u64 {
    let package = f.service.packages.get_mut("example.tools").unwrap();
    let _ = package.lifecycle.activating();
    generation_of(f)
}

#[test]
fn an_entry_is_available_while_the_extension_is_installed_enabled_declared_and_at_its_version() {
    let mut f = recent_fixture("recent-status", true, true);
    let ok = |f: &Fixture, version: Option<&str>| {
        f.service
            .recent_status("example.tools", version)
            .availability
    };
    assert_eq!(ok(&f, Some("0.1.0")), Ok(()));
    assert_eq!(ok(&f, None), Ok(()));
    assert!(ok(&f, Some("9.9.9")).is_err(), "another version");
    assert!(
        f.service
            .recent_status("example.other", None)
            .availability
            .is_err(),
        "not installed"
    );
    f.service
        .packages
        .get_mut("example.tools")
        .unwrap()
        .disabled = true;
    assert!(ok(&f, Some("0.1.0")).is_err(), "disabled");
    f.service
        .packages
        .get_mut("example.tools")
        .unwrap()
        .disabled = false;
    assert_eq!(ok(&f, Some("0.1.0")), Ok(()), "and again when enabled");

    let f = recent_fixture("recent-status-undeclared", true, false);
    assert!(
        f.service
            .recent_status("example.tools", None)
            .availability
            .is_err(),
        "without the recent-entry activation it cannot be started from the list"
    );
}

#[test]
fn what_an_extension_asks_reaches_the_list_only_with_the_capability() {
    let mut f = recent_fixture("recent-capability", false, true);
    let generation = started(&mut f);
    let effects = f.service.handle_event(
        &mut f.app,
        Event::Recent {
            id: "example.tools".into(),
            generation,
            requests: vec![remember("box-1", "Box")],
        },
    );
    assert!(
        matches!(&effects[..], [Effect::Error(message)] if message.contains("recent capability")),
        "{effects:?}"
    );

    let mut f = recent_fixture("recent-granted", true, true);
    let generation = started(&mut f);
    let effects = f.service.handle_event(
        &mut f.app,
        Event::Recent {
            id: "example.tools".into(),
            generation,
            requests: vec![remember("box-1", "Box")],
        },
    );
    let [
        Effect::Recent {
            id,
            version,
            requests,
        },
    ] = &effects[..]
    else {
        panic!("{effects:?}");
    };
    assert_eq!((id.as_str(), version.as_str()), ("example.tools", "0.1.0"));
    assert_eq!(requests.len(), 1);

    // A request from an earlier run of the extension is not applied.
    let stale = f.service.handle_event(
        &mut f.app,
        Event::Recent {
            id: "example.tools".into(),
            generation: generation + 5,
            requests: vec![remember("box-2", "Box 2")],
        },
    );
    assert!(stale.is_empty(), "{stale:?}");
}

#[test]
fn applying_requests_adds_replaces_and_forgets_entries_of_one_owner() {
    use crate::domain::recent::{Owner, RecentId};
    let mut app = AppState::new();
    let owner = Owner::Extension("example.tools".into());
    crate::app::recent_extensions::apply(
        &mut app,
        "example.tools",
        "0.1.0",
        vec![remember("box-1", "Box"), remember("box-2", "Other")],
    );
    let recents = app.explorer.model.recents();
    assert_eq!(recents.of(&owner).count(), 2);
    let entry = recents
        .get(&RecentId::new(owner.clone(), "box-2"))
        .expect("the entry is in the list");
    assert_eq!(entry.version.as_deref(), Some("0.1.0"));
    assert_eq!(entry.detail.as_deref(), Some("a remote place"));
    assert_eq!(recents.entries()[0].key, "box-2", "the newest is first");

    crate::app::recent_extensions::apply(
        &mut app,
        "example.tools",
        "0.2.0",
        vec![
            remember("box-1", "Box renamed"),
            loog_extension_host::RecentRequest::Forget {
                key: "box-2".into(),
            },
            // Refused: a label is one line. The rest of the batch still applies.
            remember("bad", "two\nlines"),
        ],
    );
    let recents = app.explorer.model.recents();
    assert_eq!(recents.of(&owner).count(), 1);
    let entry = recents.get(&RecentId::new(owner.clone(), "box-1")).unwrap();
    assert_eq!(entry.label, "Box renamed");
    assert_eq!(entry.version.as_deref(), Some("0.2.0"));

    crate::app::recent_extensions::forget_owner(&mut app, "example.tools");
    assert_eq!(app.explorer.model.recents().of(&owner).count(), 0);
}

#[test]
fn choosing_an_entry_starts_the_extension_and_hands_it_the_key_once_it_has_started() {
    let mut f = recent_fixture("recent-choose", true, true);
    let effects = f.service.activate_recent("example.tools", "box-0");
    assert!(matches!(&effects[..], [Effect::Submit(Job::Load { .. })]));
    assert!(
        f.service
            .activate_recent("example.tools", "box-0")
            .is_empty(),
        "the same key is not queued twice, and the extension is asked to start once"
    );
    assert!(
        f.service
            .activate_recent("example.tools", "box-1")
            .is_empty()
    );

    let generation = generation_of(&f);
    let effects = f.service.loaded("example.tools", generation, Ok(()));
    let handed: Vec<&str> = effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Submit(Job::Recent {
                id,
                generation: given,
                key,
                removed: false,
            }) if id == "example.tools" && *given == generation => Some(key.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(handed, ["box-0", "box-1"], "in the order they were chosen");
    assert!(f.service.pending_recent_entries.is_empty());

    // Running now: the key goes straight to it.
    let effects = f.service.activate_recent("example.tools", "box-2");
    assert!(matches!(
        &effects[..],
        [Effect::Submit(Job::Recent { key, removed: false, .. })] if key == "box-2"
    ));
}

#[test]
fn entries_waiting_for_a_start_are_bounded_and_dropped_with_the_extension() {
    let mut f = recent_fixture("recent-bounded", true, true);
    let _ = f.service.activate_recent("example.tools", "box-0");
    for n in 1..MAX_PENDING_TEST {
        assert!(
            f.service
                .activate_recent("example.tools", &format!("box-{n}"))
                .is_empty()
        );
    }
    let refused = f
        .service
        .activate_recent("example.tools", &format!("box-{MAX_PENDING_TEST}"));
    assert!(matches!(&refused[..], [Effect::Error(_)]), "{refused:?}");
    assert!(matches!(
        &f.service.activate_recent("example.other", "box-0")[..],
        [Effect::Error(_)]
    ));
    let _ = f.service.clear_sources("example.tools");
    assert!(f.service.pending_recent_entries.is_empty());
}

#[test]
fn only_a_running_extension_is_told_an_entry_was_removed() {
    let mut f = recent_fixture("recent-removed", true, true);
    assert!(
        f.service
            .recent_removed("example.tools", "box-1")
            .is_empty(),
        "a stopped extension is not started for it"
    );
    let _ = f.service.activate_recent("example.tools", "box-1");
    let generation = generation_of(&f);
    let _ = f.service.loaded("example.tools", generation, Ok(()));
    let effects = f.service.recent_removed("example.tools", "box-1");
    assert!(matches!(
        &effects[..],
        [Effect::Submit(Job::Recent { key, removed: true, .. })] if key == "box-1"
    ));
}
