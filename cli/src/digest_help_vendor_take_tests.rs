//! Tests of the vendor rule of `coor digest --help-wanted` for the caller (NeoTech/agent-swarm#622): which reviews a caller of one vendor gets, and `--take` with the vendor of the writer in its answer.

use std::cell::RefCell;

use serde_json::{json, Value};

use super::tests::{pr, rules, CLAUDE_PR, NOW};
use super::*;
use crate::digest_help::{take_first, LeaseBroker};

fn review_entry(number: u64, agent_line: &str) -> WantedEntry {
    WantedEntry {
        pr: pr(number, Some(agent_line)),
        kind: HelpKind::Review,
        priority: Some(2),
        priority_label: Some("P3".into()),
        counted: vec![],
        needed: 1,
        idle_secs: 3600,
        reason: String::new(),
        front: Default::default(),
    }
}

#[test]
fn a_caller_gets_only_a_review_that_counts() {
    let entries = vec![
        review_entry(1, CLAUDE_PR),
        review_entry(2, "Agent: cx-1 · Codex"),
        review_entry(3, "Agent: w1 · qsmits"),
    ];
    let numbers = |list: &[WantedEntry]| list.iter().map(|e| e.pr.number).collect::<Vec<_>>();
    let mut notes = Vec::new();
    let on = rules(true, None);
    let kept = for_caller(entries.clone(), Some("Claude"), &on, NOW, &mut notes);
    assert_eq!(numbers(&kept), vec![2]);
    // PR 3 names no vendor of its writer: no caller gets it, and a note says
    // so. The other skipped PR needs no note.
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].contains("the text of #3 names no vendor of the writer"),
        "{notes:?}"
    );
    notes.clear();
    let kept = for_caller(entries.clone(), Some("Codex"), &on, NOW, &mut notes);
    assert_eq!(numbers(&kept), vec![1]);
    notes.clear();
    // After the wait the same vendor may review too.
    let wait = rules(true, Some(4));
    let kept = for_caller(entries.clone(), Some("Claude"), &wait, NOW, &mut notes);
    assert_eq!(numbers(&kept), vec![1, 2]);
    notes.clear();
    // An unknown caller vendor gets no review, with a note.
    let kept = for_caller(entries.clone(), None, &on, NOW, &mut notes);
    assert!(kept.is_empty());
    assert!(
        notes.iter().any(|n| n.contains("give --vendor <name>")),
        "{notes:?}"
    );
    // An audit is not a review; the rule off keeps each entry.
    let mut audit = review_entry(4, CLAUDE_PR);
    audit.kind = HelpKind::Audit;
    assert!(caller_may_review(&audit, Some("Claude"), &on, NOW));
    let off = rules(false, None);
    let kept = for_caller(entries, None, &off, NOW, &mut Vec::new());
    assert_eq!(numbers(&kept), vec![1, 2, 3]);
}

/// A broker that gives each take and lists the last one as held.
struct Recorder {
    taken: RefCell<Vec<Value>>,
}

impl LeaseBroker for Recorder {
    fn leases(&self) -> Result<Value, CoorError> {
        Ok(json!({"leases": self.taken.borrow().last().cloned().into_iter().collect::<Vec<_>>()}))
    }
    fn take(&self, payload: &Value) -> Result<Value, CoorError> {
        let mut lease = payload.clone();
        lease["lease_id"] = json!("own-lease-1");
        lease["expires_at"] = json!("2026-12-23T08:10:00Z");
        self.taken.borrow_mut().push(lease.clone());
        Ok(lease)
    }
    fn release(&self, key: &str, _lease_id: &str) -> Result<Value, CoorError> {
        Err(CoorError::Protocol(format!("no release expected: {key}")))
    }
}

#[test]
fn take_skips_a_pr_that_the_caller_may_not_review_and_names_the_writer() {
    let entries = vec![
        review_entry(1, CLAUDE_PR),
        review_entry(2, "Agent: cx-1 · Codex"),
    ];
    let kept = for_caller(
        entries,
        Some("Claude"),
        &rules(true, None),
        NOW,
        &mut Vec::new(),
    );
    let broker = Recorder {
        taken: RefCell::new(Vec::new()),
    };
    let out = take_first(&broker, &kept, None).expect("take");
    let answer: Value = serde_json::from_str(out.trim()).expect("json");
    assert_eq!(answer["pr"], json!(2));
    assert_eq!(answer["author_agent"], json!("cx-1"));
    assert_eq!(answer["author_vendor"], json!("Codex"));
    assert_eq!(broker.taken.borrow().len(), 1, "PR 1 was not tried");
    // A writer of no known vendor: the vendor is null.
    let out = take_first(&broker, &[review_entry(3, "Agent: w1 · qsmits")], None).expect("take");
    let answer: Value = serde_json::from_str(out.trim()).expect("json");
    assert_eq!(answer["author_agent"], json!("w1"));
    assert_eq!(answer["author_vendor"], Value::Null);
}
