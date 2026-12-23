//! Tests of the review findings, the first-line marker, the maintainer's decision and the reviewed mark of `coor digest` (NeoTech/agent-swarm#351, independent review of PR #354).

use super::*;
use crate::digest_render::POST_MARKER;
use crate::digest_rules::camcraft;

const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";
const OLD: &str = "85a1a6c7ed4bb7e9a3a7b6e1c3c87e3fbd11a0d2";
const CLEAN: &str = "0 BLOCKER, 0 SHOULD-FIX, 0 NIT";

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
        head_ref_name: "issue/5795-label".into(),
        mergeable: "MERGEABLE".into(),
        labels: vec!["P3".into()],
        created_at: 1000,
        updated_at: 1000,
        last_commit_at: None,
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

/// NeoTech/agent-swarm#572: an example of a line is not his word.
#[test]
fn a_maintainer_line_in_a_code_block_or_a_quote_is_not_his_word() {
    let line = format!("Maintainer: #5831 · {HEAD} · merge · \"yes\" · 2026-12-06");
    for body in [
        format!("Write this line:\n```\n{line}\n```\n"),
        format!("~~~text\n{line}\n~~~"),
        format!("> {line}"),
        format!("- step\n  ```\n  {line}\n  ```"),
        // A fence that opens a list item (review of PR #574).
        format!("- ~~~text\n  {line}\n  ~~~"),
        format!("1. ```\n   {line}\n   ```"),
        // A fence at the left edge after a list fence opens a new block
        // (third review of PR #574).
        format!("- ~~~\n  example\n~~~\n{line}\n~~~"),
        // A tab after a list mark goes to the next tab stop (fourth review
        // of PR #574).
        format!("-\t~~~\n    {line}\n    ~~~"),
        format!("1.\t~~~text\n    {line}\n    ~~~"),
        // An indented code block is an example (fifth review of PR #574).
        format!("Example:\n\n    {line}"),
        format!("\t{line}"),
    ] {
        assert_eq!(
            eval(pr(), &[note("NeoTech", &body, 1)]).word,
            Word::None,
            "{body}"
        );
    }
    let after = format!("```\nexample\n```\n{line}");
    assert_eq!(eval(pr(), &[note("NeoTech", &after, 1)]).word, Word::Merge);
    // A list fence with no end ends with its list item: a newer hold after
    // the list is his word (third review of PR #574).
    let hold = format!("- ~~~text\n  example\n\nMaintainer: #5831 · {HEAD} · hold for the cut");
    let notes = [note("NeoTech", &line, 1), note("NeoTech", &hold, 2)];
    assert_eq!(
        eval(pr(), &notes).word,
        Word::ForHead("hold for the cut".into())
    );
    // A fence with 4 columns of indent is indented code: it opens no block,
    // so the newer hold after it is his word (fifth review of PR #574).
    let hold = format!("    ~~~\n\nMaintainer: #5831 · {HEAD} · hold for the cut");
    let notes = [note("NeoTech", &line, 1), note("NeoTech", &hold, 2)];
    assert_eq!(
        eval(pr(), &notes).word,
        Word::ForHead("hold for the cut".into())
    );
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
    let e = eval(
        pr(),
        &[review(HEAD, "r1", "0 BLOCKER, 2 SHOULD-FIX, 0 NIT", 1)],
    );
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
        findings("BLOCKER: x.rs:1 - x.\nFindings: 2 BLOCKER, 0 SHOULD-FIX, 0 NIT"),
        Findings {
            blockers: 2,
            should_fix: 0,
            unreadable: false,
            not_built: false,
            unclear: false,
        }
    );
    // Not the canonical line: bold label, plural tag, text after the counts.
    assert!(findings("**BLOCKER**: x.\n**Findings:** 2 BLOCKERS").unreadable);
    assert!(findings("Findings: 0 BLOCKER, 0 SHOULD-FIX, 3 NIT. No BLOCKER.").unreadable);
}

#[test]
fn only_the_findings_line_gives_the_counts() {
    // NeoTech/Camcraft#5702 review 6208181570: an issue number ends a
    // BLOCKER line, and the next line starts with `BLOCKER:`.
    let text = "Needs changes before merge.\n\
        Findings: 2 BLOCKER, 0 SHOULD-FIX, 0 NIT (1 inline, 1 in this body).\n\
        BLOCKER: crates/app/src/operation/generate.rs:1094 - posts without a warning; #5781.\n\
        BLOCKER: PR body - add `Process change: yes`.\n\
        The new finding #5781 does not add a Fixes/Refs link.";
    // Its counts line has a free text in parentheses: not canonical, held.
    let found = findings(text);
    assert!(found.unreadable && found.stops_count(), "{found:?}");
    let probe = findings(
        "Findings: 1 BLOCKER, 0 SHOULD-FIX, 0 NIT.\nBLOCKER: a.rs:1 - x; #5781.\nBLOCKER: b",
    );
    assert_eq!((probe.blockers, probe.unreadable), (1, false));
    // A `#` number on the counts line itself is not a count either.
    assert!(findings("Findings: #5781 BLOCKER").unreadable);
}

#[test]
fn a_clean_delta_review_that_quotes_old_counts_is_counted() {
    let body = format!(
        "<!-- pr-reviewer: {HEAD} -->\nAgent: r1 · qsmits\n\
         The earlier review found 2 BLOCKER, 5 SHOULD-FIX, 3 NIT. Each is fixed.\n\
         > Findings: 2 BLOCKER, 5 SHOULD-FIX, 3 NIT.\n\
         ```text\nFindings: 4 BLOCKER\n```\n\
         | 1 | BLOCKER: the lease leaks | fixed |\n\
         The changes requested in the earlier review are done.\n\
         Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT.\nReady to merge\n"
    );
    let e = eval(pr(), &[note("qsmits", &body, 1)]);
    assert_eq!(e.counted.len(), 1, "{:?}", e.missing);
    assert!(e.reviewed(), "{:?}", e.missing);
    // A delta review's own `New findings:` line gives its counts.
    let delta = findings("Earlier: 2 BLOCKER.\nNew findings: 0 BLOCKER, 1 SHOULD-FIX, 1 NIT.");
    assert_eq!(
        (delta.blockers, delta.should_fix, delta.unreadable),
        (0, 1, false)
    );
}

#[test]
fn changes_requested_counts_only_on_the_verdict_line() {
    let prose = "The changes requested in the earlier review are done.\n\
                 Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT\nVerdict: clean";
    assert!(!findings(prose).any());
    assert!(!has_blocker(prose));
    for verdict in [
        "Verdict: **changes requested**",
        "Needs changes before merge.",
        "Status: changes requested",
        "1. Verdict — needs changes",
    ] {
        let text = format!("Findings: 0 BLOCKER, 1 SHOULD-FIX, 0 NIT\n{verdict}");
        assert_eq!(findings(&text).blockers, 1, "{verdict}");
        assert!(has_blocker(&text), "{verdict}");
    }
}

#[test]
fn a_review_without_a_findings_line_fails_closed() {
    let body = format!("<!-- pr-reviewer: {HEAD} -->\nAgent: r1 · qsmits\nLooks good to me.\n");
    let e = eval(pr(), &[note("qsmits", &body, 1)]);
    assert!(e.counted.is_empty());
    assert!(!e.reviewed());
    assert_eq!(
        e.missing,
        vec![
            "findings open at c0bc61782fc9: findings unreadable https://x/n/1".to_string(),
            "reviews 0/1".to_string()
        ]
    );
    assert!(has_blocker("Findings: none"));
}

#[test]
fn old_head_findings_end_only_with_a_later_clean_review_of_the_head() {
    let request = review(OLD, "r2", "1 BLOCKER, 0 SHOULD-FIX, 0 NIT", 5);
    let later = review(HEAD, "r1", CLEAN, 9);
    assert!(eval(pr(), &[request.clone(), later]).reviewed());
    let earlier = review(HEAD, "r1", CLEAN, 1);
    assert!(!eval(pr(), &[earlier, request]).reviewed());
    // On the same head, a later clean review does not end the request.
    let same = review(HEAD, "r2", "1 BLOCKER, 0 SHOULD-FIX, 0 NIT", 5);
    let clean = review(HEAD, "r1", CLEAN, 9);
    assert!(!eval(pr(), &[same, clean]).reviewed());
}

#[test]
fn findings_of_a_non_collaborator_are_data() {
    let mut drive_by = review(HEAD, "x", "3 BLOCKER, 0 SHOULD-FIX, 0 NIT", 2);
    drive_by.author = "drive-by".into();
    let e = eval(pr(), &[review(HEAD, "r1", CLEAN, 1), drive_by]);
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
    let clean = [review(HEAD, "r1", CLEAN, 1)];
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
