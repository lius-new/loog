use super::*;

#[test]
fn a_completion_provider_answers_with_items_that_carry_their_origin_and_resolve_back_to_it() {
    let mut f = Fixture::provider_fixture("complete", "lo");
    f.service.set_clock(|| 0); // cold-start time is not what this test measures
    let (asked, effects) = f.service.request_completion(&f.app, 0, 2, None);
    assert_eq!(asked, 1);
    f.apply(effects);
    f.pump_until(|f| !f.offered.is_empty());
    let (source, items) = f.offered[0].clone();
    assert!(source & crate::features::providers::EXTERNAL_SOURCE != 0);
    let (items, incomplete) = items.expect("an answer in time");
    assert!(!incomplete);
    let labels: Vec<_> = items.iter().map(|i| i["label"].as_str().unwrap()).collect();
    assert_eq!(labels, ["loog_hello", "loog_world"]);
    assert_eq!(items[1]["x-loog"]["extension"], "example.tools");
    assert_eq!(items[1]["x-loog"]["data"], "world");

    // The item goes back to the extension that offered it, with its own data.
    let effects = f
        .service
        .request_completion_resolve(&f.app, source, &items[1]);
    f.apply(effects);
    f.pump_until(|f| !f.resolved.is_empty());
    assert_eq!(f.resolved[0].1["documentation"], "docs for world");
}

#[test]
fn language_providers_answer_with_the_replies_a_server_would_give_and_only_for_the_asked_state() {
    use crate::features::language_service::request::Feature;
    let probe =
        std::env::temp_dir().join(format!("loog-ext-doc-{}-language.txt", std::process::id()));
    let language = language_of(&probe);
    let kinds = [
        ("hover", "hover"),
        ("definition", "definition"),
        ("document-symbols", "outline"),
        ("signature-help", "signature"),
        ("inlay-hints", "hints"),
        ("code-actions", "actions"),
    ];
    let entries: String = kinds
        .iter()
        .map(|(kind, name)| {
            format!(
                "{{ \"id\": \"example.tools.{name}\", \"kind\": \"{kind}\", \"selector\": {{ \"languages\": [\"{language}\"] }} }},"
            )
        })
        .collect();
    let manifest = provider_manifest(&language)
        .replace("\"providers\": [", &format!("\"providers\": [{entries}"));
    let mut f = fixture_with("language", "hello world", 0..0, &manifest);
    f.service.set_clock(|| 0); // cold-start time is not what this test measures
    let file = f.app.workspace.file_id_for_path(&f.path).unwrap();
    let now = f.app.workspace.documents[&file].stamp(file);
    let stamp = crate::features::language_service::sync::Stamp {
        incarnation: now.incarnation,
        version: now.version,
    };
    let answer_to = |f: &mut Fixture, token: u64, feature, start, end| {
        let mut effects = Vec::new();
        let asked = f.service.request_language(
            &f.app,
            &LanguageAsk {
                stamp,
                resource: f.path.clone().into(),
                feature,
                start,
                end,
                extra: serde_json::Value::Null,
                target: None,
                server: None,
                timeout: None,
            },
            token,
            &mut effects,
        );
        assert_eq!(asked, 1, "{feature:?}");
        f.apply(effects);
        f.pump_until(|f| f.language.iter().any(|(t, _)| *t == token));
        let (_, answer) = f.language.iter().find(|(t, _)| *t == token).unwrap();
        let answer = answer.as_ref().expect("an answer in time");
        assert!(answer.source & crate::features::providers::EXTERNAL_SOURCE != 0);
        answer.value.clone()
    };

    let hover = answer_to(&mut f, 1, Feature::Hover, 6, 6);
    assert_eq!(hover["contents"]["value"], "hover at 6 of 11 bytes");
    assert_eq!(hover["range"]["start"]["character"], 6);

    let places = answer_to(&mut f, 2, Feature::Definition, 0, 0);
    assert_eq!(places[0]["range"]["start"]["line"], 2);
    assert_eq!(places[0]["range"]["start"]["character"], 3);

    let outline = answer_to(&mut f, 3, Feature::DocumentSymbol, 0, 0);
    assert_eq!(outline[0]["name"], "outer");
    assert_eq!(outline[0]["children"][0]["name"], "inner");

    let signature = answer_to(&mut f, 4, Feature::SignatureHelp, 3, 3);
    assert_eq!(signature["activeParameter"], 1);
    assert_eq!(
        signature["signatures"][0]["parameters"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let hints = answer_to(&mut f, 5, Feature::InlayHint, 0, 11);
    assert_eq!(hints[0]["label"], "hint:");
    assert_eq!(hints[0]["kind"], 2);

    let actions = answer_to(&mut f, 6, Feature::CodeAction, 0, 5);
    assert_eq!(actions[0]["title"], "Mark the selection");
    let uri = crate::features::language_service::uri::file_uri(&f.path).unwrap();
    assert_eq!(
        actions[0]["edit"]["changes"][&uri][0]["newText"],
        "[marked]"
    );
    assert_eq!(
        actions[0]["edit"]["changes"][&uri][0]["range"]["end"]["character"],
        5
    );

    // A request for a state the document has left is not asked at all.
    let mut stale = LanguageAsk {
        feature: Feature::Hover,
        resource: f.path.clone().into(),
        stamp,
        start: 0,
        end: 0,
        extra: serde_json::Value::Null,
        target: None,
        server: None,
        timeout: None,
    };
    stale.stamp.version += 1;
    let mut effects = Vec::new();
    assert_eq!(
        f.service.request_language(&f.app, &stale, 9, &mut effects),
        0
    );
    assert!(effects.is_empty());
    // And a feature no provider declares has nobody to ask.
    let providers = f.service.language_providers(Feature::References, &language);
    assert!(providers.is_empty());
}

#[test]
fn one_extension_cannot_hold_more_requests_open_than_the_cap_allows() {
    use crate::features::language_service::request::Feature;
    let probe = std::env::temp_dir().join(format!("loog-ext-doc-{}-cap.txt", std::process::id()));
    let language = language_of(&probe);
    let manifest = provider_manifest(&language).replace(
        "\"providers\": [",
        &format!(
            "\"providers\": [{{ \"id\": \"example.tools.hover\", \"kind\": \"hover\", \"selector\": {{ \"languages\": [\"{language}\"] }} }},"
        ),
    );
    let mut f = fixture_with("cap", "x", 0..0, &manifest);
    f.service.set_clock(|| 0);
    let mut paths = Vec::new();
    for n in 0..40 {
        let path =
            std::env::temp_dir().join(format!("loog-ext-doc-{}-cap-{n}.txt", std::process::id()));
        f.app.workspace.open_path(path.clone(), "x".into());
        paths.push(path);
    }
    let mut asked = 0;
    for path in &paths {
        let file = f.app.workspace.file_id_for_path(path).unwrap();
        let now = f.app.workspace.documents[&file].stamp(file);
        let ask = LanguageAsk {
            feature: Feature::Hover,
            resource: path.clone().into(),
            stamp: crate::features::language_service::sync::Stamp {
                incarnation: now.incarnation,
                version: now.version,
            },
            start: 0,
            end: 0,
            extra: serde_json::Value::Null,
            target: None,
            server: None,
            timeout: None,
        };
        let mut effects = Vec::new();
        asked += f.service.request_language(&f.app, &ask, 1, &mut effects);
        // Nothing is submitted: the answers are not what this test is about.
    }
    assert_eq!(asked, 32, "the rest were refused, not queued");
}

#[test]
fn an_item_filed_under_another_source_is_never_sent_for_resolving() {
    let mut f = Fixture::provider_fixture("forged", "lo");
    f.service.set_clock(|| 0); // cold-start time is not what this test measures
    let (_, effects) = f.service.request_completion(&f.app, 0, 2, None);
    f.apply(effects);
    f.pump_until(|f| !f.offered.is_empty());
    let (source, items) = f.offered[0].clone();
    let item = items.unwrap().0[0].clone();
    assert!(
        f.service
            .request_completion_resolve(&f.app, source ^ 0x40, &item)
            .is_empty()
    );
    let mut forged = item.clone();
    forged["x-loog"]["extension"] = serde_json::json!("other.ext");
    assert!(
        f.service
            .request_completion_resolve(&f.app, source, &forged)
            .is_empty()
    );
}

#[test]
fn a_completion_answer_that_misses_its_deadline_is_reported_as_no_items() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    let mut f = Fixture::provider_fixture("slow", "lo");
    let now = Arc::new(AtomicU64::new(0));
    let clock = now.clone();
    f.service.set_clock(move || clock.load(Ordering::Relaxed));
    let (_, effects) = f.service.request_completion(&f.app, 0, 2, None);
    f.apply(effects);
    now.store(60_000, Ordering::Relaxed); // the cold start took far too long
    f.pump_until(|f| !f.offered.is_empty());
    assert!(
        f.offered[0].1.is_none(),
        "the session is told to stop waiting"
    );
}

#[test]
fn languages_without_a_completion_provider_ask_nobody() {
    let mut f = fixture_with("nobody", "lo", 0..0, &provider_manifest("no-such-language"));
    let (asked, effects) = f.service.request_completion(&f.app, 0, 2, None);
    assert_eq!(asked, 0);
    assert!(effects.is_empty());
}
