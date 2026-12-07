//! Tests of the option and answer parsers of `coor queue merge bisect` (issue #353): the command line, the agent line of a PR body and the GitHub answers. No network.

use serde_json::json;

use super::*;
use crate::bisect_github::{has_marker, parse_compare, parse_gate, parse_pr, red_query};

fn sha(n: u32) -> String {
    format!("{n:040x}")
}
fn args(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn the_options_need_a_workflow_and_check_each_value() {
    let parsed = parse(&args(&["--workflow", "gate.yml"])).unwrap();
    assert_eq!(
        (parsed.base.as_str(), parsed.workflow.as_str()),
        ("main", "gate.yml")
    );
    assert_eq!(
        (parsed.poll.as_secs(), parsed.timeout.as_secs()),
        (30, 7200)
    );
    assert!(parse(&args(&[])).is_err());
    assert!(parse(&args(&["--workflow", "gate.sh"])).is_err());
    assert!(parse(&args(&["--workflow", "../gate.yml"])).is_err());
    assert!(parse(&args(&["--workflow", "gate.yml", "--good", "abc"])).is_err());
    assert!(parse(&args(&["--workflow", "gate.yml", "--bad", &"A".repeat(40)])).is_err());
    assert!(parse(&args(&["--workflow", "gate.yml", "--poll-secs", "1"])).is_err());
    assert!(parse(&args(&["--workflow", "gate.yml", "--timeout-min", "0"])).is_err());
    assert!(parse(&args(&["--workflow", "a.yml", "--workflow", "b.yml"])).is_err());
    let full = parse(&args(&[
        "--workflow",
        "1234",
        "--post-merge",
        "post-merge.yml",
        "--good",
        &sha(1),
    ]))
    .unwrap();
    assert_eq!(
        (full.post_merge.as_deref(), full.good),
        (Some("post-merge.yml"), Some(sha(1)))
    );
}

#[test]
fn the_agent_line_of_a_pr_body_names_the_author_agent() {
    assert_eq!(
        agent_of("x\nAgent: coor353-mk · mkinney\n").as_deref(),
        Some("coor353-mk")
    );
    assert_eq!(agent_of("Agent:m5-main·x").as_deref(), Some("m5-main"));
    assert_eq!(agent_of("Agent: Bad Id"), None);
    assert_eq!(agent_of("Agent: all"), None);
    assert_eq!(agent_of("no agent line"), None);
}

#[test]
fn the_github_answers_are_parsed_and_checked() {
    let s = sha(5);
    let runs = json!({"workflow_runs": [
        {"id": 3, "display_title": format!("gate {s}"), "status": "completed", "conclusion": "failure", "html_url": "https://github.com/o/r/actions/runs/3"},
        {"id": 9, "display_title": format!("gate {s}"), "status": "in_progress", "conclusion": null, "html_url": "javascript:x"},
        {"id": 12, "display_title": "gate other", "status": "completed", "conclusion": "success"}
    ]});
    let run = parse_gate(&runs.to_string(), &s).unwrap().unwrap();
    assert_eq!(
        (run.id, run.state, run.url.as_str()),
        (9, RunState::Pending, "(no URL)")
    );
    assert!(parse_gate("{}", &s).is_err());
    let compare = json!({"status": "ahead", "total_commits": 1, "commits": [{"sha": s, "parents": [{"sha": sha(4)}]}]});
    assert_eq!(
        parse_compare(&compare.to_string()).unwrap()[0].parents,
        vec![sha(4)]
    );
    let behind = json!({"status": "diverged", "total_commits": 1, "commits": []});
    assert!(parse_compare(&behind.to_string()).is_err());
    let cut =
        json!({"status": "ahead", "total_commits": 300, "commits": [{"sha": s, "parents": []}]});
    assert!(parse_compare(&cut.to_string()).is_err());
    let pulls = json!([{"number": 8, "merge_commit_sha": sha(6), "body": "a"}, {"number": 7, "merge_commit_sha": s, "body": null}]);
    assert_eq!(
        parse_pr(&pulls.to_string(), &s).unwrap(),
        Some(MergedPr {
            number: 7,
            body: String::new()
        })
    );
    assert_eq!(parse_pr("[]", &s).unwrap(), None);
}

#[test]
fn only_a_push_run_proves_a_red_main_and_a_title_matches_a_whole_word() {
    // Review of PR 363: a failed gate dispatch on the base has the base head as head_sha.
    assert!(red_query(&sha(5)).contains("&event=push&"));
    let s = sha(5);
    let runs = json!({"workflow_runs": [
        {"id": 4, "display_title": format!("gate x{s}"), "status": "completed", "conclusion": "success"}
    ]});
    assert_eq!(parse_gate(&runs.to_string(), &s).unwrap(), None);
}

#[test]
fn a_marker_of_a_third_party_does_not_stop_the_report() {
    let line = |association: &str, kind: &str, body: &str| {
        json!({"association": association, "type": kind, "body": body}).to_string()
    };
    let found = |text: String| has_marker(&text, "<!-- m -->").unwrap();
    let marked = "<!-- m -->\ntext";
    assert!(!found(line("NONE", "User", marked)));
    assert!(!found(line("CONTRIBUTOR", "User", marked)));
    for association in ["OWNER", "MEMBER", "COLLABORATOR"] {
        assert!(found(line(association, "User", marked)));
    }
    assert!(found(line("NONE", "Bot", marked)));
    assert!(!found(line("OWNER", "User", "quote <!-- m -->")));
    assert!(!found(String::new()));
    assert!(has_marker("not json", "<!-- m -->").is_err());
}
