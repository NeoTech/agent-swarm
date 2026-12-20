//! Tests of `coor digest --riders` with a fake GitHub CLI (NeoTech/agent-swarm#535): a read that fails or a fact that changed after the PR list does not make a rider (a linked issue, a workflow run, a hold label) and an example in an indented code block is not a quick gate record.

use std::sync::Mutex;

use serde_json::{json, Value};

use super::tests::{fake, pr_json, s, HEAD, NOW};
use crate::digest::run_with as digest;
use crate::error::CoorError;

type Answer = Option<Result<String, CoorError>>;

/// The riders text for one PR #30 with this body (after the `Agent:` line)
/// and these extra PR fields. `answer` can replace the answer of the fake
/// GitHub for a call.
fn run(body: &str, extra: Value, answer: impl Fn(&str) -> Answer + Sync) -> String {
    let calls = Mutex::new(Vec::new());
    let base = fake(&calls, None);
    let mut pr = pr_json(30, "main", "");
    pr["body"] = json!(format!("Agent: w1 · mkinney\n{body}"));
    if let (Some(pr), Some(extra)) = (pr.as_object_mut(), extra.as_object()) {
        pr.extend(extra.clone());
    }
    let list = Value::Array(vec![pr]).to_string();
    let gh = |args: &[String]| -> Result<String, CoorError> {
        let joined = args.join(" ");
        if joined.starts_with("pr list") {
            return Ok(list.clone());
        }
        answer(&joined).unwrap_or_else(|| base(args))
    };
    digest(&s(&["--riders"]), &gh, NOW).expect("riders")
}

fn gate(head: &str) -> String {
    format!("`cargo xtask gate quick --base origin/main` on head {head}: 9 steps ok, 0 failed")
}

fn down() -> Answer {
    Some(Err(CoorError::Transport("HTTP 502".into())))
}

#[test]
fn an_unread_linked_issue_does_not_replace_the_audit_of_a_safety_pr() {
    let extra = json!({
        "closingIssuesReferences": [{"number": 77}],
        "files": [{"path": "docs/a.md"}, {"path": "crates/geometry/src/x.rs"}],
    });
    let review = |agent: &str, url: &str| {
        json!({"a": "mkinney", "b": format!("<!-- pr-reviewer: {HEAD} -->\nAgent: {agent} · mkinney\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT"), "u": url, "s": "COMMENTED", "t": "2026-12-02T00:00:00Z"}).to_string()
    };
    let issue = |view: fn() -> Answer| {
        move |joined: &str| -> Answer {
            if joined.starts_with("issue view 77 ") {
                return view();
            }
            if joined.contains("pulls/30/files") {
                let files = "{\"f\":\"docs/a.md\",\"p\":\"\"}\n{\"f\":\"crates/geometry/src/x.rs\",\"p\":\"\"}\n";
                return Some(Ok(files.into()));
            }
            if joined.contains("pulls/30/reviews") {
                return Some(Ok(format!(
                    "{}\n{}\n",
                    review("r1", "https://x/r/1"),
                    review("r2", "https://x/r/2")
                )));
            }
            if joined.contains("api graphql") {
                return Some(Ok("{\"u\":\"body\",\"a\":\"mkinney\",\"e\":\"\"}\n{\"u\":\"https://x/r/1\",\"a\":\"mkinney\",\"e\":\"\"}\n{\"u\":\"https://x/r/2\",\"a\":\"mkinney\",\"e\":\"\"}\n".into()));
            }
            None
        }
    };
    // P1 read on the linked issue: two reviews replace the audit.
    let p1 = || Some(Ok("{\"labels\":[{\"name\":\"P1\"}]}".to_string()));
    let text = run(&gate(HEAD), extra.clone(), issue(p1));
    assert!(text.contains(&format!("RIDER 30 {HEAD}\n")), "{text}");
    // The issue cannot be read: it counts as P1 (two reviews), but the
    // safety floor still asks for an audit.
    let text = run(&gate(HEAD), extra, issue(down));
    assert!(
        text.contains("note: issue #77 could not be read; it counts as P1\n"),
        "{text}"
    );
    assert!(
        text.contains("#30 c0bc61782fc9 5 safety floor: no review audit at head\n"),
        "{text}"
    );
}

#[test]
fn a_named_workflow_run_that_is_not_read_fails_condition_4() {
    let body = format!(
        "{}\nRun: https://github.com/NeoTech/Camcraft/actions/runs/123",
        gate(HEAD)
    );
    let runs = |answer: fn() -> Answer| {
        move |joined: &str| -> Answer { joined.contains("actions/runs/123").then(answer).flatten() }
    };
    let green = || {
        let run = json!({"p": ".github/workflows/pr-test.yml", "t": format!("pr-test #30 {HEAD}"), "s": "completed", "c": "success", "b": "main", "e": "workflow_dispatch"});
        Some(Ok(run.to_string()))
    };
    let text = run(&body, json!({}), runs(green));
    assert!(text.contains(&format!("RIDER 30 {HEAD}\n")), "{text}");
    let text = run(&body, json!({}), runs(down));
    assert!(
        text.contains("#30 c0bc61782fc9 4 a workflow run that a record names was not read\n"),
        "{text}"
    );
}

#[test]
fn a_hold_label_added_after_the_pr_list_holds() {
    let events = |lines: &'static str| {
        move |joined: &str| -> Answer {
            joined
                .contains("issues/30/events")
                .then(|| Ok(lines.to_string()))
        }
    };
    let added = "{\"e\":\"labeled\",\"l\":\"needs-maintainer\",\"a\":\"mkinney\",\"t\":\"2026-12-06T11:00:00Z\"}\n";
    let text = run(&gate(HEAD), json!({}), events(added));
    assert!(
        text.contains("#30 c0bc61782fc9 3 label needs-maintainer (added after the PR list)\n"),
        "{text}"
    );
    let block = "{\"e\":\"labeled\",\"l\":\"needs-rework\",\"a\":\"mkinney\",\"t\":\"2026-12-06T11:00:00Z\"}\n";
    let text = run(&gate(HEAD), json!({}), events(block));
    assert!(
        text.contains("#30 c0bc61782fc9 3 label needs-rework (added after the PR list)\n"),
        "{text}"
    );
    // A label that was set and removed again by the author is not a hold.
    let gone = "{\"e\":\"labeled\",\"l\":\"conflicts\",\"a\":\"mkinney\",\"t\":\"2026-12-06T10:00:00Z\"}\n{\"e\":\"unlabeled\",\"l\":\"conflicts\",\"a\":\"mkinney\",\"t\":\"2026-12-06T11:00:00Z\"}\n";
    let text = run(&gate(HEAD), json!({}), events(gone));
    assert!(text.contains(&format!("RIDER 30 {HEAD}\n")), "{text}");
}

#[test]
fn a_gate_line_in_an_indented_code_block_is_an_example() {
    let none = "#30 c0bc61782fc9 4 no quick gate record read as green at head\n";
    for indent in ["    ", "\t", "  \t", "      "] {
        let body = format!("Example of a record:\n\n{indent}{}\n", gate(HEAD));
        let text = run(&body, json!({}), |_| None);
        assert!(text.contains(none), "{indent:?}: {text}");
    }
    // An indent of less than 4 columns (a list item) is not a code block.
    let body = format!("Gate:\n\n  - {}\n", gate(HEAD));
    let text = run(&body, json!({}), |_| None);
    assert!(text.contains(&format!("RIDER 30 {HEAD}\n")), "{text}");
    // A red line of the same paragraph counts also when it is indented.
    let body = format!("{}\n    site tests FAIL\n", gate(HEAD));
    let text = run(&body, json!({}), |_| None);
    assert!(text.contains(none), "{text}");
}
