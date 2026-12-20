//! Unit tests for the review findings on `coor digest --help-wanted` (NeoTech/agent-swarm#529): the `--take` channel, the linked issue lease that comes in during the GitHub reads, self-audit and failed audit, the account-only caller and the priority label.

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::{json, Value};

use super::tests::{pr_item, HEAD, NOW};
use super::*;
use crate::digest::parse;
use crate::digest_eval::{Note, Pr};
use crate::digest_help_render::{render_text, to_json};
use crate::digest_rules::camcraft;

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
    let rules = camcraft().expect("camcraft");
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
    released: RefCell<Vec<String>>,
}

impl LeaseBroker for FakeBroker {
    fn leases(&self) -> Result<Value, CoorError> {
        Ok(self.leases.clone())
    }
    fn take(&self, payload: &Value) -> Result<Value, CoorError> {
        Ok(json!({"key": payload["key"], "expires_at": "2026-12-20T13:00:00Z"}))
    }
    fn release(&self, key: &str) -> Result<Value, CoorError> {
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
        }
    };
    let broker = FakeBroker {
        leases: json!({"leases": [{"key": "issue:500", "kind": "work"}]}),
        released: RefCell::new(Vec::new()),
    };
    let candidates = [
        entry(14, HelpKind::Takeover, 500),
        entry(15, HelpKind::Takeover, 600),
    ];
    let out = take_first(&broker, &candidates).expect("second candidate");
    let v: Value = serde_json::from_str(out.trim()).expect("json");
    assert_eq!(v["pr"], json!(15));
    assert_eq!(*broker.released.borrow(), vec!["file:pr/14".to_string()]);

    let only = [entry(14, HelpKind::Takeover, 500)];
    assert!(matches!(
        take_first(&broker, &only),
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
    let mut rules = camcraft().expect("camcraft");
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
