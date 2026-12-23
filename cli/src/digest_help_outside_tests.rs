//! Tests of `outside_reviews` and `failed_audit_voids_review` (NeoTech/agent-swarm#601): whole runs of `coor digest --help-wanted` with a fake gh, on the record lines of NeoTech/Camcraft PRs 8022, 7957, 8096, 8094, 8122 and 7997 as they were on 2026-12-22, and on five made PRs (9001 to 9005; 9005 is for #604).

use std::sync::Mutex;

use serde_json::{json, Value};

use crate::digest::run_with;
use crate::error::CoorError;

const NOW: i64 = 1_797_768_000;
const RULES: &str = include_str!("../../schema/digest-camcraft.toml");
const CLEAN: &str = "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT (inline)";
const OUT: &str = "FlamingFireCoding";

/// One record of a PR: `(pr, kind, head, time, account, agent, text)`. The
/// kind is `r` (a review comment with the review marker) or `a` (an audit).
type Record = (
    u64,
    char,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

/// `(pr, head, author account, author agent, changed file)`.
const PRS: [(u64, &str, &str, &str, &str); 11] = [
    (
        8022,
        "6a7fcf21abcf24a1ac506d6c06476aa9ffd9982e",
        "qsmits",
        "worker",
        "docs/a.md",
    ),
    (
        7957,
        "a49e4e5b9c019cfaf0df685ab3e6d2757d153283",
        "NeoTech",
        "worker-2",
        "docs/a.md",
    ),
    (
        8096,
        "6a9bedeed89af2dadbcb30b35d4991a2cb017468",
        OUT,
        "flaming-7992",
        "crates/post/src/post/program_lines.rs",
    ),
    (
        8094,
        "338685a2b97445617f146cb34f0d6355bf9fca33",
        OUT,
        "flaming-3433",
        "crates/post/src/a.rs",
    ),
    (
        8122,
        "763e074f38f7cd2c81980fe98e0d64ad6115468e",
        OUT,
        "flaming-worker-8015f4",
        "crates/gcode/src/a.rs",
    ),
    (
        7997,
        "84743b2f16fbf417e2d3cb36a91080f7a7a5154a",
        "mkinney",
        "tank-mk",
        "docs/a.md",
    ),
    (
        9001,
        "1111111111111111111111111111111111111111",
        "qsmits",
        "w1",
        "docs/a.md",
    ),
    (
        9002,
        "2222222222222222222222222222222222222222",
        "qsmits",
        "w1",
        "docs/a.md",
    ),
    (
        9003,
        "3333333333333333333333333333333333333333",
        "guest",
        "g1",
        "docs/a.md",
    ),
    (
        9004,
        "4444444444444444444444444444444444444444",
        "qsmits",
        "w1",
        "docs/a.md",
    ),
    (
        9005,
        "5555555555555555555555555555555555555555",
        "qsmits",
        "w1",
        "crates/post/src/b.rs",
    ),
];

const OLD_8022: &str = "126d0df5e58f2ee247e58debddf9e0a617263564";
const OLD_7957: &str = "702bce59fff69b43200b416f27e26d6870caa036";
const OLD_8094: &str = "d88e988f0df52a5001500e13fc16fcf42fc12866";
const MID_7997: &str = "9810a27e36b91bf35066811492fccd6e8d9d9f3e";

fn records() -> Vec<Record> {
    let head = |number: u64| PRS.iter().find(|pr| pr.0 == number).map_or("", |pr| pr.1);
    vec![
        // 8022: issuecomment-7928066693, -7932302411 (the review), -7932803152 (the audit).
        (8022, 'r', OLD_8022, "2026-12-21T22:02:07Z", OUT, "flaming-rev-8022", "**Verdict: needs-rework** (1 BLOCKER, 4 SHOULD-FIX, 5 NIT). Head `126d0df5e5`.\nFindings: BLOCKER 1, SHOULD-FIX 4, NIT 5."),
        (8022, 'r', head(8022), "2026-12-22T00:55:39Z", OUT, "flaming-rev-8022", "**Verdict: Ready to merge** (0 BLOCKER, 1 SHOULD-FIX, 3 NIT). Head `6a7fcf21ab`.\nFindings: 0 BLOCKER, 1 SHOULD-FIX, 3 NIT (inline)."),
        (8022, 'a', head(8022), "2026-12-22T01:17:41Z", "mkinney", "tank-tmike", "**Verdict: the review holds.**"),
        // 7957: pullrequestreview-6436082263, issuecomment-7919493258 (the review), -7948817856 (the audit).
        (7957, 'r', OLD_7957, "2026-12-21T07:01:48Z", "qsmits", "qsmits-rev-7957", "Ready to merge\nFindings: 0 BLOCKER, 1 SHOULD-FIX, 3 NIT (inline)"),
        (7957, 'r', head(7957), "2026-12-21T16:44:03Z", OUT, "flaming-rev-7957", "Ready to merge (against its base `issue/7796-v2-pocket-frames`): both BLOCKERs of review audit 7905559321 are closed on this head.\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 2 NIT (inline)"),
        (7957, 'a', head(7957), "2026-12-22T11:23:37Z", "mkinney", "m3-tnancy", ""),
        // 8096: pullrequestreview-6453656727, issuecomment-7939442217 (the audit that fails).
        (8096, 'r', head(8096), "2026-12-22T05:32:21Z", "mkinney", "tank-tmike", "Ready to merge. This is a safety PR: it changes `crates/post/src` and `assets/posts/` and the posted start/end lines.\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 1 NIT (inline)"),
        (8096, 'a', head(8096), "2026-12-22T06:14:46Z", "mkinney", "tank-grok", "Verdict: the review fails the audit. It is a pre-check from this comment. The PR needs a new counted review that runs the quick plan on this head."),
        // 8094: an audit that fails (issuecomment-7949457893), then one that passes (-7952551100).
        (8094, 'r', OLD_8094, "2026-12-22T08:02:24Z", "mkinney", "tank-grok", "Ready to merge\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT (inline)"),
        (8094, 'r', head(8094), "2026-12-22T11:31:58Z", "mkinney", "rock-tnancy", "Ready to merge\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT (inline)"),
        (8094, 'a', head(8094), "2026-12-22T11:44:10Z", "mkinney", "rock-jay", "Verdict: FAIL (missing rows only; no code defect)"),
        (8094, 'a', head(8094), "2026-12-22T13:23:10Z", "mkinney", "rock-jay", "Verdict: PASS"),
        // 8122: a review, an audit that fails, a second review, an audit that passes.
        (8122, 'r', head(8122), "2026-12-22T07:53:34Z", "mkinney", "tank-tmike", "Ready to merge. This is a safety PR (it changes the stopped-spindle check of the NC simulation, crates/gcode).\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 1 NIT (inline)"),
        (8122, 'a', head(8122), "2026-12-22T08:16:54Z", "mkinney", "rock-jay", "**Verdict: the review does NOT pass the audit, for one missing row only. No code defect found.**"),
        (8122, 'r', head(8122), "2026-12-22T09:46:10Z", "mkinney", "tank-codex", "Ready to merge. Safety PR: reader spindle state controls stopped-spindle findings.\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT (inline)."),
        (8122, 'a', head(8122), "2026-12-22T14:06:10Z", "mkinney", "rock-jay", "Verdict: PASS\nFindings: none."),
        // 7997: the findings line of its two contributor reviews has a
        // remark that this reader does not read (`(inline: 1)`).
        (7997, 'r', MID_7997, "2026-12-22T11:33:11Z", OUT, "flaming-rev-7997", "Verdict: clean. Ready to merge after parent #7881.\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 1 NIT (inline: 1)"),
        (7997, 'r', MID_7997, "2026-12-22T13:25:46Z", "mkinney", "tank-grok", "Ready to merge\nFindings: 0 BLOCKER, 1 SHOULD-FIX, 0 NIT (inline)"),
        (7997, 'r', head(7997), "2026-12-22T20:33:13Z", OUT, "flaming-rev-7997", "Verdict: clean. Ready to merge (#7881 is already merged; no stack order left).\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 1 NIT (inline: 1)"),
        // Made: a blocker of a contributor; a review that a different
        // account edited; a review of the account of the PR author; a
        // review whose editors cannot be read.
        (9001, 'r', head(9001), "2026-12-22T10:00:00Z", OUT, "ext-1", "Needs changes before merge\nFindings: 1 BLOCKER, 0 SHOULD-FIX, 0 NIT"),
        (9002, 'r', head(9002), "2026-12-22T10:00:00Z", OUT, "ext-1", CLEAN),
        (9003, 'r', head(9003), "2026-12-22T10:00:00Z", "guest", "g2", CLEAN),
        (9004, 'r', head(9004), "2026-12-22T10:00:00Z", OUT, "ext-1", CLEAN),
        // Made (#604): one agent reviews, the audit fails, the same agent
        // reviews the head again.
        (9005, 'r', head(9005), "2026-12-22T08:00:00Z", "mkinney", "rev-x", CLEAN),
        (9005, 'a', head(9005), "2026-12-22T09:00:00Z", "NeoTech", "aud-y", "Verdict: the review fails the audit."),
        (9005, 'r', head(9005), "2026-12-22T10:00:00Z", "mkinney", "rev-x", CLEAN),
    ]
}

fn link(record: &Record, at: usize) -> String {
    format!(
        "https://github.com/NeoTech/Camcraft/pull/{}#issuecomment-{at}",
        record.0
    )
}

/// The rows `[pr, kind, reason]` of one run, by PR number, and the calls
/// of the fake gh. `settings` false gives the rules without the two keys.
fn run(settings: bool) -> (Vec<(u64, String, String)>, Vec<String>) {
    let rules = if settings {
        RULES.to_string()
    } else {
        let lines = RULES.lines().filter(|line| {
            !line.starts_with("outside_reviews") && !line.starts_with("failed_audit_voids_review")
        });
        lines.collect::<Vec<_>>().join("\n")
    };
    assert_eq!(rules != RULES, !settings);
    let list: Vec<Value> = PRS
        .iter()
        .map(|(number, head, author, agent, file)| {
            json!({
                "number": number, "title": format!("fix: pr {number}"), "author": {"login": author},
                "isDraft": false, "headRefOid": head, "headRefName": format!("issue/{number}-a"),
                "mergeable": "MERGEABLE", "labels": [{"name": "P3"}, {"name": "clean-head"}],
                "createdAt": "2026-12-19T05:00:00Z", "updatedAt": "2026-12-22T06:00:00Z",
                "body": format!("Agent: {agent} · {author}"), "files": [{"path": file}],
                "statusCheckRollup": [], "closingIssuesReferences": []
            })
        })
        .collect();
    let records = records();
    let of = |call: &str, tail: &str| -> Option<u64> {
        let rest = call.split("/issues/").nth(1)?;
        rest.strip_suffix(tail)?
            .split(' ')
            .next()?
            .split('/')
            .next()?
            .parse()
            .ok()
    };
    let calls = Mutex::new(Vec::new());
    let gh = |args: &[String]| -> Result<String, CoorError> {
        let call = args.join(" ");
        calls.lock().expect("calls").push(call.clone());
        let fail = |text: &str| Err(CoorError::Transport(text.into()));
        if call.contains("digest.toml") {
            return Ok(rules.clone());
        }
        if call.starts_with("api graphql") {
            let number = args.iter().find_map(|arg| arg.strip_prefix("number="));
            let number: u64 = number.and_then(|n| n.parse().ok()).unwrap_or(0);
            if number == 9004 {
                return fail("HTTP 504 (graphql)");
            }
            let mut lines = vec![json!({"u": "body", "a": "x", "e": ""}).to_string()];
            for (at, record) in records.iter().enumerate().filter(|(_, r)| r.0 == number) {
                let editor = if number == 9002 { "mkinney" } else { "" };
                lines.push(json!({"u": link(record, at), "a": record.4, "e": editor}).to_string());
            }
            return Ok(lines.join("\n"));
        }
        let comments = call.split(' ').find(|word| word.ends_with("/comments"));
        if let Some(number) = comments.and_then(|path| of(path, "/comments")) {
            let lines: Vec<String> = records
                .iter()
                .enumerate()
                .filter(|(_, record)| record.0 == number)
                .map(|(at, record)| {
                    let marker = if record.1 == 'a' {
                        "review-audit"
                    } else {
                        "pr-reviewer"
                    };
                    let body = format!(
                        "<!-- {marker}: {} -->\nAgent: {} · {}\n{}",
                        record.2, record.5, record.4, record.6
                    );
                    json!({"a": record.4, "b": body, "u": link(record, at), "s": "", "t": record.3})
                        .to_string()
                })
                .collect();
            return Ok(lines.join("\n"));
        }
        Ok(match call.as_str() {
            s if s.starts_with("pr list") => Value::Array(list.clone()).to_string(),
            s if s.contains("/collaborators") => "NeoTech\nmkinney\nqsmits\n".into(),
            s if s.starts_with("issue list") => "[]".into(),
            s if s.starts_with("pr diff") => "+ok\n".into(),
            _ => String::new(),
        })
    };
    let words = [
        "--help-wanted",
        "--agent",
        "pretag-check",
        "--jq",
        "[.candidates[] | [.pr, .kind, .reason]]",
    ];
    let args: Vec<String> = words.iter().map(|word| word.to_string()).collect();
    let text = run_with(&args, &gh, NOW).expect("run");
    let mut rows: Vec<(u64, String, String)> = serde_json::from_str(text.trim()).expect("rows");
    rows.sort();
    let log = calls.lock().expect("calls").clone();
    (rows, log)
}

fn row(number: u64, kind: &str, reason: &str) -> (u64, String, String) {
    (number, kind.to_string(), reason.to_string())
}

const NONE: &str = "reviews 0/1 at current head";
const AUDIT_9005: &str = "counted review by rev-x without audit at current head";

/// The list that `coor` 0.1.20 gives for these PRs. Rules without the two
/// settings must give it without a change, and make no editor read.
#[test]
fn rules_without_the_two_settings_give_the_list_of_before() {
    let (rows, log) = run(false);
    let old_7957 =
        format!("{NONE}; clean review at old head 702bce59fff6: classify the later commits first");
    let old_7997 =
        format!("{NONE}; clean review at old head 9810a27e36b9: classify the later commits first");
    let want = vec![
        row(7957, "review", &old_7957),
        row(7997, "review", &old_7997),
        row(8022, "review", NONE),
        row(
            8096,
            "audit",
            "counted review by tank-tmike without audit at current head",
        ),
        row(9001, "review", NONE),
        row(9002, "review", NONE),
        row(9003, "review", NONE),
        row(9004, "review", NONE),
        row(9005, "audit", AUDIT_9005),
    ];
    assert_eq!(rows, want);
    assert!(
        !log.iter().any(|call| call.starts_with("api graphql")),
        "{log:?}"
    );
}

#[test]
fn the_two_settings_read_a_contributor_review_and_a_failed_audit() {
    let (rows, log) = run(true);
    let failed = format!("{NONE}; a review failed its audit: a new counted review is needed");
    let old_7997 =
        format!("{NONE}; clean review at old head 9810a27e36b9: classify the later commits first");
    let want = vec![
        // 7957 and 8022 have the review of a contributor and its audit:
        // not listed. 8094 and 8122 have an audit that passed after the
        // one that failed: not listed, as before.
        // 7997: its findings line is not read, so it stays as before.
        row(7997, "review", &old_7997),
        // 8096: the review failed its audit.
        row(8096, "review", &failed),
        // 9001: the blocker of a contributor holds, so the PR is not
        // listed. 9002 (edited), 9003 (own account) and 9004 (editors not
        // read): the review does not count.
        row(9002, "review", NONE),
        row(9003, "review", NONE),
        row(9004, "review", NONE),
        // 9005 (#604): the review after the failed audit counts, also
        // from the agent of the review that failed. The PR needs an audit.
        row(9005, "audit", AUDIT_9005),
    ];
    assert_eq!(rows, want);
    // The editors are read only for a PR with a record of a contributor,
    // and two times when the read fails.
    let reads = |number: u64| {
        let key = format!("number={number}");
        log.iter()
            .filter(|call| call.starts_with("api graphql") && call.contains(&key))
            .count()
    };
    assert_eq!((reads(8094), reads(8122)), (0, 0));
    assert!(reads(8022) > 0 && reads(9004) == 2, "{log:?}");
}
