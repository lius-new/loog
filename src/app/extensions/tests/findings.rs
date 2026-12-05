use super::*;

#[test]
fn findings_in_files_that_are_not_open_are_placed_in_the_services_own_units() {
    use crate::features::language_service::diagnostics::Severity;
    use crate::features::providers::PositionEncoding;
    let mut f = activated("findings");
    let generation = f
        .service
        .package("example.tools")
        .unwrap()
        .lifecycle
        .generation();
    let effects = f.service.handle_event(
        &mut f.app,
        Event::Findings {
            id: "example.tools".into(),
            generation,
            changes: finding_changes("session-1", "/work/a.rs", 1, 4),
        },
    );
    f.apply(effects);
    let (_, path, items) = &f.findings[0];
    assert_eq!(path, &PathBuf::from("/work/a.rs"));
    assert_eq!(items[0].severity, Severity::Error);
    assert_eq!(items[0].span.start.line, 4);
    assert_eq!(items[0].span.encoding, PositionEncoding::Utf16);
    assert_eq!(items[0].code.as_deref(), Some("E1"));
}

#[test]
fn findings_from_a_stale_generation_are_ignored() {
    let mut f = activated("findings-stale");
    let generation = f
        .service
        .package("example.tools")
        .unwrap()
        .lifecycle
        .generation();
    let effects = f.service.handle_event(
        &mut f.app,
        Event::Findings {
            id: "example.tools".into(),
            generation: generation + 1,
            changes: finding_changes("session-1", "/work/a.rs", 1, 0),
        },
    );
    assert!(effects.is_empty());
}

#[test]
fn a_withdrawn_key_clears_its_source_and_stopping_clears_all_of_them() {
    let mut f = activated("findings-withdraw");
    let generation = f
        .service
        .package("example.tools")
        .unwrap()
        .lifecycle
        .generation();
    let effects = f.service.handle_event(
        &mut f.app,
        Event::Findings {
            id: "example.tools".into(),
            generation,
            changes: finding_changes("session-1", "/work/a.rs", 2, 1),
        },
    );
    f.apply(effects);
    let source = f.findings[0].0;
    let mut withdraw = finding_changes("session-1", "/work/a.rs", 2, 1);
    withdraw.files.clear();
    withdraw.withdrawn.push("session-1".into());
    let effects = f.service.handle_event(
        &mut f.app,
        Event::Findings {
            id: "example.tools".into(),
            generation,
            changes: withdraw,
        },
    );
    f.apply(effects);
    assert_eq!(f.findings_cleared, [source]);
    // The extension's findings go when it stops, with its other results.
    let effects = f.service.stop("example.tools");
    f.apply(effects);
    assert!(f.cleared.contains(&source));
}

#[test]
fn stopping_or_failing_an_extension_withdraws_what_it_published() {
    let mut f = Fixture::provider_fixture("withdraw", "TODO\n");
    f.observe();
    f.pump_until(|f| !f.published.is_empty());
    let source = f.published[0].0;
    let effects = f.service.stop("example.tools");
    f.apply(effects);
    assert_eq!(f.cleared, [source]);
}
