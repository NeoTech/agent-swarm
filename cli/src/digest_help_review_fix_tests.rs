//! Unit tests for the review findings on `coor digest --help-wanted` (NeoTech/agent-swarm#529): the `--take` channel, the linked issue lease that comes in during the GitHub reads, self-audit and failed audit, the account-only caller and the priority label.

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::{json, Value};

use super::tests::{pr_item, rules_all_audits, HEAD, NOW};
use super::*;
use crate::digest::parse;
use crate::digest_eval::{Note, Pr};
use crate::digest_help_eval::evaluate_candidate;
use crate::digest_help_render::{render_text, to_json};

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|w| w.to_string()).collect()
}

fn collabs() -> Vec<String> {
    vec!["mkinney".into(), "qsmits".into(), "NeoTech".into()]
}

fn note(author: &str, body: String, at: i64) -> Note {
    Note {
        author: author.into(),
        body,
        url: format!("https://x/n/{at}"),
        state: "COMMENTED".into(),
        at,
    }
}

fn review(author: &str, agent: &str) -> Note {
    note(
        author,
        format!("<!-- pr-reviewer: {HEAD} -->\nAgent: {agent} · {author}\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT"),
        NOW - 3600,
    )
}

fn eval(pr: Pr, notes: &[Note], caller: &CallerIdentity) -> Option<WantedEntry> {
    let rules = rules_all_audits();
    evaluate_candidate(
        pr,
        notes,
        &rules,
        &collabs(),
        &HashMap::new(),
        caller,
        &WantedFilter::default(),
        false,
        NOW,
    )
    .expect("eval")
}

#[test]
fn take_refuses_a_repo_that_is_not_the_channel() {
    let other = parse(&s(&["--help-wanted", "--take", "--repo", "Other/Repo"])).expect("args");
    assert!(matches!(
        take_repo(&other, "NeoTech/Camcraft"),
        Err(CoorError::Usage(_))
    ));
    let same = parse(&s(&[
        "--help-wanted",
        "--take",
        "--repo",
        "neotech/camcraft",
    ]))
    .expect("args");
    assert_eq!(
        take_repo(&same, "NeoTech/Camcraft").expect("same repo"),
        "neotech/camcraft"
    );
    let none = parse(&s(&["--help-wanted", "--take"])).expect("args");
    assert_eq!(take_repo(&none, "org/a").expect("channel"), "org/a");
}

/// A broker whose lease list has a linked issue lease that came in after
/// the first read.
struct FakeBroker {
    leases: Value,
    taken: RefCell<Vec<Value>>,
    released: RefCell<Vec<String>>,
}

impl LeaseBroker for FakeBroker {
    fn leases(&self) -> Result<Value, CoorError> {
        let mut answer = self.leases.clone();
        if let Some(list) = answer["leases"].as_array_mut() {
            list.extend(self.taken.borrow().iter().cloned());
        }
        Ok(answer)
    }
    fn take(&self, payload: &Value) -> Result<Value, CoorError> {
        let mut lease = payload.clone();
        lease["lease_id"] = json!(format!("own-{}", payload["pr"]));
        lease["expires_at"] = json!("2026-12-20T13:00:00Z");
        self.taken.borrow_mut().push(lease.clone());
        Ok(lease)
    }
    fn release(&self, key: &str, lease_id: &str) -> Result<Value, CoorError> {
        assert!(lease_id.starts_with("own-"), "{lease_id}");
        self.released.borrow_mut().push(key.to_string());
        Ok(json!({"released": key}))
    }
}

#[test]
fn take_gives_back_a_takeover_when_its_linked_issue_got_a_lease() {
    let entry = |number: u64, kind: HelpKind, linked: u64| {
        let mut pr = pr_item(number, "qsmits", Some("q1-w"));
        pr.linked = vec![linked];
        WantedEntry {
            pr,
            kind,
            priority: Some(2),
            priority_label: Some("P3".into()),
            counted: vec![],
            needed: 1,
            idle_secs: 7200,
            reason: String::new(),
            front: Default::default(),
        }
    };
    let broker = FakeBroker {
        leases: json!({"leases": [{"key": "issue:500", "kind": "work"}]}),
        taken: RefCell::new(Vec::new()),
        released: RefCell::new(Vec::new()),
    };
    let candidates = [
        entry(14, HelpKind::Takeover, 500),
        entry(15, HelpKind::Takeover, 600),
    ];
    let out = take_first(&broker, &candidates, None).expect("second candidate");
    let v: Value = serde_json::from_str(out.trim()).expect("json");
    assert_eq!(v["pr"], json!(15));
    assert_eq!(*broker.released.borrow(), vec!["file:pr/14".to_string()]);

    let only = [entry(14, HelpKind::Takeover, 500)];
    assert!(matches!(
        take_first(&broker, &only, None),
        Err(CoorError::NoWork(_))
    ));
}

#[test]
fn self_audit_of_an_author_without_agent_line_does_not_clear() {
    let caller = CallerIdentity {
        agent: Some("uma-agy".into()),
        account: None,
    };
    let audit = note(
        "mkinney",
        format!("<!-- review-audit: {HEAD} -->\nAgent: m9-aud · mkinney\nVerified."),
        NOW - 1800,
    );
    let entry = eval(
        pr_item(40, "mkinney", None),
        &[review("qsmits", "q1-rev"), audit],
        &caller,
    );
    assert_eq!(entry.map(|e| e.kind), Some(HelpKind::Audit));
}

#[test]
fn failed_audit_keeps_the_pr_in_the_list() {
    let caller = CallerIdentity {
        agent: Some("uma-agy".into()),
        account: None,
    };
    let failed = note(
        "NeoTech",
        format!("<!-- review-audit: {HEAD} -->\nAgent: n1-aud · NeoTech\nVerdict: failed\nBLOCKER: named mutation stayed green; review is a pre-check."),
        NOW - 1800,
    );
    let entry = eval(
        pr_item(41, "mkinney", Some("m3-writer")),
        &[review("qsmits", "q1-rev"), failed],
        &caller,
    );
    assert_eq!(entry.map(|e| e.kind), Some(HelpKind::Audit));
}

#[test]
fn account_only_caller_is_not_offered_an_audit_of_its_own_review() {
    let caller = CallerIdentity {
        agent: None,
        account: Some("qsmits".into()),
    };
    let entry = eval(
        pr_item(42, "mkinney", Some("m3-writer")),
        &[review("qsmits", "q1-rev")],
        &caller,
    );
    assert_eq!(entry, None);
}

#[test]
fn priority_shows_the_label_of_the_rules() {
    let mut rules = rules_all_audits();
    rules.priorities = vec!["P1".into(), "P3".into()];
    let caller = CallerIdentity::default();
    let entry = evaluate_candidate(
        pr_item(43, "qsmits", Some("q1-w")),
        &[],
        &rules,
        &collabs(),
        &HashMap::new(),
        &caller,
        &WantedFilter::default(),
        false,
        NOW,
    )
    .expect("eval")
    .expect("review candidate");
    assert_eq!(entry.priority_label.as_deref(), Some("P3"));
    let entries = vec![entry];
    assert_eq!(to_json(&entries)["candidates"][0]["priority"], json!("P3"));
    let text = render_text("org/a", "test", NOW, &entries, &[]);
    assert!(text.contains("#43 P3 qsmits"), "{text}");
}

fn wanted(number: u64, kind: HelpKind) -> WantedEntry {
    WantedEntry {
        pr: pr_item(number, "qsmits", Some("q1-w")),
        kind,
        priority: Some(2),
        priority_label: Some("P3".into()),
        counted: vec![],
        needed: 1,
        idle_secs: 7200,
        reason: String::new(),
        front: Default::default(),
    }
}

#[test]
fn take_rechecks_pr_claims_for_every_kind() {
    // The second read shows the own PR leases of the take, an `issue:20`
    // lease (review of PR 20) and a lease with `pr: 22` (audit of PR 22)
    // that came in while GitHub was read.
    let broker = FakeBroker {
        leases: json!({"leases": [
            {"key": "issue:20", "kind": "review"},
            {"key": "issue:900", "kind": "work", "pr": 22}
        ]}),
        taken: RefCell::new(Vec::new()),
        released: RefCell::new(Vec::new()),
    };
    let candidates = [
        wanted(20, HelpKind::Review),
        wanted(22, HelpKind::Audit),
        wanted(21, HelpKind::Review),
    ];
    let out = take_first(&broker, &candidates, None).expect("the free candidate");
    let v: Value = serde_json::from_str(out.trim()).expect("json");
    assert_eq!(v["pr"], json!(21), "the own lease does not block");
    assert_eq!(
        *broker.released.borrow(),
        vec!["file:pr/20".to_string(), "file:pr/22".to_string()]
    );
}

#[test]
fn numbered_blocker_in_an_audit_is_a_failed_audit() {
    use crate::digest_help_audit::audit_failed;
    assert!(audit_failed("Checked.\n1. BLOCKER: tests failed"));
    assert!(audit_failed("2) **BLOCKER** `x.rs:3` breaks"));
    assert!(audit_failed("10. Verdict: changes needed"));
    assert!(audit_failed("+ BLOCKER: no test"));
    assert!(!audit_failed("1. Clean. No finding."));
    assert!(!audit_failed("2026. Verified the head."));

    let caller = CallerIdentity {
        agent: Some("uma-agy".into()),
        account: None,
    };
    let failed = note(
        "NeoTech",
        format!("<!-- review-audit: {HEAD} -->\nAgent: n1-aud · NeoTech\n1. BLOCKER: tests failed"),
        NOW - 1800,
    );
    let entry = eval(
        pr_item(41, "mkinney", Some("m3-writer")),
        &[review("qsmits", "q1-rev"), failed],
        &caller,
    );
    assert_eq!(entry.map(|e| e.kind), Some(HelpKind::Audit));
}

#[test]
fn list_reads_the_agent_id_of_the_config_file() {
    let home = crate::release::TempDir::new().expect("temp dir");
    std::fs::write(home.path.join("config.toml"), "agent_id = \"q1-w\"\n").expect("config");
    let home_text = home.path.to_string_lossy().into_owned();
    let env = |name: &str| (name == "COOR_HOME").then(|| home_text.clone());
    assert_eq!(
        crate::settings::agent_id_only(&crate::settings::Overrides::default(), &env)
            .expect("agent id"),
        Some("q1-w".to_string())
    );
    let list = json!([{
        "number": 31, "title": "fix: own PR", "author": {"login": "qsmits"},
        "isDraft": false, "headRefOid": HEAD, "headRefName": "issue/1-a",
        "mergeable": "MERGEABLE", "labels": [{"name": "P3"}],
        "createdAt": "2026-12-20T05:00:00Z", "updatedAt": "2026-12-20T06:00:00Z",
        "body": "Agent: q1-w · qsmits", "files": [], "statusCheckRollup": [],
        "closingIssuesReferences": [], "commits": []
    }]);
    let gh = |args: &[String]| -> Result<String, CoorError> {
        let j = args.join(" ");
        Ok(match j.as_str() {
            s if s.contains("digest.toml") => {
                return Err(CoorError::Transport("gh: HTTP 404".into()))
            }
            s if s.starts_with("pr list") => list.to_string(),
            s if s.contains("/collaborators") => "mkinney\nqsmits\n".into(),
            s if s.starts_with("issue list") => "[]".into(),
            _ => String::new(),
        })
    };
    let text =
        crate::digest::run_env(&s(&["--help-wanted", "--json"]), &gh, NOW, &env).expect("list");
    let _ = std::fs::remove_dir_all(&home.path);
    let v: Value = serde_json::from_str(text.trim()).expect("json");
    assert_eq!(v["candidates"], json!([]), "{text}");
}
