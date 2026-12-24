//! Unit tests for the last review findings on `coor digest --help-wanted` (NeoTech/agent-swarm#529): a PR lease that another agent got before the second read, the opening time of a PR in its idle time (#555) and a passing audit verdict with a negated word (#554).

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::{json, Value};

use super::tests::{pr_item, rules_all_audits, HEAD, NOW};
use super::*;
use crate::digest_eval::Pr;
use crate::digest_help_audit::audit_failed;
use crate::digest_help_eval::evaluate_candidate;

fn conflicting(number: u64) -> Pr {
    let mut pr = pr_item(number, "qsmits", Some("q1-w"));
    pr.mergeable = "CONFLICTING".into();
    pr
}

fn eval(pr: Pr, notes: &[Note]) -> Option<WantedEntry> {
    let caller = CallerIdentity {
        agent: Some("uma-agy".into()),
        account: None,
    };
    evaluate_candidate(
        pr,
        notes,
        &rules_all_audits(),
        &["mkinney".into(), "qsmits".into(), "NeoTech".into()],
        &HashMap::new(),
        &caller,
        &WantedFilter::default(),
        false,
        NOW,
    )
    .expect("eval")
}

/// A broker where the lease of PR 30 is gone at the second read: another
/// agent has the key, or nobody.
struct LostLease {
    replacement: Vec<Value>,
    released: RefCell<Vec<String>>,
}

impl LeaseBroker for LostLease {
    fn leases(&self) -> Result<Value, CoorError> {
        let mut leases = self.replacement.clone();
        leases.push(json!({"key": "file:pr/31", "pr": 31, "holder": "me", "lease_id": "own-31"}));
        Ok(json!({ "leases": leases }))
    }
    fn take(&self, payload: &Value) -> Result<Value, CoorError> {
        Ok(json!({
            "key": payload["key"], "pr": payload["pr"], "holder": "me",
            "lease_id": format!("own-{}", payload["pr"]),
            "expires_at": "2026-12-20T13:00:00Z"
        }))
    }
    fn release(&self, key: &str, _lease_id: &str) -> Result<Value, CoorError> {
        self.released.borrow_mut().push(key.to_string());
        Ok(json!({"released": key}))
    }
}

#[test]
fn take_skips_a_lease_that_another_agent_got_before_the_second_read() {
    let other = json!({"key": "file:pr/30", "pr": 30, "holder": "other", "lease_id": "new-30"});
    let candidates: Vec<WantedEntry> = [30, 31]
        .into_iter()
        .map(|n| eval(conflicting(n), &[]).expect("takeover"))
        .collect();
    for replacement in [vec![other], vec![]] {
        let broker = LostLease {
            replacement,
            released: RefCell::new(Vec::new()),
        };
        let out = take_first(&broker, &candidates, None).expect("the next candidate");
        let v: Value = serde_json::from_str(out.trim()).expect("json");
        assert_eq!(v["pr"], json!(31));
        assert!(
            broker.released.borrow().is_empty(),
            "a lost key is not released: it can belong to another agent"
        );
        assert!(matches!(
            take_first(&broker, &candidates[..1], None),
            Err(CoorError::NoWork(_))
        ));
    }
}

/// A broker that must get no call.
struct NoCall;

impl LeaseBroker for NoCall {
    fn leases(&self) -> Result<Value, CoorError> {
        panic!("no read of the leases")
    }
    fn take(&self, payload: &Value) -> Result<Value, CoorError> {
        panic!("no take: {payload}")
    }
    fn release(&self, key: &str, _lease_id: &str) -> Result<Value, CoorError> {
        panic!("no release: {key}")
    }
}

/// NeoTech/agent-swarm#634: the list can be a minute old, so each candidate
/// is checked at GitHub before its take.
#[test]
fn a_pr_that_changed_or_was_not_checked_is_not_leased() {
    let candidates: Vec<WantedEntry> = [30, 31]
        .into_iter()
        .map(|n| eval(conflicting(n), &[]).expect("takeover"))
        .collect();
    let broker = NoCall;
    let checked = RefCell::new(Vec::new());
    let answer = take_live(&broker, &candidates, None, &|entry| {
        checked.borrow_mut().push(entry.pr.number);
        Ok(false)
    });
    assert_eq!(answer, Ok(None), "the list is read again");
    assert_eq!(
        *checked.borrow(),
        [30],
        "no later candidate jumps the queue"
    );
    let failed = CoorError::Service("GitHub rate limit".into());
    let answer = take_live(&broker, &candidates, None, &|_| Err(failed.clone()));
    assert_eq!(answer, Err(failed));
}

#[test]
fn a_new_pr_with_an_old_commit_is_not_idle() {
    // The commit of the fixture is four hours old; the minimum is one hour.
    let mut pr = conflicting(32);
    pr.created_at = NOW - 60;
    assert_eq!(eval(pr.clone(), &[]), None);
    pr.created_at = NOW - 2 * 3600;
    let entry = eval(pr, &[]).expect("takeover after the minimum");
    assert_eq!(entry.kind, HelpKind::Takeover);
    assert_eq!(entry.idle_secs, 2 * 3600);
}

#[test]
fn a_negated_word_in_a_passing_verdict_does_not_fail_the_audit() {
    for pass in [
        "Verdict: pass, no changes requested",
        "Verdict: pass, no changes needed",
        "**Verdict:** clean. No further changes.",
        "Verdict: clean (no code changes, no rework)",
        "Verdict: pass - 1722 passed, 0 failed",
        "Verdict: pass without any changes",
        "Verdict: clean, no tests failed",
        "Verdict: pass",
        // NeoTech/Camcraft PR 7988, issuecomment-7926007089 (#603).
        "Verdict: pass. The counted review stands. This audit changes no label. `clean-head` stays with the reviewer who set it.",
        "Verdict: pass. This audit changes nothing.",
    ] {
        assert!(!audit_failed(pass), "{pass}");
    }
    for fail in [
        "Verdict: changes requested",
        "Verdict: changes, no pass",
        "Verdict: changes not made",
        "Verdict: the code changes no test, it fails",
        "Verdict: changes needed, no tests added",
        "Verdict: failed",
        "Verdict: needs rework",
        "Verdict: not clean",
        "Verdict: not passed",
        "Verdict: no. Changes needed",
        "Verdict: clean? No.",
        "Verdict: no blocker, changes requested",
        "Verdict: no pass",
        "Verdict: 10 failed",
    ] {
        assert!(audit_failed(fail), "{fail}");
    }

    let note = |author: &str, body: String| Note {
        author: author.into(),
        body,
        url: "https://x/n".into(),
        state: "COMMENTED".into(),
        at: NOW - 1800,
    };
    let review = note(
        "qsmits",
        format!("<!-- pr-reviewer: {HEAD} -->\nAgent: q1-rev · qsmits\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT"),
    );
    let audit = note(
        "NeoTech",
        format!("<!-- review-audit: {HEAD} -->\nAgent: n1-aud · NeoTech\nVerdict: pass, no changes requested"),
    );
    let pr = pr_item(33, "mkinney", Some("m3-writer"));
    assert_eq!(eval(pr, &[review, audit]), None, "the audit clears the PR");
}

/// The opposite case of #554 (NeoTech/agent-swarm#563): a failed verdict in
/// other words must not clear the PR.
#[test]
fn a_rejected_or_not_a_pass_verdict_fails_the_audit() {
    for fail in [
        "Verdict: rejected",
        "**Verdict:** REJECTED at the head",
        "Verdict: reject",
        "Verdict: not a pass",
        "- Verdict: **not a pass**, the slot is not in the log",
        "Verdict: not yet clean",
        "Verdict: this is not a clean pass",
        "Verdict: this audit rejects the PR",
        "Verdict: not a pass, the auditor rejects it",
        "Verdict: clean? No. The auditor rejects it",
        "Verdict: pass is not possible, the PR is rejected",
        "Verdict: a rejection",
    ] {
        assert!(audit_failed(fail), "{fail}");
    }
    for pass in [
        "Verdict: pass, not a rejection",
        "Verdict: pass, the parser correctly rejects invalid input",
        "Verdict: pass, not rejected",
        "Verdict: pass, no rejected rows",
        "Verdict: pass, the nit is not a blocker",
        "Verdict: clean. This is not a P1; passed all rows",
    ] {
        assert!(!audit_failed(pass), "{pass}");
    }

    let note = |author: &str, body: String| Note {
        author: author.into(),
        body,
        url: "https://x/n".into(),
        state: "COMMENTED".into(),
        at: NOW - 1800,
    };
    for verdict in ["rejected", "not a pass"] {
        let review = note(
            "qsmits",
            format!("<!-- pr-reviewer: {HEAD} -->\nAgent: q1-rev · qsmits\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT"),
        );
        let audit = note(
            "NeoTech",
            format!("<!-- review-audit: {HEAD} -->\nAgent: n1-aud · NeoTech\nVerdict: {verdict}"),
        );
        let entry = eval(pr_item(34, "mkinney", Some("m3-writer")), &[review, audit])
            .expect("the PR stays in the list");
        assert_eq!(entry.kind, HelpKind::Audit, "{verdict}");
    }
}

/// A broker where another agent gets the contested key after the recheck: the
/// first read shows the own lease and a claim, each later read the new lease.
struct ReplacedLease {
    reads: RefCell<u32>,
    released: RefCell<Vec<String>>,
}

impl LeaseBroker for ReplacedLease {
    fn leases(&self) -> Result<Value, CoorError> {
        *self.reads.borrow_mut() += 1;
        let id = if *self.reads.borrow() == 1 {
            "own-30"
        } else {
            "new-30"
        };
        Ok(json!({"leases": [
            {"key": "file:pr/30", "pr": 30, "lease_id": id},
            {"key": "issue:30", "kind": "review"}
        ]}))
    }
    fn take(&self, payload: &Value) -> Result<Value, CoorError> {
        Ok(json!({
            "key": payload["key"], "pr": payload["pr"], "lease_id": "own-30",
            "expires_at": "2026-12-20T13:00:00Z"
        }))
    }
    fn release(&self, key: &str, lease_id: &str) -> Result<Value, CoorError> {
        // The broker of #566: a release of a different lease deletes nothing.
        if lease_id != "new-30" {
            return Err(CoorError::Refused {
                status: 409,
                code: "lease_changed".into(),
                message: "a different lease has the key".into(),
            });
        }
        self.released.borrow_mut().push(key.to_string());
        Ok(json!({"released": key}))
    }
}

#[test]
fn cleanup_does_not_release_a_lease_that_replaced_the_contested_one() {
    let broker = ReplacedLease {
        reads: RefCell::new(0),
        released: RefCell::new(Vec::new()),
    };
    let candidates = [eval(conflicting(30), &[]).expect("takeover")];
    assert!(matches!(
        take_first(&broker, &candidates, None),
        Err(CoorError::NoWork(_))
    ));
    assert!(broker.released.borrow().is_empty());
}
