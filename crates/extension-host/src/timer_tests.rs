use super::*;
#[test]
fn answer_budget_counts_empty_records_and_rejection_keeps_prior_credit() {
    let mut state = HostState::new(&Limits::default());
    state
        .push_provided(Provided::Hover {
            request: 1,
            answer: Some(WireHover {
                contents: "small".into(),
                range: None,
            }),
        })
        .unwrap();
    let before = state.provided_bytes;
    let error = host::Host::provide_completion_batch(&mut state, 2, vec![0xff], false).unwrap_err();
    assert!(matches!(error.kind, WitErrorKind::InvalidEdit));
    assert_eq!(state.provided_bytes, before);
    assert_eq!(state.provided.len(), 1);
    let json = format!("[{}]", vec![r#"{"label":""}"#; 100000].join(","));
    let items = completion_batch::decode(&json).unwrap();
    let error = state
        .push_provided(Provided::Completions {
            request: 2,
            items,
            incomplete: false,
        })
        .unwrap_err();
    assert!(matches!(error.kind, WitErrorKind::LimitExceeded));
    assert_eq!(state.provided_bytes, before);
    assert_eq!(state.provided.len(), 1);
}
#[test]
fn text_writes_preserve_the_existing_save_participant_restriction() {
    let mut state = HostState::new(&Limits::default());
    state.save_requests.insert(7);
    let error = host::Host::process_write_text(&mut state, 99, "中😀".into()).unwrap_err();
    assert!(matches!(error.kind, WitErrorKind::PermissionDenied));
}
#[test]
fn timers_are_bounded_cancellable_and_instance_owned() {
    let mut state = HostState::new(&Limits::default());
    let before = host::Host::monotonic_nanoseconds(&mut state);
    let first = host::Host::timer_start(&mut state, 0).unwrap();
    for _ in 1..64 {
        host::Host::timer_start(&mut state, 1000).unwrap();
    }
    assert!(host::Host::timer_start(&mut state, 0).is_err());
    host::Host::timer_cancel(&mut state, first);
    assert!(host::Host::timer_start(&mut state, 0).is_ok());
    assert!(host::Host::timer_start(&mut state, 86_400_001).is_err());
    assert!(host::Host::monotonic_nanoseconds(&mut state) >= before);
}
