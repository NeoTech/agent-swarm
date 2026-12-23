//! Tests of the first run of a tool (preflight_first_run.rs, NeoTech/agent-swarm#541): only a session folder that has no session file for sure can pass; each other unknown usage stays a `WAIT`.

use std::path::Path;

use crate::preflight::{Level, Outcome};
use crate::preflight_checks::Check;
use crate::preflight_first_run::*;
use crate::preflight_tests::temp;
use crate::preflight_tool::{builtin, Profile, Tool, UnknownAction};
use crate::preflight_usage::usage_check;
use crate::preflight_usage_tests::{canned, now};

fn check_with(sessions: &Path, action: UnknownAction) -> Check {
    let profile = Profile {
        path: Some(sessions.display().to_string()),
        unknown_action: action,
        ..builtin(Tool::Codex)
    };
    usage_check(&profile, None, now(), &canned("unused"))
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn a_folder_with_no_session_file_passes_and_keeps_its_plain_result() {
    let dir = temp();
    let sessions = dir.join("sessions");
    for step in ["no folder", "empty folder", "empty day folder"] {
        match step {
            "no folder" => {}
            "empty folder" => std::fs::create_dir_all(&sessions).unwrap(),
            _ => std::fs::create_dir_all(sessions.join("2026/12/03")).unwrap(),
        }
        let mut check = check_with(&sessions, UnknownAction::Wait);
        // The result of a plain `coor preflight` does not change.
        assert_eq!(
            check.outcome.line(),
            "WAIT usage unknown: no codex session file retry=600",
            "{step}"
        );
        assert!(pass(&mut check), "{step}");
        assert_eq!(check.outcome, Outcome::Ready(Level::Full), "{step}");
    }
    // A level that the user set for unknown usage stays.
    let mut check = check_with(&sessions, UnknownAction::ReviewOnly);
    assert!(pass(&mut check));
    assert_eq!(check.outcome, Outcome::Ready(Level::ReviewOnly));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn each_other_unknown_usage_stays_a_wait() {
    let old = r#"{"timestamp":"2026-11-01T00:00:00Z","rate_limits":{"primary":{"used_percent":5,"resets_at":1796749957}}}"#;
    let day_file = "2026/12/03/rollout-a.jsonl";
    for (name, file, text) in [
        ("broken text", day_file, r#"{"rate_limits": not"#),
        ("no finished turn", day_file, "{}\n"),
        ("old data", day_file, old),
        ("a file in no day folder", "rollout-a.jsonl", old),
        ("a packed file", "2026/12/03/rollout-a.jsonl.zst", "x"),
    ] {
        let dir = temp();
        write(&dir.join("sessions").join(file), text);
        let mut check = check_with(&dir.join("sessions"), UnknownAction::Wait);
        assert!(!pass(&mut check), "{name}");
        assert!(matches!(check.outcome, Outcome::Wait { .. }), "{name}");
        std::fs::remove_dir_all(dir).unwrap();
    }
    // The place of the folder has a plain file: coor cannot read it.
    let dir = temp();
    write(&dir.join("sessions"), "");
    let mut check = check_with(&dir.join("sessions"), UnknownAction::Wait);
    assert!(!pass(&mut check));
    assert!(matches!(check.outcome, Outcome::Wait { .. }));
    std::fs::remove_dir_all(dir).unwrap();
}

/// A link that goes nowhere can be a folder on a disk that is not there now.
#[cfg(unix)]
#[test]
fn a_link_does_not_prove_that_there_is_no_session() {
    let dir = temp();
    std::fs::create_dir_all(&dir).unwrap();
    let sessions = dir.join("sessions");
    std::os::unix::fs::symlink(dir.join("gone"), &sessions).unwrap();
    assert!(!proves_no_session(&sessions));
    std::fs::remove_file(&sessions).unwrap();
    assert!(proves_no_session(&sessions));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_mark_is_one_full_line() {
    assert!(is_marked("USAGE no-session-yet\nREADY full\n"));
    assert!(!is_marked("WAIT usage unknown: no codex session file\n"));
    assert!(!is_marked("WAIT USAGE no-session-yet\n"));
}

/// Issue #579: a path below a link that goes nowhere also reads "not found".
#[cfg(unix)]
#[test]
fn a_broken_link_above_the_folder_proves_nothing() {
    let dir = temp();
    std::fs::create_dir_all(dir.join("real")).unwrap();
    let link = |to: &str, name: &str| {
        std::os::unix::fs::symlink(dir.join(to), dir.join(name)).unwrap();
    };
    link("gone", "broken");
    link("real", "good");
    assert!(!proves_no_session(&dir.join("broken/sessions")));
    assert!(!proves_no_session(&dir.join("broken/codex/sessions")));
    assert!(proves_no_session(&dir.join("good/codex/sessions")));
    assert!(proves_no_session(&dir.join("real/codex/sessions")));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Issue #579: one turn gives the usage line, so the next try comes soon.
#[test]
fn a_session_with_no_usage_line_has_a_short_retry() {
    let dir = temp();
    write(&dir.join("sessions/2026/12/03/rollout-a.jsonl"), "{}\n");
    let check = check_with(&dir.join("sessions"), UnknownAction::Wait);
    assert_eq!(
        check.outcome.line(),
        "WAIT usage unknown: no rate_limits in the codex session files retry=60"
    );
    std::fs::remove_dir_all(dir).unwrap();
}
