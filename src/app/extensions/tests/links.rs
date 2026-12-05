use super::*;

#[test]
fn a_link_only_reaches_an_installed_enabled_extension_that_declared_the_route() {
    let mut f = link_fixture("link-target", true, true);
    let target = f.service.link_target("example.tools", "connect").unwrap();
    assert_eq!(target.label, "Connect to a server");
    assert!(
        f.service
            .link_target("example.missing", "connect")
            .unwrap_err()
            .contains("not installed")
    );
    assert!(
        f.service
            .link_target("example.tools", "other")
            .unwrap_err()
            .contains("no link route")
    );
    f.service
        .packages
        .get_mut("example.tools")
        .unwrap()
        .disabled = true;
    assert!(
        f.service
            .link_target("example.tools", "connect")
            .unwrap_err()
            .contains("disabled")
    );
    // A disabled or missing extension is not started or given anything.
    assert_eq!(
        errors(
            &f.service
                .deliver_link("example.tools", "connect", Vec::new())
        )
        .len(),
        1
    );
    assert!(f.service.pending_links.is_empty());

    let f = link_fixture("link-undeclared", false, false);
    assert!(f.service.link_target("example.tools", "connect").is_err());
}

#[test]
fn a_link_starts_a_stopped_extension_once_and_is_handed_over_when_it_has_started() {
    let mut f = link_fixture("link-start", true, true);
    let params = vec![("host".to_owned(), "a b".to_owned())];
    let first = f
        .service
        .deliver_link("example.tools", "connect", params.clone());
    assert!(matches!(&first[..], [Effect::Submit(Job::Load { .. })]));
    // While it starts, more links wait; the extension is asked to start only once.
    for _ in 1..links_max() {
        assert!(
            f.service
                .deliver_link("example.tools", "connect", params.clone())
                .is_empty()
        );
    }
    assert_eq!(
        errors(
            &f.service
                .deliver_link("example.tools", "connect", params.clone())
        )
        .len(),
        1,
        "the ninth waits for nothing"
    );
    assert_eq!(f.service.pending_links["example.tools"].len(), links_max());

    let delivered = f.service.links_after_start("example.tools", 1);
    assert_eq!(delivered.len(), links_max());
    let links: Vec<u64> = delivered
        .iter()
        .map(|effect| match effect {
            Effect::Submit(Job::Link {
                link,
                route,
                params: given,
                ..
            }) => {
                assert_eq!(route, "connect");
                assert_eq!(given, &params);
                *link
            }
            _ => panic!("a link job"),
        })
        .collect();
    assert!(links.windows(2).all(|pair| pair[0] < pair[1]), "in order");
    assert!(f.service.pending_links.is_empty());
    assert_eq!(f.service.open_links.len(), links_max());
}

#[test]
fn a_running_extension_gets_the_link_at_once_and_its_answer_or_silence_is_reported() {
    let mut f = link_fixture("link-active", true, true);
    let package = f.service.packages.get_mut("example.tools").unwrap();
    let _ = package.lifecycle.activating();
    let _ = package.lifecycle.active();
    let effects = f
        .service
        .deliver_link("example.tools", "connect", Vec::new());
    let [Effect::Submit(Job::Link { link, .. })] = &effects[..] else {
        panic!("{}", effects.len());
    };
    let link = *link;
    assert!(f.service.open_links.contains_key(&link));
    let failures = f.service.links_completed(
        "example.tools",
        vec![loog_extension_host::LinkCompletion {
            id: link,
            failure: Some("no such server".into()),
        }],
    );
    assert_eq!(errors(&failures).len(), 1);
    assert!(errors(&failures)[0].contains("no such server"));
    assert!(f.service.open_links.is_empty());

    let effects = f
        .service
        .deliver_link("example.tools", "connect", Vec::new());
    assert_eq!(effects.len(), 1);
    assert!(f.service.expire_links(std::time::Instant::now()).is_empty());
    let late = std::time::Instant::now() + crate::app::extensions::links::ANSWER_WITHIN;
    let reported = f.service.expire_links(late);
    assert_eq!(errors(&reported).len(), 1);
    assert!(f.service.expire_links(late).is_empty(), "reported once");
    // Stopping forgets what waited.
    f.service
        .deliver_link("example.tools", "connect", Vec::new());
    f.service.forget_links("example.tools");
    assert!(f.service.open_links.is_empty());
}
