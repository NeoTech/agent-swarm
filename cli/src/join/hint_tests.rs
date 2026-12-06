//! Tests for the owner hint of a repository without a usable .coor.toml (#337); local mocks only.

use super::tests::mock;
use super::*;

const INSTALL_GUIDE: &str = include_str!("../../../docs/install.md");

fn discover_with(get: impl FnOnce(&str) -> Result<Option<String>, CoorError>) -> CoorError {
    let options = parse(&["example/repo".to_string()]).unwrap();
    discover(&options, get).expect_err("discovery must fail")
}

/// The error names the owner's two steps, links the checklist, names
/// `--worker-url`, and fits the one-line limit of the error display.
fn assert_hint(error: &CoorError, problem: &str, exit_code: u8) {
    let line = error.to_string();
    assert!(line.contains(problem), "{line}");
    assert!(line.contains("ask the owner to add .coor.toml"), "{line}");
    assert!(line.contains(".coor.toml"), "{line}");
    assert!(line.contains("GitHub sign-in"), "{line}");
    assert!(line.contains(OWNER_GUIDE), "{line}");
    assert!(
        line.contains("coor join <owner/repo> --worker-url <https-url>"),
        "{line}"
    );
    assert!(line.ends_with(OWNER_GUIDE), "the line is cut: {line}");
    assert_eq!(error.exit_code(), exit_code, "{line}");
}

#[test]
fn a_missing_file_tells_what_to_ask_the_owner() {
    let (url, task) = mock(404, "missing");
    let error = discover_with(|_| fetch(&url));
    task.join().unwrap();
    assert_hint(&error, "has no .coor.toml", 2);
}

#[test]
fn a_file_without_a_broker_tells_what_to_ask_the_owner() {
    for body in ["", "channel = \"other/repo\""] {
        let error = discover_with(|_| Ok(Some(body.into())));
        assert_hint(&error, "has no worker_url", 2);
    }
}

#[test]
fn an_unreadable_file_tells_what_to_ask_the_owner() {
    for status in [302, 403, 500] {
        let (url, task) = mock(status, "no");
        let error = discover_with(|_| fetch(&url));
        task.join().unwrap();
        assert_hint(&error, "cannot read .coor.toml", 1);
    }
    let (url, task) = mock(200, &"x".repeat(16_385));
    let error = discover_with(|_| fetch(&url));
    task.join().unwrap();
    assert_hint(&error, "cannot read .coor.toml", 1);
    // A closed port: the request itself fails.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/file", closed.local_addr().unwrap());
    drop(closed);
    assert_hint(&discover_with(|_| fetch(&url)), "cannot read .coor.toml", 1);
    let error = discover_with(|_| Ok(Some("worker_url = [".into())));
    assert_hint(&error, "is not valid", 2);
}

/// The link of the message goes to a heading of docs/install.md.
#[test]
fn the_owner_guide_link_names_a_heading_of_the_install_guide() {
    let anchor = OWNER_GUIDE
        .strip_prefix("https://github.com/NeoTech/agent-swarm/blob/main/docs/install.md#")
        .expect("the link goes to docs/install.md on main");
    let found = INSTALL_GUIDE.lines().any(|line| {
        line.strip_prefix("## ").is_some_and(|heading| {
            heading
                .to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-')
                .map(|c| if c == ' ' { '-' } else { c })
                .collect::<String>()
                == anchor
        })
    });
    assert!(found, "no heading for #{anchor} in docs/install.md");
}
