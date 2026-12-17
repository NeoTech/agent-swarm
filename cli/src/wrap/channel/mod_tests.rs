//! Tests of the options of `coor channel` (mod.rs, NeoTech/agent-swarm#480); the command form is the one that session.rs writes into the MCP config.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| w.to_string()).collect()
}

fn abs() -> &'static str {
    if cfg!(windows) {
        "C:\\h"
    } else {
        "/h"
    }
}

#[test]
fn the_options_of_the_mcp_config() {
    let args = parse(&words(&["--home", abs(), "--session", "42"]))
        .unwrap()
        .unwrap();
    assert_eq!(args.home, PathBuf::from(abs()));
    assert_eq!(args.session, "42");
    assert_eq!(parse(&words(&["--help"])).unwrap(), None);
}

#[test]
fn bad_options_are_refused() {
    let home = format!("--home={}", abs());
    for bad in [
        vec![],
        vec![home.as_str()],
        vec!["--session", "1"],
        vec!["--home", "rel", "--session", "1"],
        vec![home.as_str(), "--session", "1a"],
        vec![home.as_str(), "--session", "../1"],
        vec![home.as_str(), home.as_str(), "--session", "1"],
        vec![home.as_str(), "--session", "1", "--session", "2"],
        vec![home.as_str(), "--session", "1", "extra"],
        vec![home.as_str(), "--session", "1", "--bogus"],
        vec!["--help=x"],
    ] {
        let err = parse(&words(&bad)).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{bad:?}");
    }
}

#[test]
fn a_missing_session_folder_is_a_clean_error() {
    let dir = std::env::temp_dir().join(format!("coor-480-none-{}", std::process::id()));
    let home = std::path::absolute(&dir).unwrap();
    let words = words(&["--home", home.to_str().unwrap(), "--session", "7"]);
    let err = run(&words).unwrap_err();
    assert!(
        err.to_string()
            .contains("not the folder of a coor wrap session"),
        "{err}"
    );
}
