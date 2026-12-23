//! Tests of the vendor rule of `coor digest --help-wanted` (NeoTech/agent-swarm#622): the vendor word of an `Agent:` line, `other_vendor_reviews` on and off, `other_vendor_wait_hours`, an unknown vendor, the note of a PR with no `Agent:` line, and `--take` for a caller of one vendor.

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::{json, Value};

use super::*;
use crate::digest::parse as parse_args;
use crate::digest_eval::Ci;
use crate::digest_help::{take_first, LeaseBroker};
use crate::digest_help_eval::{evaluate_candidate, CallerIdentity, WantedFilter};
use crate::digest_rules::{camcraft, parse};

const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";
const NOW: i64 = 1_797_768_000;

/// A PR of `qsmits`, opened 10 hours ago, last commit 4 hours ago, with
/// this `Agent:` line (or none).
fn pr(number: u64, agent_line: Option<&str>) -> Pr {
    Pr {
        number,
        title: format!("fix: pr {number}"),
        author: "qsmits".into(),
        draft: false,
        head: HEAD.into(),
        head_ref_name: format!("issue/{number}-fix"),
        mergeable: "MERGEABLE".into(),
        labels: vec!["P3".into()],
        created_at: NOW - 10 * 3600,
        updated_at: NOW - 3600,
        last_commit_at: Some(NOW - 4 * 3600),
        body: agent_line.map_or_else(
            || format!("Fixes #{number}"),
            |line| format!("Fixes #{number}\n{line}"),
        ),
        files: vec!["cli/src/lib.rs".into()],
        ci: Ci::Pass,
        linked: vec![],
    }
}

/// A clean review of the head by `account` with this `Agent:` line.
fn review(account: &str, agent_line: &str) -> Note {
    Note {
        author: account.into(),
        body: format!(
            "<!-- pr-reviewer: {HEAD} -->\n{agent_line}\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT"
        ),
        url: format!("https://x/r/{account}/{}", agent_line.len()),
        state: "COMMENTED".into(),
        at: NOW - 3600,
    }
}

/// The built-in profile with an audit for each reviewed PR, and the
/// vendor keys of the arguments.
fn rules(on: bool, wait: Option<u32>) -> DigestRules {
    let mut rules = camcraft().expect("camcraft");
    rules.audit_safety_only = false;
    rules.outside_reviews = false;
    rules.failed_audit_voids_review = false;
    rules.other_vendor_reviews = on;
    rules.other_vendor_wait_hours = wait;
    rules
}

fn eval(pr: Pr, notes: &[Note], rules: &DigestRules) -> WantedEntry {
    eval_for("caller-1", pr, notes, rules).expect("an entry")
}

fn eval_for(agent: &str, pr: Pr, notes: &[Note], rules: &DigestRules) -> Option<WantedEntry> {
    let collaborators = vec!["mkinney".to_string(), "qsmits".to_string()];
    let caller = CallerIdentity {
        agent: Some(agent.into()),
        account: None,
    };
    let filter = WantedFilter::default();
    evaluate_candidate(
        pr,
        notes,
        rules,
        &collaborators,
        &HashMap::new(),
        &caller,
        &filter,
        false,
        NOW,
    )
    .expect("eval")
}

const CLAUDE_PR: &str = "Agent: rock-jay · Claude";

#[test]
fn the_vendor_is_the_known_word_after_the_id_or_in_parentheses() {
    let cases = [
        ("Agent: rock-jay · Claude", Some("Claude")),
        (
            "Agent: review-job-codex · Codex, independent cross-vendor reviewer (m5 review job)",
            Some("Codex"),
        ),
        ("Agent: m5 triage job (Claude), independent", Some("Claude")),
        (
            "Agent: tank-labs-agy · Claude (claude-opus-5-6).",
            Some("Claude"),
        ),
        ("Agent: x · mkinney (gemini)", Some("Gemini")),
        ("Agent: x · GPT-5", Some("Codex")),
        // An account is no vendor, and the id is not read for one.
        ("Agent: egg-mk · mkinney", None),
        ("Agent: review-job-codex · mkinney", None),
        ("Agent: rock-jay", None),
        ("no agent line · Claude", None),
    ];
    for (text, want) in cases {
        assert_eq!(vendor_of(text), want, "{text}");
    }
    // The first Agent: line is read, as for the agent id.
    assert_eq!(
        vendor_of("Agent: a · Codex\nAgent: b · Claude"),
        Some("Codex")
    );
}

#[test]
fn the_vendor_option_takes_one_known_word() {
    assert_eq!(parse_vendor("Codex").expect("codex"), "Codex");
    assert_eq!(parse_vendor("anthropic").expect("claude"), "Claude");
    for bad in ["", "mkinney", "claude-opus", "Claude, Codex"] {
        assert!(
            matches!(parse_vendor(bad), Err(CoorError::Usage(_))),
            "{bad}"
        );
    }
    let args: Vec<String> = ["--help-wanted", "--vendor", "codex", "--take"]
        .iter()
        .map(|w| w.to_string())
        .collect();
    assert_eq!(parse_args(&args).expect("args").vendor, Some("Codex"));
    let alone: Vec<String> = ["--vendor", "codex"]
        .iter()
        .map(|w| w.to_string())
        .collect();
    assert!(matches!(parse_args(&alone), Err(CoorError::Usage(_))));
}

#[test]
fn the_keys_are_off_unless_set_and_the_wait_needs_the_rule() {
    let profile = camcraft().expect("camcraft");
    assert!(!profile.other_vendor_reviews);
    assert_eq!(profile.other_vendor_wait_hours, None);
    let base =
        "version = 1\nmaintainer = \"m\"\npriorities = [\"P1\"]\np1_reviews = 2\nreviews = 1\n";
    let off = parse(base, "test").expect("off");
    assert!(!off.other_vendor_reviews && off.other_vendor_wait_hours.is_none());
    let on = parse(
        &format!("{base}other_vendor_reviews = true\nother_vendor_wait_hours = 6\n"),
        "test",
    )
    .expect("on");
    assert!(on.other_vendor_reviews);
    assert_eq!(on.other_vendor_wait_hours, Some(6));
    for bad in [
        format!("{base}other_vendor_wait_hours = 6\n"),
        format!("{base}other_vendor_reviews = true\nother_vendor_wait_hours = 87601\n"),
    ] {
        assert!(
            matches!(parse(&bad, "test"), Err(CoorError::Config(_))),
            "{bad}"
        );
    }
}

#[test]
fn off_a_review_of_the_same_vendor_counts() {
    let notes = [review("mkinney", "Agent: tank-claude · Claude")];
    let entry = eval(pr(1, Some(CLAUDE_PR)), &notes, &rules(false, None));
    assert_eq!(entry.kind, HelpKind::Audit, "{}", entry.reason);
    assert_eq!(entry.counted.len(), 1);
}

#[test]
fn on_a_review_of_the_same_vendor_does_not_count() {
    let notes = [review("mkinney", "Agent: tank-claude · Claude")];
    let entry = eval(pr(1, Some(CLAUDE_PR)), &notes, &rules(true, None));
    assert_eq!(entry.kind, HelpKind::Review);
    assert!(entry.counted.is_empty());
    assert!(
        entry.reason.contains(
            "1 review(s) of the writer's vendor (Claude) or of an unknown vendor do not count"
        ),
        "{}",
        entry.reason
    );
}

#[test]
fn on_a_review_of_another_vendor_counts() {
    let notes = [review(
        "mkinney",
        "Agent: review-job-codex · Codex, independent",
    )];
    let entry = eval(pr(1, Some(CLAUDE_PR)), &notes, &rules(true, None));
    assert_eq!(entry.kind, HelpKind::Audit, "{}", entry.reason);
    assert_eq!(entry.counted[0].agent, "review-job-codex");
}

#[test]
fn on_an_unknown_vendor_does_not_count() {
    // The reviewer names no vendor (an account after the id).
    let notes = [review("mkinney", "Agent: egg-mk · mkinney")];
    let entry = eval(pr(1, Some(CLAUDE_PR)), &notes, &rules(true, Some(1)));
    assert_eq!(entry.kind, HelpKind::Review);
    assert!(entry.counted.is_empty());
    // The writer names no vendor: no review counts, also after the wait.
    let notes = [review("mkinney", "Agent: review-job-codex · Codex")];
    let entry = eval(
        pr(2, Some("Agent: w1 · qsmits")),
        &notes,
        &rules(true, Some(1)),
    );
    assert_eq!(entry.kind, HelpKind::Review);
    assert!(
        entry
            .reason
            .contains("the PR text names no vendor of the writer"),
        "{}",
        entry.reason
    );
    // Off, both count as before.
    let entry = eval(
        pr(3, Some("Agent: w1 · qsmits")),
        &notes,
        &rules(false, None),
    );
    assert_eq!(entry.kind, HelpKind::Audit);
}

#[test]
fn after_the_wait_a_review_of_the_same_vendor_counts() {
    let notes = [review("mkinney", "Agent: tank-claude · Claude")];
    // The last commit is 4 hours old: a wait of 6 hours is not over.
    let before = eval(pr(1, Some(CLAUDE_PR)), &notes, &rules(true, Some(6)));
    assert_eq!(before.kind, HelpKind::Review);
    // A wait of 4 hours is over.
    let after = eval(pr(1, Some(CLAUDE_PR)), &notes, &rules(true, Some(4)));
    assert_eq!(after.kind, HelpKind::Audit, "{}", after.reason);
    // The wait starts at the newer of the opening and the last commit.
    let mut late = pr(1, Some(CLAUDE_PR));
    late.last_commit_at = Some(NOW - 20 * 3600);
    late.created_at = NOW - 2 * 3600;
    assert_eq!(
        eval(late, &notes, &rules(true, Some(4))).kind,
        HelpKind::Review
    );
    // An unknown commit time: the wait is not over.
    let mut unread = pr(1, Some(CLAUDE_PR));
    unread.last_commit_at = None;
    assert_eq!(
        eval(unread, &notes, &rules(true, Some(1))).kind,
        HelpKind::Review
    );
}

#[test]
fn a_corrected_record_of_the_same_agent_counts() {
    let notes = [
        review("mkinney", "Agent: cx-1 · mkinney"),
        review("mkinney", "Agent: cx-1 · Codex"),
    ];
    let entry = eval(pr(1, Some(CLAUDE_PR)), &notes, &rules(true, None));
    assert_eq!(entry.kind, HelpKind::Audit, "{}", entry.reason);
    assert_eq!(entry.counted.len(), 1);
    assert_eq!(entry.counted[0].url, notes[1].url);
    // One agent, one review: a second needed review stays open, and the
    // corrected record is not named as dropped.
    let mut two = rules(true, None);
    two.reviews = 2;
    let entry = eval(pr(1, Some(CLAUDE_PR)), &notes, &two);
    assert_eq!(entry.kind, HelpKind::Review);
    assert!(entry.reason.starts_with("reviews 1/2"), "{}", entry.reason);
    assert!(!entry.reason.contains("do not count"), "{}", entry.reason);
}

#[test]
fn a_corrected_record_after_a_failed_audit_counts() {
    let mut on = rules(true, None);
    on.failed_audit_voids_review = true;
    let mut audit = review("qsmits", "Agent: aud-1 · Gemini");
    audit.body = format!("<!-- review-audit: {HEAD} -->\nAgent: aud-1 · Gemini\nVerdict: failed");
    let mut late = review("mkinney", "Agent: cx-1 · Codex");
    late.at = NOW - 60;
    let old = review("mkinney", "Agent: cx-1 · mkinney");
    let entry = eval(
        pr(1, Some(CLAUDE_PR)),
        &[old.clone(), audit.clone(), late],
        &on,
    );
    assert_eq!(entry.counted.len(), 1, "{}", entry.reason);
    // Without the corrected record the failed audit still counts.
    let entry = eval(pr(1, Some(CLAUDE_PR)), &[old, audit], &on);
    assert_eq!(entry.kind, HelpKind::Review);
    assert!(
        entry.reason.contains("a review failed its audit"),
        "{}",
        entry.reason
    );
}

#[test]
fn a_caller_whose_review_does_not_count_gets_no_second_review_and_a_note() {
    let on = rules(true, Some(1));
    let notes = [review("mkinney", "Agent: cx-1 · mkinney")];
    let one = || pr(1, Some(CLAUDE_PR));
    assert_eq!(eval_for("cx-1", one(), &notes, &on), None);
    // A different agent still gets the review.
    let other = eval_for("cx-2", one(), &notes, &on).expect("an entry");
    assert_eq!(other.kind, HelpKind::Review);

    let collaborators = ["mkinney".to_string()];
    let note = |agent: &str, notes: &[Note], rules: &DigestRules| {
        let caller = CallerIdentity {
            agent: Some(agent.into()),
            account: None,
        };
        caller_record_note(&one(), notes, &collaborators, &caller, rules)
    };
    let text = note("cx-1", &notes, &on).expect("a note");
    assert!(
        text.contains("#1 by cx-1 names no known vendor")
            && text.contains("`Agent: cx-1 · <vendor>`"),
        "{text}"
    );
    assert_eq!(note("cx-2", &notes, &on), None);
    assert_eq!(note("cx-1", &notes, &rules(false, None)), None);
    // A corrected record ends the note.
    let fixed = [notes[0].clone(), review("mkinney", "Agent: cx-1 · Codex")];
    assert_eq!(note("cx-1", &fixed, &on), None);
}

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

#[test]
fn a_pr_with_no_agent_line_and_a_review_of_its_account_gets_a_note() {
    let notes = [review("qsmits", "Agent: q-rev · Codex")];
    let note = own_account_note(&pr(7, None), &notes).expect("a note");
    assert!(note.contains("#7 has no Agent: line"), "{note}");
    assert!(
        note.contains("a review from that account does not count"),
        "{note}"
    );
    // With an Agent: line, or with a review of a different account: no note.
    assert_eq!(own_account_note(&pr(7, Some(CLAUDE_PR)), &notes), None);
    let other = [review("mkinney", "Agent: m-rev · Codex")];
    assert_eq!(own_account_note(&pr(7, None), &other), None);
}
