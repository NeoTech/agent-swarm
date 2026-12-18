//! Tests of `coor process` (NeoTech/agent-swarm#517): the broker answer, the notice and the arguments.

use super::*;
use serde_json::{json, Value};

fn view() -> Value {
    json!({
        "version": 4,
        "commit": "abcdef1",
        "files": ["AGENTS.md", "docs/process/review.md"],
        "summary": "Review law: one more row.",
        "set_at": "2026-12-18T11:00:00.000Z",
        "process_read": null,
        "process_behind": true,
        "process_version": 4
    })
}

#[test]
fn a_view_parses_and_a_notice_names_the_files() {
    let parsed = parse(&view()).unwrap();
    assert!(parsed.behind);
    assert_eq!(parsed.version, Some(4));
    let text = notice(&parsed);
    assert!(text.contains("AGENTS.md"));
    assert!(text.contains("coor process read"));
    assert!(text.contains("version you last read (none)"));
    assert!(render(&parsed).contains("Your read: none (behind)"));
}

#[test]
fn an_empty_channel_has_no_version() {
    let parsed = parse(&json!({
        "version": null,
        "commit": null,
        "files": [],
        "summary": "",
        "set_at": null,
        "process_read": null,
        "process_behind": false,
        "process_version": null
    }))
    .unwrap();
    assert_eq!(render(&parsed), "Process version: none\n");
    assert!(notice(&parsed).contains("none"));
}

#[test]
fn a_bad_answer_is_refused() {
    let mut value = view();
    value["commit"] = json!("NOPE");
    assert!(parse(&value).is_err());
    value = view();
    value["files"] = json!(["../AGENTS.md"]);
    assert!(parse(&value).is_err());
}

#[test]
fn set_needs_a_version_and_a_summary() {
    assert!(parse_args(&["set".into()]).is_err());
    let (action, _) = parse_args(&[
        "set".into(),
        "--version".into(),
        "2".into(),
        "--summary".into(),
        "Rules changed.".into(),
        "--file".into(),
        "AGENTS.md".into(),
        "--commit".into(),
        "abc1234".into(),
    ])
    .unwrap()
    .unwrap();
    assert_eq!(
        action,
        Action::Set {
            version: 2,
            commit: Some("abc1234".into()),
            files: vec!["AGENTS.md".into()],
            summary: "Rules changed.".into(),
        }
    );
}

#[test]
fn read_takes_only_a_version() {
    let (action, _) = parse_args(&["read".into()]).unwrap().unwrap();
    assert_eq!(action, Action::Read { version: None });
    assert!(parse_args(&["read".into(), "--file".into(), "AGENTS.md".into()]).is_err());
    assert!(parse_args(&["show".into(), "--version".into(), "1".into()]).is_err());
}

#[test]
fn a_repeated_file_and_a_parent_path_are_refused() {
    assert!(parse_args(&[
        "set".into(),
        "--version".into(),
        "1".into(),
        "--summary".into(),
        "x".into(),
        "--file".into(),
        "AGENTS.md".into(),
        "--file".into(),
        "AGENTS.md".into(),
    ])
    .is_err());
    assert!(parse_args(&[
        "set".into(),
        "--version".into(),
        "1".into(),
        "--summary".into(),
        "x".into(),
        "--file".into(),
        "../secret".into(),
    ])
    .is_err());
}
