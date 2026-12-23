//! Unit tests of one `coor preflight` run of `coor wrap` (preflight_run.rs, NeoTech/agent-swarm#541): the arguments, the result line, and a stderr diagnostic that never shows a token or a part of one.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use std::io::{self, Read};
use std::path::Path;

use super::*;
use crate::preflight::Level;

fn whole(text: &str) -> Captured {
    Captured {
        text: text.into(),
        cut: false,
    }
}

/// A made-up text in the form of a coor token.
fn token() -> String {
    let token = format!("coor1{}.{}", ".0123456789abcdef", "A".repeat(43));
    assert!(contains_token(&token), "the form of a token changed");
    token
}

/// The log line of a failed run with this stderr.
fn note(stderr: &Captured) -> String {
    parse_result(Some(2), "", stderr).1.unwrap()
}

#[test]
fn command_args_and_parse_result() {
    let overrides = Overrides {
        worker_url: Some("https://w.test".into()),
        channel: Some("o/r".into()),
        agent_id: Some("a1".into()),
        home: None,
    };
    assert_eq!(
        command_args(Tool::Codex, Path::new("/h"), &overrides),
        [
            "preflight",
            "--tool",
            "codex",
            "--home",
            "/h",
            "--allow-no-session",
            "--worker-url",
            "https://w.test",
            "--channel",
            "o/r",
            "--agent-id",
            "a1",
        ]
    );
    assert_eq!(
        parse_result(Some(10), "disk: ok\nREADY review-only\n", &whole("")),
        (Outcome::Ready(Level::ReviewOnly), None)
    );
    let (wait, line) = parse_result(Some(2), "", &whole("bad config\n"));
    assert_eq!(wait, Outcome::wait("preflight error (exit Some(2))", None));
    assert_eq!(
        line.as_deref(),
        Some("coor wrap: preflight stderr: bad config")
    );
}

/// Review of PR 557: a usage command with a longer `timeout` was stopped
/// after 120 s, and the wrap waited with no end.
#[test]
fn the_run_limit_follows_the_usage_timeout_of_the_tool() {
    let home = std::env::temp_dir().join(format!("coor-541-limit-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let limit = |tool| run_limit(tool, &home).as_secs();
    assert_eq!(limit(Tool::Claude), 120, "no config file");
    let config = "[preflight.usage.claude]\ntimeout = 180\n";
    std::fs::write(home.join("config.toml"), config).unwrap();
    assert_eq!(limit(Tool::Claude), 270);
    assert_eq!(limit(Tool::Codex), 120, "a different tool");
    std::fs::write(home.join("config.toml"), "[preflight").unwrap();
    assert_eq!(limit(Tool::Claude), 120, "a bad config file");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_token_that_the_length_limit_cuts_is_not_shown() {
    let token = token();
    // The limit of 300 characters falls at each place in the token.
    for lead in (300 - token.len())..=300 {
        let line = note(&whole(&format!(
            "{}{token}\n",
            " x".repeat(150)[..lead].to_owned()
        )));
        assert_eq!(
            line, "coor wrap: preflight stderr: stderr held a token; not shown",
            "lead {lead}"
        );
    }
    let long = note(&whole(&"y".repeat(400)));
    assert_eq!(
        long,
        format!("coor wrap: preflight stderr: {}", "y".repeat(300))
    );
}

#[test]
fn stderr_with_missing_bytes_is_not_shown() {
    let hidden = "coor wrap: preflight stderr: stderr was not complete; not shown";
    // The capture limit falls inside the token: no full token is left.
    let token = token();
    let data = format!("{}\n{token}", "z".repeat(MAX_OUTPUT - 31));
    let captured = read_bounded(data.as_bytes());
    assert!(captured.cut);
    assert!(
        !contains_token(&captured.text),
        "the test needs a cut token"
    );
    assert_eq!(note(&captured), hidden);

    struct Broken(bool);
    impl Read for Broken {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if std::mem::replace(&mut self.0, true) {
                return Err(io::Error::other("broken"));
            }
            buf[..4].copy_from_slice(b"coor");
            Ok(4)
        }
    }
    let captured = read_bounded(Broken(false));
    assert_eq!((captured.text.as_str(), captured.cut), ("coor", true));
    assert_eq!(note(&captured), hidden);

    // Exactly the limit is complete.
    assert!(!read_bounded("z".repeat(MAX_OUTPUT).as_bytes()).cut);
}

/// Issue #579: a marker of the shell around `coor wrap` gave `WAIT tool
/// mismatch` with no end. The marker of the started tool stays.
#[test]
fn the_check_does_not_get_the_markers_of_other_tools() {
    let home = std::env::temp_dir().join(format!("coor-579-markers-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    assert_eq!(other_markers(Tool::Codex, &home), ["CLAUDECODE"]);
    let codex = ["CODEX_SANDBOX", "CODEX_THREAD_ID"];
    assert_eq!(other_markers(Tool::Claude, &home), codex);
    let config = "[preflight.usage.grok]\nmarkers = [\"GROK\", \"CLAUDECODE\"]\n";
    std::fs::write(home.join("config.toml"), config).unwrap();
    assert_eq!(
        other_markers(Tool::Claude, &home),
        [codex[0], codex[1], "GROK"]
    );
    std::fs::remove_dir_all(home).unwrap();
}
