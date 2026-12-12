//! Tests of `coor digest --mine` (NeoTech/agent-swarm#421) with small fakes: the conflict, CI, head, gone-PR, first-run, option and state rules. The runs on recorded GitHub answers are in digest_mine_recorded_tests.rs.

use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::{json, Value};

use super::*;
use crate::digest::parse;
use crate::digest_mine_state::{key, load, save, LastRun, SeenPr};
use crate::pick_issue::parse_time;

fn at(text: &str) -> i64 {
    parse_time(text).expect("a time")
}

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|w| w.to_string()).collect()
}

fn temp_home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coor-mine-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn seen_pr(title: &str, head: &str, mergeable: &str) -> SeenPr {
    SeenPr {
        title: title.into(),
        head: head.into(),
        base: "main".into(),
        mergeable: mergeable.into(),
    }
}

fn pr(number: u64, head: &str, mergeable: &str, rollup: Value) -> Value {
    json!({"number": number, "title": format!("fix: pr {number}\u{1b}[2J"), "headRefOid": head,
        "baseRefName": "main", "mergeable": mergeable, "isDraft": false,
        "createdAt": "2026-12-01T00:00:00Z", "updatedAt": "2026-12-01T00:00:00Z",
        "statusCheckRollup": rollup})
}

fn last_with(prs: &[(u64, &str, &str)], at_time: i64) -> LastRun {
    LastRun {
        at: at_time,
        prs: prs
            .iter()
            .map(|(n, head, m)| (*n, seen_pr("old title", head, m)))
            .collect(),
        seen: Default::default(),
    }
}

#[test]
fn a_conflict_a_new_head_a_failed_check_and_a_gone_pr_are_listed() {
    let now = at("2026-12-06T12:00:00Z");
    let rollup = json!([
        {"__typename": "CheckRun", "name": "test", "status": "COMPLETED", "conclusion": "FAILURE",
         "completedAt": "2026-12-06T11:30:00Z", "detailsUrl": "https://x/c/1"},
        {"__typename": "CheckRun", "name": "lint", "status": "IN_PROGRESS", "conclusion": "",
         "startedAt": "2026-12-06T11:40:00Z"},
        {"__typename": "StatusContext", "context": "ext", "state": "ERROR",
         "startedAt": "2026-12-06T11:20:00Z", "targetUrl": "https://x/s/1"},
        {"__typename": "StatusContext", "context": "wait", "state": "PENDING",
         "startedAt": "2026-12-06T11:20:00Z"},
        {"__typename": "CheckRun", "name": "old", "status": "COMPLETED", "conclusion": "SUCCESS",
         "completedAt": "2026-12-06T09:00:00Z"},
    ]);
    let list = parse_list(
        &json!([
            pr(1, "a".repeat(40).as_str(), "CONFLICTING", rollup),
            pr(2, "c".repeat(40).as_str(), "MERGEABLE", json!([])),
        ])
        .to_string(),
    )
    .expect("list");
    let last = last_with(
        &[
            (1, &"b".repeat(40), "MERGEABLE"),
            (2, &"c".repeat(40), "MERGEABLE"),
            (3, &"d".repeat(40), "MERGEABLE"),
        ],
        at("2026-12-06T11:00:00Z"),
    );
    let (listed, next) = changes(&list, Some(&last), &HashMap::new(), now);
    let what: Vec<(u64, &str)> = listed.iter().map(|c| (c.pr, c.what.as_str())).collect();
    assert_eq!(
        what,
        vec![
            (3, "left the open list"),
            (1, "conflicts with main: merge main in"),
            (1, "new head aaaaaaaaaaaa"),
            (1, "CI test: failure"),
            (1, "CI ext: error"),
        ]
    );
    assert_eq!(next.prs[&1].mergeable, "CONFLICTING");
    // The next run does not list the conflict again.
    let (again, _) = changes(&list, Some(&next), &HashMap::new(), now + 60);
    assert!(again.is_empty(), "{again:?}");
    // The output has no control character of a title.
    let titles: HashMap<u64, String> = list.iter().map(|p| (p.number, p.title.clone())).collect();
    let text = render("o/r", "me", now, Some(&last), &listed, &titles);
    assert!(!text.contains('\u{1b}'), "{text}");
}

#[test]
fn the_first_run_reads_the_last_24_hours() {
    let now = at("2026-12-06T12:00:00Z");
    let lines = [
        json!({"e": "labeled", "a": "x", "t": "2026-12-05T11:00:00Z", "l": "old"}),
        json!({"e": "labeled", "a": "x", "t": "2026-12-05T13:00:00Z", "l": "new"}),
        json!({"e": "head_ref_force_pushed", "a": "x", "t": "2026-12-06T10:00:00Z", "c": "e".repeat(40)}),
        json!({"e": "cross-referenced", "a": "x", "t": "2026-12-06T10:00:00Z"}),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let mut timelines = HashMap::new();
    timelines.insert(7, parse_timeline(7, &text).expect("timeline"));
    let list = parse_list(&json!([pr(7, &"e".repeat(40), "CONFLICTING", json!([]))]).to_string())
        .expect("list");
    let (listed, _) = changes(&list, None, &timelines, now);
    let what: Vec<&str> = listed.iter().map(|c| c.what.as_str()).collect();
    assert_eq!(
        what,
        vec![
            "conflicts with main: merge main in",
            "force-push by x",
            "label +new by x"
        ]
    );
    let out = render("o/r", "me", now, None, &listed, &HashMap::new());
    assert!(
        out.contains("(first run: the last 24 hours, since 2026-12-05T12:00:00Z; read-only)"),
        "{out}"
    );
}

#[test]
fn options_of_mine_are_checked() {
    let parsed = parse(&s(&["--mine"])).expect("--mine");
    assert!(parsed.mine && parsed.author.is_none());
    let parsed = parse(&s(&["--author", "qsmits", "--home", "/tmp/a"])).expect("--author");
    assert!(parsed.mine);
    assert_eq!(parsed.author.as_deref(), Some("qsmits"));
    for bad in [
        &["--mine", "--post", "5"][..],
        &["--author", "x", "--rules", "r.toml"],
        &["--home", "/tmp/a"],
        &["--author", "no spaces"],
        &["--author", ""],
        &["--mine=yes"],
    ] {
        assert!(
            matches!(parse(&s(bad)), Err(CoorError::Usage(_))),
            "{bad:?}"
        );
    }
}

#[test]
fn mine_without_an_author_asks_gh_for_its_login() {
    let home = temp_home("login");
    let calls = Mutex::new(Vec::new());
    let gh = |args: &[String]| -> Result<String, CoorError> {
        calls.lock().expect("calls").push(args.join(" "));
        match args.join(" ").as_str() {
            "api user --jq .login" => Ok("qsmits\n".into()),
            j if j.starts_with("pr list") => Ok("[]".into()),
            other => Err(CoorError::Transport(format!("unexpected: {other}"))),
        }
    };
    let text = run_with("o/r", None, &home, &gh, at("2026-12-06T12:00:00Z")).expect("run");
    assert!(
        text.starts_with("coor digest --mine of o/r for qsmits at"),
        "{text}"
    );
    assert!(calls.lock().expect("calls")[1].contains("--author qsmits"));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_failed_read_or_a_broken_state_file_stores_nothing() {
    let home = temp_home("fail");
    let id = key("o/r", "me");
    let last = last_with(
        &[(9, &"f".repeat(40), "MERGEABLE")],
        at("2026-12-06T10:00:00Z"),
    );
    save(&home, &id, last.clone()).expect("save");
    // #9 left the list; its timeline cannot be read.
    let gh = |args: &[String]| -> Result<String, CoorError> {
        if args[0] == "pr" {
            return Ok("[]".into());
        }
        Err(CoorError::Transport("gh: HTTP 502".into()))
    };
    assert!(run_with("o/r", Some("me"), &home, &gh, at("2026-12-06T12:00:00Z")).is_err());
    assert_eq!(load(&home, &id).expect("load"), Some(last), "unchanged");
    // A state file that is not valid stops the command; it is not replaced.
    std::fs::write(state::path(&home), "{not json").expect("write");
    let ok = |_: &[String]| -> Result<String, CoorError> { Ok("[]".into()) };
    assert!(matches!(
        run_with("o/r", Some("me"), &home, &ok, 0),
        Err(CoorError::Config(_))
    ));
    assert_eq!(
        std::fs::read_to_string(state::path(&home)).expect("read"),
        "{not json"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn the_state_keeps_the_runs_of_other_repositories_and_authors() {
    let home = temp_home("keys");
    let one = last_with(&[(1, "a", "MERGEABLE")], 10);
    let two = last_with(&[(2, "b", "CONFLICTING")], 20);
    save(&home, &key("O/R", "Me"), one.clone()).expect("save one");
    save(&home, &key("o/other", "me"), two.clone()).expect("save two");
    assert_eq!(load(&home, &key("o/r", "me")).expect("load"), Some(one));
    assert_eq!(load(&home, &key("o/other", "ME")).expect("load"), Some(two));
    assert_eq!(load(&home, &key("o/r", "you")).expect("load"), None);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn an_unknown_merge_state_keeps_the_last_known_state() {
    let head = "a".repeat(40);
    let one = |m: &str| parse_list(&json!([pr(1, &head, m, json!([]))]).to_string()).expect("pr");
    let none = HashMap::new();
    let mut last = last_with(&[(1, &head, "CONFLICTING")], at("2026-12-06T10:00:00Z"));
    // CONFLICTING, UNKNOWN, MERGEABLE: the end of the conflict is listed.
    let (listed, next) = changes(&one("UNKNOWN"), Some(&last), &none, last.at + 3600);
    assert!(listed.is_empty(), "{listed:?}");
    assert_eq!(next.prs[&1].mergeable, "CONFLICTING");
    let (listed, _) = changes(&one("MERGEABLE"), Some(&next), &none, next.at + 3600);
    assert_eq!(listed[0].what, "no conflict with main now");
    // CONFLICTING, UNKNOWN, CONFLICTING: the conflict is not listed again.
    last.at = next.at;
    let (_, next) = changes(&one("UNKNOWN"), Some(&last), &none, last.at + 3600);
    let (listed, _) = changes(&one("CONFLICTING"), Some(&next), &none, next.at + 3600);
    assert!(listed.is_empty(), "{listed:?}");
}

#[test]
fn a_late_event_and_a_new_head_without_a_commit_line_are_listed() {
    let last_at = at("2026-12-06T11:00:00Z");
    let mut last = last_with(&[(1, &"b".repeat(40), "MERGEABLE")], last_at);
    let early = json!({"e": "labeled", "a": "x", "t": "2026-12-06T10:55:00Z", "l": "seen"});
    let late = json!({"e": "commented", "a": "x", "t": "2026-12-06T10:57:00Z", "u": "https://x/c"});
    // A pending review has no time and is not listed; it does not stop the run.
    let pending = json!({"e": "reviewed", "a": "x", "s": "PENDING", "t": ""});
    let events = parse_timeline(1, &format!("{early}\n{late}\n{pending}\n")).expect("timeline");
    last.seen.insert(events[0].key.clone());
    let mut timelines = HashMap::new();
    timelines.insert(1, events);
    let list = parse_list(&json!([pr(1, &"c".repeat(40), "MERGEABLE", json!([]))]).to_string())
        .expect("list");
    let (listed, _) = changes(&list, Some(&last), &timelines, last_at + 3600);
    let what: Vec<&str> = listed.iter().map(|c| c.what.as_str()).collect();
    // GitHub showed the comment only after the last run: the overlap finds it.
    assert_eq!(what, vec!["new head cccccccccccc", "comment by x"]);
}

#[test]
fn a_bad_timeline_answer_is_a_clean_error() {
    assert!(matches!(
        parse_timeline(1, "not json"),
        Err(CoorError::Protocol(_))
    ));
    assert!(matches!(
        parse_timeline(1, "{\"e\": \"labeled\", \"t\": \"yesterday\"}"),
        Err(CoorError::Protocol(_))
    ));
    assert!(matches!(parse_list("{"), Err(CoorError::Protocol(_))));
}
