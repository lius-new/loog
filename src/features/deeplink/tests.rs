use super::format::commit_url;
use super::*;
use std::ffi::OsString;
use std::path::Path;

fn absolute(name: &str) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(format!(r"C:\work\{name}"))
    } else {
        PathBuf::from(format!("/work/{name}"))
    }
}

fn encoded(path: &Path) -> String {
    percent_encode(&path.to_string_lossy())
}

fn percent_encode(text: &str) -> String {
    super::percent::encode(text)
}

fn open(path: &Path, extra: &str) -> String {
    format!("loog://open?path={}{extra}", encoded(path))
}

#[test]
fn open_reads_path_place_view_and_target() {
    let path = absolute("src dir/ü.rs");
    let url = open(
        &path,
        "&line=12&column=5&endLine=13&endColumn=2&view=preview&target=page%3D3%26x%3Dy",
    );
    assert_eq!(
        parse_url(&url),
        Ok(Request::Open(OpenTarget {
            resource: Resource::Native(path),
            place: Some(Place {
                line: 12,
                column: Some(5),
                end_line: Some(13),
                end_column: Some(2)
            }),
            view: Some(View::Preview),
            target: Some("page=3&x=y".into()),
        }))
    );
}

#[test]
fn scheme_is_case_insensitive_and_unknown_keys_are_ignored() {
    let path = absolute("a.txt");
    let url = format!("LOOG://open?path={}&future=1", encoded(&path));
    assert_eq!(parse_url(&url), Ok(Request::Open(OpenTarget::native(path))));
}

#[test]
fn a_column_without_a_line_has_no_place() {
    let path = absolute("a.txt");
    let request = parse_url(&open(&path, "&column=4")).unwrap();
    assert_eq!(request, Request::Open(OpenTarget::native(path)));
}

#[test]
fn open_refuses_what_it_cannot_trust() {
    let path = absolute("a.txt");
    for (url, why) in [
        ("loog://open".to_owned(), "no path"),
        ("loog://open?path=relative%2Fa.txt".to_owned(), "relative"),
        (open(&path, "&line=0"), "line zero"),
        (open(&path, "&line=x"), "line text"),
        (open(&path, "&line=999999999999"), "huge line"),
        (open(&path, "&view=both"), "view"),
        (
            open(&path, &format!("&path={}", encoded(&path))),
            "repeated",
        ),
        (open(&path, "&target=a%0Ab"), "control in target"),
        (
            open(&path, &format!("&target={}", "x".repeat(1025))),
            "long target",
        ),
        (format!("loog://open?path={}%00", encoded(&path)), "nul"),
        (
            format!("loog://open?path={}", encoded(&path)) + "#frag",
            "fragment",
        ),
        (format!("loog://open?path={} x", encoded(&path)), "space"),
        (format!("loog://open?path={}\"", encoded(&path)), "quote"),
        ("loog://open?path=%ZZ".to_owned(), "bad escape"),
        ("loog://open?path=%FF".to_owned(), "not utf-8"),
    ] {
        assert!(parse_url(&url).is_err(), "{why}");
    }
    let long = format!("loog://open?path={}", "a".repeat(MAX_URL));
    assert_eq!(parse_url(&long), Err(Error::TooLong));
}

#[test]
fn only_known_routes_exist() {
    assert_eq!(
        parse_url("loog://rm?x=1"),
        Err(Error::UnknownRoute("rm".into()))
    );
    assert_eq!(
        parse_url("loog://page/format-disk"),
        Err(Error::UnknownRoute("page/format-disk".into()))
    );
    assert_eq!(parse_url("loog://"), Err(Error::Missing("route")));
    assert_eq!(parse_url("https://open"), Err(Error::NotALink));
}

#[test]
fn pages_are_a_closed_list_and_extensions_take_install_and_query() {
    for page in Page::ALL {
        let url = format!("loog://page/{}", page.name());
        assert_eq!(
            parse_url(&url),
            Ok(Request::Page {
                page,
                query: None,
                install: None
            })
        );
    }
    assert_eq!(
        parse_url("loog://page/extensions?query=rust&install=loog.lang.rust&version=1.2.0"),
        Ok(Request::Page {
            page: Page::Extensions,
            query: Some("rust".into()),
            install: Some(Install {
                id: "loog.lang.rust".into(),
                version: Some("1.2.0".into())
            })
        })
    );
    // Install parameters mean nothing on another page.
    assert_eq!(
        parse_url("loog://page/settings?install=loog.lang.rust"),
        Ok(Request::Page {
            page: Page::Settings,
            query: None,
            install: None
        })
    );
    assert!(parse_url("loog://page/extensions?install=..%2Fevil").is_err());
}

#[test]
fn search_reads_options() {
    assert_eq!(
        parse_url("loog://search?q=fn%20main&regex=1&case=true&word=0&include=*.rs"),
        Ok(Request::Search(SearchQuery {
            text: "fn main".into(),
            regex: true,
            case_sensitive: true,
            whole_word: false,
            include: Some("*.rs".into()),
            exclude: None,
        }))
    );
    assert!(parse_url("loog://search").is_err());
    assert!(parse_url("loog://search?q=").is_err());
    assert!(parse_url("loog://search?q=a&regex=maybe").is_err());
    assert!(parse_url(&format!("loog://search?q={}", "a".repeat(MAX_TEXT + 1))).is_err());
}

#[test]
fn clone_urls_are_allow_listed() {
    for good in [
        "https://github.com/lius-new/loog.git",
        "https://user@example.com/a/b",
        "ssh://git@example.com:2222/a/b.git",
        "git@github.com:lius-new/loog.git",
        "host.example:project",
        "https://[::1]:8443/a/b",
    ] {
        assert!(safe_clone_url(good), "{good}");
        let url = format!("loog://clone?url={}", percent_encode(good));
        assert_eq!(parse_url(&url), Ok(Request::Clone { url: good.into() }));
    }
    for bad in [
        "",
        "-oProxyCommand=x",
        "--upload-pack=x",
        "file:///etc",
        "git://example.com/a",
        "ext::sh -c x",
        "ext::x",
        "fd::3",
        "http://example.com/a",
        "https://user:secret@example.com/a",
        "ssh://user:secret@example.com/a",
        "https://example.com",
        "https://-bad.example/a",
        "https://exa mple.com/a",
        "https://example.com/a b",
        "C:/repos/a",
        "C:\\repos\\a",
        "host:-x",
        "https://example.com/a?x=1",
        "https://example.com/a'b",
    ] {
        assert!(!safe_clone_url(bad), "{bad}");
        let url = format!("loog://clone?url={}", percent_encode(bad));
        assert!(parse_url(&url).is_err(), "{bad}");
    }
}

#[test]
fn git_commit_needs_a_repository_and_a_hex_sha() {
    let repo = absolute("repo");
    let url = format!("loog://git/commit?repo={}&sha=ABCDEF1234", encoded(&repo));
    assert_eq!(
        parse_url(&url),
        Ok(Request::GitCommit {
            repo: repo.clone(),
            sha: "abcdef1234".into()
        })
    );
    for sha in ["abc", "zzzzzzz", ""] {
        let url = format!("loog://git/commit?repo={}&sha={sha}", encoded(&repo));
        assert!(parse_url(&url).is_err(), "{sha}");
    }
    assert!(parse_url("loog://git/commit?repo=rel&sha=abcdef1").is_err());
    assert!(parse_url("loog://git/log").is_err());
}

#[test]
fn resource_links_carry_three_opaque_values() {
    let url =
        "loog://resource?provider=vendor.remote&instance=host%3A22&path=%2Fsrv%2Fa%20b&line=3";
    assert_eq!(
        parse_url(url),
        Ok(Request::Open(OpenTarget {
            resource: Resource::Provided {
                provider: "vendor.remote".into(),
                instance: "host:22".into(),
                path: "/srv/a b".into()
            },
            place: Some(Place {
                line: 3,
                ..Place::default()
            }),
            view: None,
            target: None,
        }))
    );
    assert!(parse_url("loog://resource?provider=a&instance=b").is_err());
}

#[test]
fn extension_routes_pass_parameters_unread() {
    assert_eq!(
        parse_url("loog://ext/vendor.tool/connect/now?host=a%20b&n=1"),
        Ok(Request::Extension {
            id: "vendor.tool".into(),
            route: "connect/now".into(),
            params: vec![("host".into(), "a b".into()), ("n".into(), "1".into())],
        })
    );
    for bad in [
        "loog://ext/vendor.tool",
        "loog://ext/Vendor/run",
        "loog://ext/vendor.tool/RUN",
        "loog://ext/vendor.tool/a_b",
        "loog://ext//run",
    ] {
        assert!(parse_url(bad).is_err(), "{bad}");
    }
    let many = (0..=MAX_PARAMS)
        .map(|index| format!("k{index}=v"))
        .collect::<Vec<_>>()
        .join("&");
    assert!(parse_url(&format!("loog://ext/a.b/run?{many}")).is_err());
    let big = format!("loog://ext/a.b/run?k={}", "v".repeat(MAX_PARAM_VALUE + 1));
    assert!(parse_url(&big).is_err());
}

#[test]
fn formatted_links_parse_back_to_the_same_request() {
    let path = absolute("dir with space/ü & ?.rs");
    let target = OpenTarget {
        resource: Resource::Native(path.clone()),
        place: Some(Place {
            line: 7,
            column: Some(3),
            end_line: None,
            end_column: Some(9),
        }),
        view: Some(View::Text),
        target: Some("table=a&row=1 #x".into()),
    };
    assert_eq!(
        parse_url(&open_url(&path, &target)),
        Ok(Request::Open(target))
    );

    let provided = OpenTarget {
        resource: Resource::Provided {
            provider: "vendor.remote".into(),
            instance: "user@host:22".into(),
            path: "/srv/ü?.txt".into(),
        },
        place: None,
        view: Some(View::Preview),
        target: None,
    };
    let url = resource_url(&provided).unwrap();
    assert_eq!(parse_url(&url), Ok(Request::Open(provided)));
    assert!(resource_url(&OpenTarget::native(path)).is_none());

    let repo = absolute("repo");
    assert_eq!(
        parse_url(&commit_url(&repo, "abcdef1")),
        Ok(Request::GitCommit {
            repo,
            sha: "abcdef1".into()
        })
    );
}

#[test]
fn a_file_url_argument_is_a_path() {
    let missing = |_: &Path| false;
    let read = |text: &str| parse_argument(&OsString::from(text), missing);
    assert_eq!(
        read("file:///home/me/my%20notes/a.rs"),
        Argument::Path("/home/me/my notes/a.rs".into(), None)
    );
    assert_eq!(
        read("file://localhost/tmp/a.txt"),
        Argument::Path("/tmp/a.txt".into(), None)
    );
    assert_eq!(
        read("file:///C:/work/a.txt"),
        Argument::Path("C:/work/a.txt".into(), None)
    );
    // A file URL naming another machine is left as written, and fails to open as any missing path.
    assert_eq!(
        read("file://server/share/a.txt"),
        Argument::Path("file://server/share/a.txt".into(), None)
    );
}

#[test]
fn arguments_are_links_or_paths_with_an_optional_place() {
    let missing = |_: &Path| false;
    let path = |text: &str| OsString::from(text);
    assert_eq!(
        parse_argument(&path("src/main.rs"), missing),
        Argument::Path("src/main.rs".into(), None)
    );
    assert_eq!(
        parse_argument(&path("src/main.rs:12"), missing),
        Argument::Path(
            "src/main.rs".into(),
            Some(Place {
                line: 12,
                ..Place::default()
            })
        )
    );
    assert_eq!(
        parse_argument(&path("src/main.rs:12:5"), missing),
        Argument::Path(
            "src/main.rs".into(),
            Some(Place {
                line: 12,
                column: Some(5),
                ..Place::default()
            })
        )
    );
    // A drive letter is not a line.
    assert_eq!(
        parse_argument(&path(r"C:\a.txt"), missing),
        Argument::Path(r"C:\a.txt".into(), None)
    );
    assert_eq!(
        parse_argument(&path(r"C:\a.txt:3"), missing),
        Argument::Path(
            r"C:\a.txt".into(),
            Some(Place {
                line: 3,
                ..Place::default()
            })
        )
    );
    assert_eq!(
        parse_argument(&path("C:5"), missing),
        Argument::Path("C:5".into(), None)
    );
    // A name that exists keeps its meaning.
    assert_eq!(
        parse_argument(&path("a.txt:12"), |_| true),
        Argument::Path("a.txt:12".into(), None)
    );
    assert_eq!(
        parse_argument(&path("a:0"), missing),
        Argument::Path("a:0".into(), None)
    );
    let url = open(&absolute("a.txt"), "");
    assert!(matches!(
        parse_argument(&OsString::from(url), missing),
        Argument::Link(Ok(Request::Open(_)))
    ));
    assert!(matches!(
        parse_argument(&path("loog://nope"), missing),
        Argument::Link(Err(_))
    ));
}

#[test]
fn an_extension_link_round_trips_through_the_formatter() {
    let params = vec![
        ("host".to_owned(), "a b&c=d".to_owned()),
        ("note".to_owned(), "日本語 / ?".to_owned()),
    ];
    let unique = params;
    let url = extension_url("vendor.tool", "connect/now", &unique).unwrap();
    assert_eq!(
        parse_url(&url),
        Ok(Request::Extension {
            id: "vendor.tool".into(),
            route: "connect/now".into(),
            params: unique,
        })
    );
    assert!(extension_url("Vendor", "run", &[]).is_err());
    assert!(extension_url("vendor.tool", "Run", &[]).is_err());
    assert!(extension_url("vendor.tool", "/run", &[]).is_err());
    let huge = vec![("k".to_owned(), "v".repeat(MAX_URL))];
    assert!(extension_url("vendor.tool", "run", &huge).is_err());
}
