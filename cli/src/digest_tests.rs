//! Tests of `coor digest` with a fake GitHub CLI: options, rules source, the GitHub reads, the prefilled line, the output and `--post` (NeoTech/agent-swarm#351).

use std::sync::Mutex;

use serde_json::{json, Value};

use super::*;
use crate::digest_eval::Ci;
use crate::digest_github::{ci_state, parse_notes, parse_prs};
use crate::digest_render::{maintainer_line, post_body};

const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";
const OTHER: &str = "4ebf175a35401abf12ab6e18f33db3a894ecf3af";
/// 2026-12-06T12:00:00Z
const NOW: i64 = 1_796_558_400;

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|w| w.to_string()).collect()
}

fn pr_json(number: u64, head: &str, labels: &[&str], files: &[&str], created: &str) -> Value {
    json!({
        "number": number, "title": format!("fix: pr {number}\u{1b}[2J"), "author": {"login": "mkinney"},
        "isDraft": false, "headRefOid": head, "mergeable": "MERGEABLE",
        "labels": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>(),
        "createdAt": created, "body": "Agent: w1 · mkinney",
        "files": files.iter().map(|f| json!({"path": f})).collect::<Vec<_>>(),
        "statusCheckRollup": [], "closingIssuesReferences": [],
    })
}

fn review_line(sha: &str, agent: &str) -> String {
    json!({"a": "mkinney", "b": format!("<!-- pr-reviewer: {sha} -->\nAgent: {agent} · mkinney\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT"), "u": format!("https://x/r/{agent}"), "s": "COMMENTED"}).to_string()
}

/// A fake GitHub: four PRs. #10 is plain (no wait), #11 is a reviewed
/// safety PR, #12 is a P1 with one review, #13 has his word for its head,
/// #14 is a draft.
fn fake<'a>(
    calls: &'a Mutex<Vec<Vec<String>>>,
    repo_rules: Option<&str>,
) -> impl Fn(&[String]) -> Result<String, CoorError> + Sync + 'a {
    let repo_rules = repo_rules.map(str::to_string);
    move |args: &[String]| {
        if let Ok(mut log) = calls.lock() {
            log.push(args.to_vec());
        }
        let joined = args.join(" ");
        let mut draft = pr_json(14, HEAD, &["P1"], &[], "2026-12-05T00:00:00Z");
        draft["isDraft"] = json!(true);
        let list = Value::Array(vec![
            pr_json(10, OTHER, &[], &["docs/a.md"], "2026-12-01T00:00:00Z"),
            pr_json(
                11,
                HEAD,
                &["P3"],
                &["crates/sim/src/a.rs"],
                "2026-12-02T00:00:00Z",
            ),
            pr_json(
                12,
                OTHER,
                &["P1"],
                &["crates/ui/a.rs"],
                "2026-12-03T00:00:00Z",
            ),
            pr_json(13, HEAD, &[], &["crates/post/a.rs"], "2026-12-04T00:00:00Z"),
            draft,
        ]);
        let answer = match joined.as_str() {
            j if j.contains("contents/.coor/digest.toml") => match &repo_rules {
                Some(text) => text.clone(),
                None => return Err(CoorError::Transport("gh: Not Found (HTTP 404)".into())),
            },
            j if j.starts_with("pr list") => list.to_string(),
            j if j.contains("/collaborators") => "mkinney\nNeoTech\n".into(),
            j if j.starts_with("issue list") => "[]".into(),
            j if j.starts_with("pr diff") => "+ok\n".into(),
            j if j.contains("issues/11/comments") || j.contains("pulls/12/reviews") => review_line(
                if j.contains("/11/") { HEAD } else { OTHER },
                "h1-grok",
            ),
            j if j.contains("issues/13/comments") => json!({"a": "NeoTech", "b": format!("Maintainer: #13 · {HEAD} · merge · \"yes\" · 2026-12-06"), "u": "u"}).to_string(),
            j if j.contains("/comments") || j.contains("/reviews") => String::new(),
            "api user --jq .login" => "mkinney\n".into(),
            other => return Err(CoorError::Transport(format!("unexpected call: {other}"))),
        };
        Ok(answer)
    }
}

#[test]
fn options_are_checked() {
    let parsed = parse(&[]).expect("no options");
    assert_eq!((parsed.repo.as_str(), parsed.post), (DEFAULT_REPO, None));
    let parsed = parse(&s(&["--repo", "a/b", "--post", "#681"])).expect("options");
    assert_eq!((parsed.repo.as_str(), parsed.post), ("a/b", Some(681)));
    for bad in [
        &["word"][..],
        &["--post", "x"],
        &["--post", "0"],
        &["--repo", "nope"],
        &["--x"],
        &["--repo", "a/b", "--repo", "a/c"],
    ] {
        assert!(
            matches!(parse(&s(bad)), Err(CoorError::Usage(_))),
            "{bad:?}"
        );
    }
}

#[test]
fn the_prefilled_line_has_the_pr_the_full_head_and_the_utc_date() {
    assert_eq!(
        maintainer_line(5831, HEAD, NOW),
        format!("Maintainer: #5831 · {HEAD} · <decision> · \"<his words>\" · 2026-12-06")
    );
}

#[test]
fn the_digest_lists_each_waiting_pr_with_its_line() {
    let calls = Mutex::new(Vec::new());
    let gh = fake(&calls, None);
    let text = run_with(&[], &gh, NOW).expect("digest");
    assert!(text.contains("rules: built-in Camcraft profile"), "{text}");
    assert!(
        text.contains("2 open PRs wait for the maintainer's word; 1 marked REVIEWED"),
        "{text}"
    );
    assert!(
        text.contains("1 more PRs have a Maintainer: line with a merge decision"),
        "{text}"
    );
    let ready = text.find("REVIEWED #11 P3 mkinney").expect("reviewed #11");
    let wait = text.find("wait     #12 P1").expect("waiting #12");
    assert!(ready < wait, "{text}");
    assert!(
        text.contains(&format!(
            "head {HEAD} · reviews 1/1 at head: h1-grok https://x/r/h1-grok"
        )),
        "{text}"
    );
    assert!(text.contains(&format!(
        "      Maintainer: #11 · {HEAD} · <decision> · \"<his words>\" · 2026-12-06"
    )));
    assert!(text.contains("not reviewed: reviews 1/2"), "{text}");
    assert!(
        !text.contains("#10 ") && !text.contains("#14 ") && !text.contains('\u{1b}'),
        "{text}"
    );
    let log = calls.lock().expect("calls");
    let mut diffs: Vec<&str> = log
        .iter()
        .filter(|c| c.len() > 2 && c[0] == "pr" && c[1] == "diff")
        .map(|c| c[2].as_str())
        .collect();
    // The diffs are read in threads: their order changes from run to run.
    diffs.sort_unstable();
    assert_eq!(diffs, vec!["10", "12"], "a path hit reads no diff");
    assert!(
        log.iter().all(|c| !c.contains(&"-X".to_string())),
        "read-only: {log:?}"
    );
}

#[test]
fn a_rules_file_of_the_repository_replaces_the_profile() {
    let calls = Mutex::new(Vec::new());
    let own = digest_rules::CAMCRAFT_RULES
        .replace("\"crates/sim/\",", "")
        .replace("\"P1\", ", "");
    let own = own.replace("p1 = \"P1\"", "p1 = \"P2\"");
    let gh = fake(&calls, Some(&own));
    let text = run_with(&[], &gh, NOW).expect("digest");
    assert!(
        text.contains("rules: .coor/digest.toml of the repository"),
        "{text}"
    );
    assert!(!text.contains("#11 "), "{text}");
    assert!(
        text.contains("note: the rules drop the built-in safety path crates/sim/\n"),
        "{text}"
    );
    let broken = fake(&calls, Some("version = 9"));
    assert!(matches!(
        run_with(&[], &broken, NOW),
        Err(CoorError::Config(_))
    ));
}

#[test]
fn post_edits_its_own_comment_or_adds_one() {
    let calls = Mutex::new(Vec::new());
    let base = fake(&calls, None);
    let existing = |args: &[String]| -> Result<String, CoorError> {
        if args.contains(&"-X".to_string()) {
            calls.lock().expect("calls").push(args.to_vec());
        }
        let joined = args.join(" ");
        if joined.contains("issues/681/comments --jq") {
            return Ok("77\n".into());
        }
        if args.contains(&"-X".to_string()) {
            return Ok("https://github.com/o/r/issues/681#issuecomment-77\n".into());
        }
        base(args)
    };
    let text = run_with(&s(&["--post", "681"]), &existing, NOW).expect("post");
    assert!(
        text.ends_with("posted: https://github.com/o/r/issues/681#issuecomment-77\n"),
        "{text}"
    );
    let log = calls.lock().expect("calls").clone();
    let write = log
        .iter()
        .find(|c| c.contains(&"-X".to_string()))
        .expect("one write");
    assert_eq!(
        write[2..4],
        s(&["PATCH", "repos/NeoTech/Camcraft/issues/comments/77"])
    );
    assert!(write[5].starts_with(&format!("body={POST_MARKER}\n```text\n")));
    assert_eq!(
        log.iter().filter(|c| c.contains(&"-X".to_string())).count(),
        1
    );
}

#[test]
fn post_adds_a_comment_when_none_is_there() {
    let calls = Mutex::new(Vec::new());
    let base = fake(&calls, None);
    let fresh = |args: &[String]| -> Result<String, CoorError> {
        if args.contains(&"-X".to_string()) {
            calls.lock().expect("calls").push(args.to_vec());
        }
        if args.join(" ").contains("issues/681/comments --jq") {
            return Ok(String::new());
        }
        if args.contains(&"-X".to_string()) {
            return Ok("https://x/c/1\n".into());
        }
        base(args)
    };
    run_with(&s(&["--post", "681"]), &fresh, NOW).expect("post");
    let log = calls.lock().expect("calls").clone();
    let write = log
        .iter()
        .find(|c| c.contains(&"-X".to_string()))
        .expect("one write");
    assert_eq!(
        write[2..4],
        s(&["POST", "repos/NeoTech/Camcraft/issues/681/comments"])
    );
}

#[test]
fn the_post_fence_is_longer_than_each_backtick_run() {
    let body = post_body("a ```` b\n");
    assert!(body.starts_with(&format!("{POST_MARKER}\n`````text\n")));
    assert!(body.ends_with("\n`````\n"));
}

#[test]
fn ci_states_are_read_from_the_rollup() {
    let ci = |rollup: Value| ci_state(&rollup);
    assert_eq!(ci(json!([])), Ci::Unknown);
    assert_eq!(
        ci(json!([{"status": "COMPLETED", "conclusion": "SUCCESS"}])),
        Ci::Pass
    );
    assert_eq!(
        ci(json!([{"status": "IN_PROGRESS", "conclusion": ""}])),
        Ci::Pending
    );
    assert_eq!(
        ci(json!([{"state": "PENDING"}, {"state": "ERROR"}])),
        Ci::Fail
    );
}

#[test]
fn a_bad_answer_of_github_is_a_clean_error() {
    assert!(matches!(parse_prs("{", "o/r"), Err(CoorError::Protocol(_))));
    assert!(matches!(
        parse_prs("[{\"title\": 1}]", "o/r"),
        Err(CoorError::Protocol(_))
    ));
    assert!(matches!(
        parse_notes("not json"),
        Err(CoorError::Protocol(_))
    ));
}

#[test]
fn closed_or_unread_linked_issues_and_an_unread_file_list_wait() {
    let many: Vec<String> = (0..100).map(|i| format!("docs/f{i}.md")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let day = "2026-12-01T00:00:00Z";
    let mut closed = pr_json(15, HEAD, &[], &["docs/a.md"], day);
    closed["body"] = json!("Fixes NeoTech/Camcraft#900\nAgent: w1 · mkinney");
    let mut unread = pr_json(17, HEAD, &[], &["docs/a.md"], day);
    unread["closingIssuesReferences"] = json!([
        {"number": 901, "repository": {"name": "Camcraft", "owner": {"login": "NeoTech"}}},
        {"number": 5, "repository": {"name": "other", "owner": {"login": "x"}}},
    ]);
    let list = Value::Array(vec![closed, pr_json(16, HEAD, &[], &many, day), unread]).to_string();
    let calls = Mutex::new(Vec::new());
    let gh = |args: &[String]| -> Result<String, CoorError> {
        calls.lock().expect("calls").push(args.join(" "));
        let fail = |text: &str| Err(CoorError::Transport(text.into()));
        Ok(match args.join(" ").as_str() {
            j if j.contains("digest.toml") => return fail("HTTP 404"),
            j if j.starts_with("pr list") => list.clone(),
            j if j.contains("/collaborators") => "mkinney\n".into(),
            j if j.starts_with("issue list") => "[]".into(),
            j if j.starts_with("issue view 900 ") => {
                json!({"labels": [{"name": "P1"}]}).to_string()
            }
            j if j.starts_with("issue view") => return fail("HTTP 500"),
            j if j.ends_with("--name-only") => return fail("diff too large"),
            j if j.starts_with("pr diff") => "+ok\n".into(),
            _ => String::new(),
        })
    };
    let text = run_with(&[], &gh, NOW).expect("digest");
    assert!(
        text.contains("#15 P1 mkinney · fix: pr 15 [2J · waits: P1\n"),
        "{text}"
    );
    assert!(
        text.contains("#16 P- mkinney · fix: pr 16 [2J · waits: safety (diff not read)\n"),
        "{text}"
    );
    assert!(
        text.contains("#17 P1 mkinney · fix: pr 17 [2J · waits: P1\n"),
        "{text}"
    );
    assert!(
        text.contains("note: issue #901 could not be read; it counts as P1"),
        "{text}"
    );
    let log = calls.lock().expect("calls");
    assert!(
        !log.iter().any(|c| c.starts_with("issue view 5 ")),
        "{log:?}"
    );
}
