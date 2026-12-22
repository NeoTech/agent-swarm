//! Tests of `coor digest --riders` with a fake GitHub CLI (NeoTech/agent-swarm#535): the options, the text readers, the set key, the parsers and one whole run that writes nothing.

use std::sync::Mutex;

use serde_json::{json, Value};

use super::*;
use crate::digest::{parse, run_with as digest};
use crate::digest_riders_github::{parse_edits, parse_events, parse_files, parse_run};
use crate::digest_rules::CAMCRAFT_RULES;

pub(super) const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";
const OTHER: &str = "4ebf175a35401abf12ab6e18f33db3a894ecf3af";
/// 2026-12-06T12:00:00Z
pub(super) const NOW: i64 = 1_796_558_400;

pub(super) fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|w| w.to_string()).collect()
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
        &["--riders", "--help-wanted"],
        &["--riders", "--take"],
        &["--riders", "--agent", "w1"],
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

pub(super) fn pr_json(number: u64, base: &str, extra: &str) -> Value {
    json!({
        "number": number, "title": format!("fix: pr {number}"), "author": {"login": "mkinney"},
        "isDraft": false, "headRefOid": HEAD, "mergeable": "MERGEABLE", "labels": [],
        "createdAt": "2026-12-01T00:00:00Z", "state": "OPEN", "baseRefName": base,
        "body": format!("Agent: w1 · mkinney\n`cargo xtask gate quick --base origin/main` on head {HEAD}: 9 steps ok, 0 failed\n{extra}"),
        "files": [{"path": "docs/a.md"}], "statusCheckRollup": [], "closingIssuesReferences": [],
    })
}

/// A fake GitHub with six PRs of `mkinney`: #30 and #34 (stacked on the
/// merged #5) are riders, #31 is a draft, #32 has no review, the comments of
/// #33 cannot be read, #35 has a side branch as its base.
pub(super) fn fake<'a>(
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
            pr_json(34, "main", "Stacked on top of PR #5."),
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
            j if j.contains("/files") => "{\"f\":\"docs/a.md\",\"p\":\"\"}\n".into(),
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
            .any(|c| c.starts_with("api --paginate repos/NeoTech/Camcraft/pulls/30/files")),
        "the file list is read with the old paths: {log:?}"
    );
    assert!(
        log.iter()
            .any(|c| c.contains("--search main is red in:title")),
        "{log:?}"
    );
}

#[test]
fn the_old_path_of_a_renamed_file_is_checked_and_a_list_that_is_not_whole_fails() {
    let listed = s(&["docs/a.md"]);
    let moved = "{\"f\":\"docs/a.md\",\"p\":\"\"}\n{\"f\":\"docs/moved.rs\",\"p\":\"crates/motion/src/a.rs\"}\n";
    assert_eq!(
        parse_files(moved, &listed),
        Some(s(&["docs/a.md", "docs/moved.rs", "crates/motion/src/a.rs"]))
    );
    // Not whole: a path of the PR list is missing, a bad line, a file with
    // no path, and a list of the length at which GitHub cuts it.
    let cut = "{\"f\":\"docs/b.md\",\"p\":\"\"}\n";
    let long = "{\"f\":\"docs/a.md\",\"p\":\"\"}\n".repeat(3000);
    for bad in [cut, "", "x\n", "{\"f\":\"\",\"p\":\"docs/a.md\"}\n", &long] {
        assert_eq!(parse_files(bad, &listed), None, "{}", bad.len());
    }
    let calls = Mutex::new(Vec::new());
    let base = fake(&calls, None);
    let run = |files: Result<&'static str, ()>| {
        let gh = |args: &[String]| -> Result<String, CoorError> {
            if args.join(" ").contains("pulls/30/files") {
                return files
                    .map(str::to_string)
                    .map_err(|()| CoorError::Transport("HTTP 502".into()));
            }
            base(args)
        };
        digest(&s(&["--riders"]), &gh, NOW).expect("riders")
    };
    // A file that was moved out of a path under the safety floor.
    let text = run(Ok(moved));
    assert!(
        text.contains("#30 c0bc61782fc9 5 safety floor: no review audit at head\n"),
        "{text}"
    );
    for files in [Err(()), Ok(cut)] {
        let text = run(files);
        assert!(
            text.contains("#30 c0bc61782fc9 5 file list not read\n"),
            "{text}"
        );
        assert!(text.contains(&format!("RIDER 34 {HEAD}\n")), "{text}");
    }
}

#[test]
fn a_workflow_run_is_read_with_its_branch_and_its_event() {
    let run = parse_run(
        "{\"p\":\".github/workflows/pr-test.yml\",\"t\":\"pr-test #30 x\",\"s\":\"completed\",\"c\":\"success\",\"b\":\"main\",\"e\":\"workflow_dispatch\"}\n",
    )
    .expect("run");
    assert_eq!(
        (run.branch.as_str(), run.event.as_str()),
        ("main", "workflow_dispatch")
    );
    // An answer without the two fields gives a run that is not green.
    let old =
        parse_run("{\"p\":\"a\",\"t\":\"b\",\"s\":\"completed\",\"c\":\"success\"}").expect("run");
    assert_eq!((old.branch.as_str(), old.event.as_str()), ("", ""));
    assert_eq!(parse_run("x"), None);
    assert_eq!(parse_run("[]"), None);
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

/// A cut list of red-main issues can hide the issue that a PR fixes.
#[test]
fn a_cut_list_of_red_main_issues_is_an_error() {
    let calls = Mutex::new(Vec::new());
    let base = fake(&calls, None);
    let many = |args: &[String]| -> Result<String, CoorError> {
        let joined = args.join(" ");
        if joined.starts_with("issue list") && joined.contains("--search") {
            let at = args.iter().position(|a| a == "--limit").expect("a limit");
            let limit: usize = args[at + 1].parse().expect("a number");
            let issue = |n: usize| json!({"number": 900 + n, "title": "other"});
            let list: Vec<_> = (0..150).map(issue).take(limit).collect();
            return Ok(json!(list).to_string());
        }
        base(args)
    };
    let err = digest(&s(&["--riders"]), &many, NOW).expect_err("a cut list");
    assert!(err.to_string().contains("the list can be cut"), "{err}");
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
