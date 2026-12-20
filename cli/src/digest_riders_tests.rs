//! Tests of `coor digest --riders` with a fake GitHub CLI (NeoTech/agent-swarm#535): the options, the text readers, the set key, the parsers and one whole run that writes nothing.

use std::sync::Mutex;

use serde_json::{json, Value};

use super::*;
use crate::digest::{parse, run_with as digest};
use crate::digest_riders_github::{names_pr, parse_edits, parse_events};
use crate::digest_riders_text::{
    gate_line_green, has_gate_record, marker_head, run_ids, stacked_parents,
};
use crate::digest_rules::{self, RiderRules, CAMCRAFT_RULES};

const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";
const OTHER: &str = "4ebf175a35401abf12ab6e18f33db3a894ecf3af";
/// 2026-12-06T12:00:00Z
const NOW: i64 = 1_796_558_400;

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|w| w.to_string()).collect()
}

fn riders() -> RiderRules {
    digest_rules::camcraft()
        .expect("profile")
        .riders
        .expect("riders table")
}

#[test]
fn riders_takes_an_author_and_rules_and_no_option_that_writes() {
    let parsed =
        parse(&s(&["--riders", "--author", "qsmits", "--rules", "r.toml"])).expect("riders");
    assert!(parsed.riders && !parsed.mine);
    assert_eq!(parsed.author.as_deref(), Some("qsmits"));
    let mine = parse(&s(&["--author", "qsmits"])).expect("author");
    assert!(mine.mine && !mine.riders, "--author alone is still --mine");
    for bad in [
        &["--riders", "--post", "681"][..],
        &["--post", "681", "--riders"],
        &["--riders", "--mine"],
        &["--riders", "--home", "x"],
        &["--riders=yes"],
        &["--riders", "--riders"],
        &["--riders", "--author", "a b"],
    ] {
        assert!(
            matches!(parse(&s(bad)), Err(CoorError::Usage(_))),
            "{bad:?}"
        );
    }
    assert!(crate::digest::USAGE.contains("--riders"));
}

#[test]
fn the_set_key_is_stable_and_names_each_rider_with_its_head() {
    let a = (30, HEAD.to_string());
    let b = (34, OTHER.to_string());
    let key = set_key(&[a.clone(), b.clone()]).expect("key");
    // sha256 of "30:<HEAD>\n34:<OTHER>\n", the first 16 hex digits.
    assert_eq!(key, "riders-b79a300f7577bd51");
    assert_eq!(
        set_key(&[b.clone(), a.clone()]).as_deref(),
        Some(key.as_str())
    );
    assert_eq!(
        set_key(&[a.clone(), b.clone(), a.clone()]).as_deref(),
        Some(key.as_str())
    );
    assert_eq!(
        set_key(&[(30, HEAD.to_ascii_uppercase()), b.clone()]).as_deref(),
        Some(key.as_str())
    );
    assert!(crate::message::is_nonce(&key), "{key}");
    // A new head, a different PR or a different set gives a different key.
    assert_ne!(
        set_key(&[(30, OTHER.to_string()), b.clone()]),
        Some(key.clone())
    );
    assert_ne!(
        set_key(&[(31, HEAD.to_string()), b.clone()]),
        Some(key.clone())
    );
    assert_ne!(set_key(std::slice::from_ref(&a)), Some(key));
    // `3:<head>` and `30:<head>` are different lines.
    assert_ne!(
        set_key(&[(3, HEAD.to_string())]),
        set_key(&[(30, HEAD.to_string())])
    );
    assert_eq!(set_key(&[]), None);
}

#[test]
fn a_gate_line_is_green_only_with_the_command_a_result_and_no_red_word() {
    let rules = riders();
    let green = |line: &str| gate_line_green(line, HEAD, &rules);
    let cmd = "`cargo xtask gate quick --base origin/main`";
    assert!(green(&format!(
        "| {cmd} | 148 / 148 ok (19.3 min) | 0 failed, 0 stalled |"
    )));
    assert!(green(&format!(
        "- Quick gate: {cmd} on head {HEAD}: **green**"
    )));
    for red in [
        format!("{cmd}: 12 steps"),
        format!("{cmd}: 12 steps, 2 failed"),
        format!("{cmd}: failed"),
        format!("{cmd}: 43 of 43 planned steps ok, 0 failed. Exit 2: one step was not planned"),
        format!("{cmd}: 441 ok, 0 failed. Site tests: SKIPPED"),
        format!("{cmd} on head {OTHER}: 12 steps, 0 failed"),
        "all steps ok, 0 failed".to_string(),
        format!("Not run locally: {cmd}, ok"),
    ] {
        assert!(!green(&red), "{red}");
    }
    // The text names the head, or it is not a record of the head.
    let line = format!("{cmd}: 12 steps, 0 failed");
    assert!(!has_gate_record(&line, HEAD, &rules));
    assert!(has_gate_record(
        &format!("head {HEAD}\n\n{line}"),
        HEAD,
        &rules
    ));
    assert!(has_gate_record(
        &format!("old {OTHER}\n{cmd} on {HEAD}: 0 failed"),
        HEAD,
        &rules
    ));
    assert!(!has_gate_record(
        &format!("heads {HEAD} {OTHER}\n{line}"),
        HEAD,
        &rules
    ));
    assert!(!has_gate_record(
        &format!("head {HEAD}\n```\n{line}\n```"),
        HEAD,
        &rules
    ));
    let no_command = RiderRules {
        gate_command: None,
        ..rules
    };
    assert!(!has_gate_record(
        &format!("head {HEAD}\n{line}"),
        HEAD,
        &no_command
    ));
}

#[test]
fn markers_parents_and_run_links_are_read_strictly() {
    let audit = format!("\n<!-- review-audit: {HEAD} -->\ntable");
    assert_eq!(marker_head(&audit, "review-audit").as_deref(), Some(HEAD));
    assert_eq!(marker_head(&audit, "pr-reviewer"), None);
    assert_eq!(marker_head(&format!("text\n{audit}"), "review-audit"), None);
    assert_eq!(
        marker_head("<!-- review-audit: abc -->", "review-audit"),
        None
    );
    assert_eq!(
        stacked_parents(
            "Stacked on #12, and stacked on #7.\nstacked on #12",
            "stacked on #"
        ),
        [12, 7]
    );
    assert_eq!(
        stacked_parents("stacked on main", "stacked on #"),
        Vec::<u64>::new()
    );
    let text = "https://github.com/NeoTech/Camcraft/actions/runs/77/job/1 https://github.com/x/y/actions/runs/5";
    assert_eq!(run_ids(text, "NeoTech/Camcraft"), [77]);
    assert!(names_pr("the fix is #30.", 30) && !names_pr("see #300", 30));
}

#[test]
fn the_answers_of_github_are_parsed_or_refused() {
    let events = parse_events(
        "{\"e\":\"unlabeled\",\"l\":\"held-for-merge\",\"a\":\"mkinney\",\"t\":\"2026-12-02T00:00:00Z\"}\n{\"e\":\"labeled\",\"l\":\"held-for-merge\",\"a\":\"NeoTech\",\"t\":\"2026-12-01T00:00:00Z\"}\n",
    )
    .expect("events");
    assert_eq!(events.len(), 2);
    assert!(
        events[0].added && events[0].actor == "NeoTech",
        "in time order"
    );
    assert_eq!(parse_events("").expect("no event"), Vec::new());
    for bad in [
        "x",
        "{\"e\":\"closed\",\"t\":\"2026-12-01T00:00:00Z\"}",
        "{\"e\":\"labeled\",\"l\":\"a\"}",
    ] {
        assert!(
            matches!(parse_events(bad), Err(CoorError::Protocol(_))),
            "{bad}"
        );
    }
    let edits = parse_edits(
        "{\"u\":\"body\",\"a\":\"mkinney\",\"e\":\"mkinney\"}\n{\"u\":\"u/1\",\"a\":\"mkinney\",\"e\":\"\"}\n{\"u\":\"u/2\",\"a\":\"mkinney\",\"e\":\"NeoTech\"}\n",
    )
    .expect("edits");
    assert!(
        !edits.body_by_other && edits.clean("u/1") && !edits.clean("u/2") && !edits.clean("u/3")
    );
    let other = parse_edits("{\"u\":\"body\",\"a\":\"mkinney\",\"e\":\"NeoTech\"}").expect("edits");
    assert!(other.body_by_other);
    // Without the line of the PR body the answer is not whole.
    assert!(parse_edits("{\"u\":\"u/1\",\"a\":\"a\",\"e\":\"\"}").is_err());
    assert!(parse_edits("").is_err());
}

fn pr_json(number: u64, base: &str, extra: &str) -> Value {
    json!({
        "number": number, "title": format!("fix: pr {number}"), "author": {"login": "mkinney"},
        "isDraft": false, "headRefOid": HEAD, "mergeable": "MERGEABLE", "labels": [],
        "createdAt": "2026-12-01T00:00:00Z", "state": "OPEN", "baseRefName": base,
        "body": format!("Agent: w1 · mkinney\n`cargo xtask gate quick --base origin/main` on head {HEAD}: 9 steps, 0 failed\n{extra}"),
        "files": [{"path": "docs/a.md"}], "statusCheckRollup": [], "closingIssuesReferences": [],
    })
}

/// A fake GitHub with six PRs of `mkinney`: #30 and #34 (stacked on the
/// merged #5) are riders, #31 is a draft, #32 has no review, the comments of
/// #33 cannot be read, #35 has a side branch as its base.
fn fake<'a>(
    calls: &'a Mutex<Vec<String>>,
    rules: Option<String>,
) -> impl Fn(&[String]) -> Result<String, CoorError> + Sync + 'a {
    move |args: &[String]| {
        let joined = args.join(" ");
        calls.lock().expect("calls").push(joined.clone());
        let fail = |text: &str| Err(CoorError::Transport(text.into()));
        let number =
            |n: u64| joined.contains(&format!("/{n}/")) || joined.contains(&format!("number={n} "));
        let mut draft = pr_json(31, "main", "");
        draft["isDraft"] = json!(true);
        let list = Value::Array(vec![
            pr_json(35, "side/x", ""),
            pr_json(34, "main", "stacked on #5"),
            pr_json(33, "main", ""),
            pr_json(32, "main", ""),
            draft,
            pr_json(30, "main", ""),
        ]);
        Ok(match joined.as_str() {
            j if j.contains("contents/.coor/digest.toml") => match &rules {
                Some(text) => text.clone(),
                None => return fail("gh: Not Found (HTTP 404)"),
            },
            "api user --jq .login" => "mkinney\n".into(),
            j if j.starts_with("pr list") && j.contains("--author mkinney") => list.to_string(),
            j if j.contains("/collaborators") => "mkinney\nNeoTech\n".into(),
            j if j.starts_with("issue list") => "[]".into(),
            j if j.starts_with("pr diff") => "+ok\n".into(),
            j if j.starts_with("pr view 5 ") => "MERGED\n".into(),
            j if j.contains("issues/33/comments") => return fail("HTTP 502"),
            j if j.contains("/reviews") && !number(32) => {
                let n = [30, 31, 33, 34, 35].into_iter().find(|n| number(*n)).unwrap_or(0);
                json!({"a": "mkinney", "b": format!("<!-- pr-reviewer: {HEAD} -->\nAgent: r1 · mkinney\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT"), "u": format!("https://x/r/{n}"), "s": "COMMENTED", "t": "2026-12-02T00:00:00Z"}).to_string()
            }
            j if j.contains("api graphql") => {
                let n = (30..=35).find(|n| number(*n)).unwrap_or(0);
                format!("{{\"u\":\"body\",\"a\":\"mkinney\",\"e\":\"\"}}\n{{\"u\":\"https://x/r/{n}\",\"a\":\"mkinney\",\"e\":\"\"}}\n")
            }
            j if j.contains("/events") => "{\"e\":\"labeled\",\"l\":\"clean-head\",\"a\":\"mkinney\",\"t\":\"2026-12-02T00:00:00Z\"}\n".into(),
            j if j.contains("/comments") || j.contains("/reviews") => String::new(),
            other => return fail(&format!("unexpected call: {other}")),
        })
    }
}

#[test]
fn a_run_lists_each_pr_of_the_author_and_writes_nothing() {
    let calls = Mutex::new(Vec::new());
    let gh = fake(&calls, None);
    let text = digest(&s(&["--riders"]), &gh, NOW).expect("riders");
    let key = set_key(&[(30, HEAD.to_string()), (34, HEAD.to_string())]).expect("key");
    let want = format!(
        "coor digest --riders of NeoTech/Camcraft for mkinney at 2026-12-06T12:00:00Z (rules: built-in Camcraft profile; read-only)\n\
         Not the merge check: the merger reads each condition again. Read: merge loop conditions 1 to 5, the \"do not ride\" list and the stacked rule, on each exact head. Not read: condition 6.\n\
         RIDER 30 {HEAD}\n\
         #31 c0bc61782fc9 1 draft\n\
         #32 c0bc61782fc9 2 reviews 0/1 at head\n\
         #33 c0bc61782fc9 2 reviews and comments not read\n\
         RIDER 34 {HEAD}\n\
         #35 c0bc61782fc9 ride base side/x is not main\n\
         riders: 2 · set {key}\n"
    );
    assert_eq!(text, want);
    let log = calls.lock().expect("calls");
    let writes = [
        "-X",
        "--method",
        "mutation",
        " -f body=",
        "pr edit",
        "pr comment",
        "pr merge",
    ];
    for call in log.iter() {
        assert!(
            !writes.iter().any(|w| call.contains(w)),
            "read-only: {call}"
        );
    }
    assert!(
        log.iter().any(|c| c.contains("issues/30/events")),
        "the label events are read"
    );
    assert!(
        log.iter()
            .any(|c| c.contains("--search main is red in:title")),
        "{log:?}"
    );
}

#[test]
fn an_author_with_no_rider_gets_no_set_key_and_a_failed_list_is_an_error() {
    let calls = Mutex::new(Vec::new());
    let base = fake(&calls, None);
    let none = |args: &[String]| -> Result<String, CoorError> {
        if args.join(" ").starts_with("pr list") {
            assert!(args.join(" ").contains("--author qsmits"));
            return Ok("[]".into());
        }
        base(args)
    };
    let text = digest(&s(&["--riders", "--author", "qsmits"]), &none, NOW).expect("riders");
    assert!(
        text.ends_with("condition 6.\nriders: 0 · no set key\n"),
        "{text}"
    );
    assert!(text.contains(" for qsmits at "), "{text}");
    let down = |args: &[String]| -> Result<String, CoorError> {
        if args.join(" ").starts_with("pr list") {
            return Err(CoorError::Transport("HTTP 502".into()));
        }
        base(args)
    };
    assert!(matches!(
        digest(&s(&["--riders"]), &down, NOW),
        Err(CoorError::Transport(_))
    ));
    // Rules without the [riders] table cannot answer.
    let cut = CAMCRAFT_RULES
        .split("[riders]")
        .next()
        .expect("text")
        .to_string();
    let old = fake(&calls, Some(cut));
    assert!(matches!(
        digest(&s(&["--riders"]), &old, NOW),
        Err(CoorError::Config(_))
    ));
}

#[test]
fn the_fix_of_a_red_main_and_an_unread_parent_do_not_ride() {
    let calls = Mutex::new(Vec::new());
    let base = fake(&calls, None);
    let red = |args: &[String]| -> Result<String, CoorError> {
        let joined = args.join(" ");
        if joined.starts_with("issue list") && joined.contains("--search") {
            return Ok(json!([{"number": 9, "title": "Main is red: run 5"}, {"number": 8, "title": "other"}]).to_string());
        }
        if joined.contains("issues/9/comments") {
            return Ok("the fix is #30\n".into());
        }
        if joined.starts_with("pr view 5 ") {
            return Err(CoorError::Transport("HTTP 502".into()));
        }
        base(args)
    };
    let text = digest(&s(&["--riders"]), &red, NOW).expect("riders");
    assert!(
        text.contains(
            "note: an open issue says that the base is red (#9): condition 6 is not read here\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("#30 c0bc61782fc9 ride fix of a red main (#9)\n"),
        "{text}"
    );
    assert!(
        text.contains("#34 c0bc61782fc9 ride stacked on #5 (not read)\n"),
        "{text}"
    );
    assert!(text.ends_with("riders: 0 · no set key\n"), "{text}");
}
