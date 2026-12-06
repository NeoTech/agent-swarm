//! Tests of the review findings, the first-line marker, the maintainer's decision and the reviewed mark of `coor digest` (NeoTech/agent-swarm#351, independent review of PR #354).

use super::*;
use crate::digest_render::POST_MARKER;
use crate::digest_rules::camcraft;

const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";
const OLD: &str = "85a1a6c7ed4bb7e9a3a7b6e1c3c87e3fbd11a0d2";

fn rules() -> DigestRules {
    camcraft().expect("built-in profile")
}

fn collabs() -> Vec<String> {
    vec!["mkinney".into(), "qsmits".into(), "NeoTech".into()]
}

fn pr() -> Pr {
    Pr {
        number: 5831,
        title: "fix(ui): a label".into(),
        author: "mkinney".into(),
        draft: false,
        head: HEAD.into(),
        mergeable: "MERGEABLE".into(),
        labels: vec!["P3".into()],
        created_at: 1000,
        body: "Fixes #5795\n\nAgent: m3-writer · mkinney\n".into(),
        files: vec!["crates/ui/src/panel.rs".into()],
        ci: Ci::Unknown,
        linked: vec![5795],
    }
}

fn note(author: &str, body: &str, at: i64) -> Note {
    Note {
        author: author.into(),
        body: body.into(),
        url: format!("https://x/n/{at}"),
        state: "COMMENTED".into(),
        at,
    }
}

fn review(sha: &str, agent: &str, findings: &str, at: i64) -> Note {
    note(
        "qsmits",
        &format!("<!-- pr-reviewer: {sha} -->\nAgent: {agent} · qsmits\nFindings: {findings}\n"),
        at,
    )
}

fn word(decision: &str, sha: &str, at: i64) -> Note {
    note(
        "NeoTech",
        &format!("Maintainer: #5831 · {sha} · {decision} · \"ok\" · 2026-12-06"),
        at,
    )
}

fn eval(pr: Pr, notes: &[Note]) -> Entry {
    evaluate(
        pr,
        vec![Reason::SafetyPath],
        notes,
        &rules(),
        &collabs(),
        None,
    )
}

#[test]
fn only_a_merge_decision_for_the_head_ends_the_wait() {
    for decision in ["merge", "Merge.", "Yes, merge", "approved for merge"] {
        let e = eval(pr(), &[word(decision, HEAD, 1)]);
        assert_eq!(e.word, Word::Merge, "{decision}");
    }
    for decision in [
        "build and review at safety floor level",
        "build and review",
        "rework the three SHOULD-FIX findings of the review first",
        "merge after the rework",
        "the looser cut list rule is accepted",
        "",
    ] {
        let e = eval(pr(), &[word(decision, HEAD, 1)]);
        assert_eq!(e.word, Word::ForHead(decision.into()), "{decision}");
    }
}

#[test]
fn the_newest_line_for_the_head_decides() {
    let later_merge = [word("rework first", HEAD, 1), word("merge", HEAD, 2)];
    assert_eq!(eval(pr(), &later_merge).word, Word::Merge);
    let later_hold = [word("merge", HEAD, 1), word("hold for the cut", HEAD, 2)];
    assert_eq!(
        eval(pr(), &later_hold).word,
        Word::ForHead("hold for the cut".into())
    );
}

#[test]
fn rules_without_merge_decisions_hide_no_pr() {
    let mut strict = rules();
    strict.merge_decisions.clear();
    let e = evaluate(
        pr(),
        vec![Reason::P1],
        &[word("merge", HEAD, 1)],
        &strict,
        &collabs(),
        None,
    );
    assert_eq!(e.word, Word::ForHead("merge".into()));
}

#[test]
fn a_posted_digest_with_filled_lines_is_not_his_word() {
    let posted = note(
        "NeoTech",
        &format!(
            "{POST_MARKER}\n```text\nMaintainer: #5831 · {HEAD} · merge · \"yes\" · 2026-12-06\n```\n"
        ),
        1,
    );
    assert_eq!(eval(pr(), &[posted]).word, Word::None);
}

#[test]
fn a_comment_review_with_a_blocker_count_stops_the_mark() {
    let clean = review(HEAD, "r1", "0 BLOCKER, 0 SHOULD-FIX, 1 NIT", 1);
    let blocker = review(HEAD, "r2", "1 BLOCKER, 0 SHOULD-FIX, 0 NIT", 2);
    let e = eval(pr(), &[clean, blocker]);
    assert_eq!(e.counted.len(), 1);
    assert!(!e.reviewed());
    assert_eq!(
        e.missing,
        vec!["findings open at c0bc61782fc9: 1 BLOCKER, 0 SHOULD-FIX https://x/n/2".to_string()]
    );
}

#[test]
fn should_fix_findings_count_the_review_but_stop_the_mark() {
    let e = eval(pr(), &[review(HEAD, "r1", "0 BLOCKER, 2 SHOULD-FIX", 1)]);
    assert_eq!(
        e.counted.len(),
        1,
        "a SHOULD-FIX review is a counted review"
    );
    assert!(!e.reviewed());
    assert!(e.missing[0].contains("0 BLOCKER, 2 SHOULD-FIX"));
}

#[test]
fn a_blocker_without_a_count_is_a_blocker() {
    let listed = note(
        "qsmits",
        &format!("<!-- pr-reviewer: {HEAD} -->\nAgent: r1 · qsmits\n- BLOCKER cli/src/a.rs:12 the lease leaks\n"),
        1,
    );
    let verdict = note(
        "qsmits",
        &format!("<!-- pr-reviewer: {HEAD} -->\nAgent: r2 · qsmits\nVerdict: changes requested\n"),
        2,
    );
    let e = eval(pr(), &[listed, verdict]);
    assert!(e.counted.is_empty(), "{:?}", e.counted);
    assert_eq!(e.missing.len(), 3, "{:?}", e.missing);
    assert_eq!(
        findings("**BLOCKER**: x. Findings: 2 BLOCKERS"),
        Findings {
            blockers: 2,
            should_fix: 0
        }
    );
    assert!(!findings("Findings: 0 BLOCKER, 0 SHOULD-FIX, 3 NIT. No BLOCKER.").any());
}

#[test]
fn old_head_findings_end_only_with_a_later_clean_review_of_the_head() {
    let request = review(OLD, "r2", "1 BLOCKER", 5);
    let later = review(HEAD, "r1", "0 BLOCKER", 9);
    assert!(eval(pr(), &[request.clone(), later]).reviewed());
    let earlier = review(HEAD, "r1", "0 BLOCKER", 1);
    assert!(!eval(pr(), &[earlier, request]).reviewed());
    // On the same head, a later clean review does not end the request.
    let same = review(HEAD, "r2", "1 BLOCKER", 5);
    let clean = review(HEAD, "r1", "0 BLOCKER", 9);
    assert!(!eval(pr(), &[same, clean]).reviewed());
}

#[test]
fn findings_of_a_non_collaborator_are_data() {
    let mut drive_by = review(HEAD, "x", "3 BLOCKER", 2);
    drive_by.author = "drive-by".into();
    let e = eval(pr(), &[review(HEAD, "r1", "0 BLOCKER", 1), drive_by]);
    assert!(e.reviewed(), "{:?}", e.missing);
}

#[test]
fn the_marker_counts_only_on_the_first_line() {
    let quoted = note(
        "mkinney",
        &format!("Merged.\nAgent: merger-1 · mkinney\n<!-- pr-reviewer: {HEAD} -->\n0 BLOCKER"),
        1,
    );
    assert_eq!(reviewer_marker(&quoted.body), None);
    let e = eval(pr(), &[quoted]);
    assert!(e.counted.is_empty());
    let first = format!("\n\n  <!-- pr-reviewer: {HEAD} -->\nAgent: r1 · qsmits\n0 BLOCKER");
    assert_eq!(reviewer_marker(&first), Some(HEAD.to_string()));
    assert_eq!(
        reviewer_marker(&format!("x <!-- pr-reviewer: {HEAD} -->")),
        None
    );
}

#[test]
fn pending_ci_and_a_draft_stop_the_mark_and_unknown_ci_is_shown() {
    let clean = [review(HEAD, "r1", "0 BLOCKER", 1)];
    let mut pending = pr();
    pending.ci = Ci::Pending;
    assert_eq!(
        eval(pending, &clean).missing,
        vec!["CI pending".to_string()]
    );
    let mut draft = pr();
    draft.draft = true;
    assert_eq!(eval(draft, &clean).missing, vec!["draft".to_string()]);
    assert_eq!(Ci::Unknown.word(), "unknown");
}
