//! Tests of the text readers of `coor digest --riders` (NeoTech/agent-swarm#535): the quick gate record (a result line, its counts, its table or paragraph, a plan), the audit marker, the parents of a stacked PR and the links of workflow runs.

use super::*;
use crate::digest_rules;

const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";
const OTHER: &str = "4ebf175a35401abf12ab6e18f33db3a894ecf3af";
const CMD: &str = "`cargo xtask gate quick --base origin/main`";

fn riders() -> RiderRules {
    digest_rules::camcraft()
        .expect("profile")
        .riders
        .expect("riders table")
}

#[test]
fn a_gate_line_is_green_only_with_the_command_a_result_and_no_red_word() {
    let rules = riders();
    let green = |line: &str| gate_line_green(line, HEAD, &rules);
    for ok in [
        format!("| {CMD} | 148 / 148 ok (19.3 min) | 0 failed, 0 stalled |"),
        format!("- Quick gate: {CMD} on head {HEAD}: **green**"),
        format!("{CMD}: 12 steps ok, 0 failed, 0 stalled, 7.9 min"),
        format!("{CMD}: passed 12, failed 0"),
        format!("{CMD}: passed: 12, failed: 0, skipped=0"),
    ] {
        assert!(green(&ok), "{ok}");
    }
    for red in [
        format!("{CMD}: 12 steps"),
        // No green word: `0 failed` alone is not a result.
        format!("{CMD}: 12 steps, 0 failed"),
        format!("{CMD}: 12 steps ok, 2 failed"),
        format!("{CMD}: ok, failed"),
        format!("{CMD}: 43 of 43 planned steps ok, 0 failed. Exit 2: one step was not planned"),
        format!("{CMD}: 441 ok, 0 failed. Site tests: SKIPPED"),
        format!("{CMD} on head {OTHER}: 12 steps ok, 0 failed"),
        "all steps ok, 0 failed".to_string(),
        format!("Not run locally: {CMD}, ok"),
    ] {
        assert!(!green(&red), "{red}");
    }
}

#[test]
fn each_count_belongs_to_the_word_next_to_it() {
    let rules = riders();
    let green = |line: &str| gate_line_green(line, HEAD, &rules);
    for red in [
        // The 0 is the count of `passed`, and the 3 is the count of `failed`.
        format!("{CMD}: passed 0, failed 3"),
        format!("{CMD}: ok, passed 0, failed: 3"),
        format!("{CMD}: ok, failed=3"),
        // A number on each side of a red word: in doubt, not green.
        format!("{CMD}: ok 0 failed 3 stalled"),
        // Zero passed is not a pass.
        format!("{CMD}: passed 0, failed 0"),
        format!("{CMD}: 0 passed"),
        // A count that is too long to read is not 0.
        format!("{CMD}: ok, 99999999999999999999999 failed"),
    ] {
        assert!(!green(&red), "{red}");
    }
}

#[test]
fn a_plan_to_run_the_gate_is_not_a_record() {
    let rules = riders();
    for plan in [
        format!("I will run {CMD} on {HEAD} until it is ok"),
        format!("{CMD} on {HEAD} should be ok"),
        format!("TODO: {CMD} on {HEAD}, then ok"),
        format!("Merge when {CMD} on {HEAD} is green"),
    ] {
        assert!(!gate_line_green(&plan, HEAD, &rules), "{plan}");
        assert!(!has_gate_record(&plan, HEAD, &rules), "{plan}");
    }
}

#[test]
fn a_red_line_of_the_same_table_or_paragraph_makes_the_record_not_green() {
    let rules = riders();
    let record = |text: &str| has_gate_record(&format!("head {HEAD}\n\n{text}"), HEAD, &rules);
    let row = format!("| {CMD} | ok |");
    assert!(record(&format!(
        "| Step | Result |\n|---|---|\n{row}\n| clippy | ok, 0 warnings |"
    )));
    assert!(!record(&format!(
        "| Step | Result |\n|---|---|\n{row}\n| site tests | FAIL |"
    )));
    assert!(!record(&format!("| site tests | 2 failed |\n{row}")));
    assert!(!record(&format!(
        "| site tests | SKIPPED |\n{row}\n| clippy | ok |"
    )));
    let line = format!("- {CMD}: 12 steps ok, 0 failed");
    assert!(record(&format!("{line}\n- clippy: ok")));
    assert!(!record(&format!("{line}\n- site tests: not run")));
    assert!(!record(&format!("- site tests: 1 failed\n{line}")));
    // A different paragraph or table is not this record.
    assert!(record(&format!(
        "{line}\n\nNot exercised: the heavy lanes."
    )));
    assert!(record(&format!("| mutation | red: 4 failed |\n\n{row}")));
}

#[test]
fn a_record_names_the_head() {
    let rules = riders();
    let line = format!("{CMD}: 12 steps ok, 0 failed");
    assert!(!has_gate_record(&line, HEAD, &rules));
    assert!(has_gate_record(
        &format!("head {HEAD}\n\n{line}"),
        HEAD,
        &rules
    ));
    let both = format!("old {OTHER}\n\n{CMD} on {HEAD}: ok, 0 failed");
    assert!(has_gate_record(&both, HEAD, &rules));
    let heads = format!("heads {HEAD} {OTHER}\n\n{line}");
    assert!(!has_gate_record(&heads, HEAD, &rules));
    let fenced = format!("head {HEAD}\n```\n{line}\n```");
    assert!(!has_gate_record(&fenced, HEAD, &rules));
    // The inner fences do not end the outer block.
    for (outer, inner) in [("~~~", "```"), ("````", "```"), ("```", "~~~")] {
        let nested =
            format!("head {HEAD}\n\n{outer}\n{inner}\nx\n{inner}\n\n{line}\n{inner}\n{outer}");
        assert!(!has_gate_record(&nested, HEAD, &rules), "{nested}");
        let after = format!("{nested}\n\n{line}");
        assert!(has_gate_record(&after, HEAD, &rules), "{after}");
    }
    let quoted = format!("head {HEAD}\n\n> {line}");
    assert!(!has_gate_record(&quoted, HEAD, &rules));
    let no_command = RiderRules {
        gate_command: None,
        ..rules
    };
    let text = format!("head {HEAD}\n\n{line}");
    assert!(!has_gate_record(&text, HEAD, &no_command));
}

/// NeoTech/agent-swarm#572: a head that only a quote or a code block names
/// is not the head of the record.
#[test]
fn a_quoted_head_is_not_the_head_of_the_record() {
    let rules = riders();
    let line = format!("{CMD}: 12 steps ok, 0 failed");
    for text in [
        format!("> head {HEAD}\n\n{line}"),
        format!("```\nhead {HEAD}\n```\n\n{line}"),
        format!("> head {HEAD}\n\n{CMD} passed on bbbbbbbb"),
        // An indented code block (review of PR #574).
        format!("    head {HEAD}\n\n{line}"),
        format!("\thead {HEAD}\n\n{line}"),
        // A quote in a list item (second review of PR #574).
        format!("- > head {HEAD}\n\n{line}"),
        format!("1. > head {HEAD}\n\n{line}"),
        // An indented code block in a list item (third review of PR #574).
        format!("-     head {HEAD}\n\n{line}"),
        format!("2.      head {HEAD}\n\n{line}"),
    ] {
        assert!(!has_gate_record(&text, HEAD, &rules), "{text}");
    }
    // A text whose blocks are not clear is no record (#616).
    for text in [
        format!("- ~~~\n  x\n  ~~~\n\nhead {HEAD}\n\n{line}"),
        format!("head {HEAD}\n\n{line}\n<!--\nold\n-->"),
    ] {
        assert!(!has_gate_record(&text, HEAD, &rules), "{text}");
    }
    assert!(has_gate_record(
        &format!("```\nx\n```\nhead {HEAD}\n\n{line}"),
        HEAD,
        &rules
    ));
    // A different full commit id in a quote still makes the head unsure.
    let other = format!("head {HEAD}\n\n> old {OTHER}\n\n{line}");
    assert!(!has_gate_record(&other, HEAD, &rules));
}

/// NeoTech/agent-swarm#572: a gate line that names a different commit by a
/// short id is the record of that commit.
#[test]
fn a_short_id_of_a_different_commit_stops_the_record() {
    let rules = riders();
    let record = |line: &str| has_gate_record(&format!("head {HEAD}\n\n{line}"), HEAD, &rules);
    for old in [
        format!("{CMD} passed on bbbbbbbb"),
        format!("{CMD} on deadbeef1234: passed"),
        format!("{CMD} at head 1234567: 12 steps ok, 0 failed"),
    ] {
        assert!(!record(&old), "{old}");
    }
    let short = HEAD.get(..10).unwrap_or(HEAD);
    for ok in [
        format!("{CMD} on {short}: passed"),
        // The number of a run is not a commit id.
        format!("{CMD}, run quick-20261222-100617: 12 steps ok, 0 failed"),
        // The line names the full head: the short id is the base.
        format!("{CMD} (main 3c857306c4) on {HEAD}: 12 steps ok, 0 failed"),
    ] {
        assert!(record(&ok), "{ok}");
    }
}

#[test]
fn the_parents_of_a_stacked_pr_are_read_or_not_read() {
    let parents = |body: &str| stacked_parents(body, "stacked");
    assert_eq!(
        parents("Stacked on #12, and stacked on #7.\nstacked on #12"),
        (vec![12, 7], false)
    );
    for body in [
        "stacked on PR #12",
        "Stacked on top of #12.",
        "This PR is STACKED on NeoTech/Camcraft#12",
        "- stacked on top of PR #12 (merge that first)",
    ] {
        assert_eq!(parents(body), (vec![12], false), "{body}");
    }
    // The word with no parent on its line: the parent is not read.
    for body in [
        "stacked on main",
        "stacked on the branch of the pocket PR\n#12",
        "A stacked PR.",
        "stacked on #x",
    ] {
        assert_eq!(parents(body), (Vec::new(), true), "{body}");
    }
    // Each number of the sentence is a parent (NeoTech/agent-swarm#572).
    for body in [
        "Stacked on #12 and #13",
        "stacked on #12, #13",
        "Stacked on #12 and #13. Fixes #572",
        // A period in a link is not the end of the sentence (second review
        // of PR #574).
        "Stacked on [#12](../pull/12) and #13",
        "stacked on #12 (see docs/process/issues.md) and #13",
    ] {
        assert_eq!(parents(body), (vec![12, 13], false), "{body}");
    }
    assert_eq!(parents("stacked on #12\nstacked"), (vec![12], true));
    assert_eq!(parents("Fixes #12"), (Vec::new(), false));
    assert_eq!(stacked_parents("stacked on #12", ""), (Vec::new(), false));
}

#[test]
fn an_audit_passes_only_with_clean_findings_and_no_failed_verdict() {
    let clean = "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT";
    let verdict = Some("verdict fail or pre-check".to_string());
    for pass in [
        clean.to_string(),
        format!("Verdict: pass\n{clean}"),
        // Not a verdict line, a quote and a code block.
        format!("Pinning test: 3 passed, 0 failed\n{clean}"),
        format!("> Verdict: FAIL\n{clean}"),
        format!("```\nVerdict: fail\n```\n{clean}"),
    ] {
        assert_eq!(audit_not_passed(&pass), None, "{pass}");
    }
    for fail in [
        "Verdict: FAIL",
        "verdict - the review Fails the audit",
        "- **Verdict:** pre-check from now",
        "## Result: Pre-Check",
        "Status: failed",
        "Verdict: PRECHECK",
        // A number list mark (NeoTech/agent-swarm#572).
        "1. Verdict: FAIL",
        "2) **Verdict:** FAIL",
        "- 3. Result: pre-check",
        // Nested list marks (second review of PR #574).
        "+ 1. Verdict: FAIL",
        "1. 1. Verdict: FAIL",
        "+ Verdict: FAIL",
    ] {
        let text = format!("{clean}\n{fail}");
        assert_eq!(audit_not_passed(&text), verdict, "{fail}");
    }
    // A tab in the marks or a fence that is not at the left edge makes the
    // blocks unclear (#616): no clean findings, and the fail still counts.
    let unclear = Some("findings unreadable (unclear Markdown blocks)".to_string());
    for fail in [
        // A tab after the list mark (review of PR #574).
        "1.\tVerdict: FAIL",
        "2)\t**Verdict:** FAIL",
        "-\tVerdict: FAIL",
        // A fence in a list item that a deeper fence ends.
        "- ~~~text\n  example\n    ~~~\n\nVerdict: FAIL",
        // A list fence with no end ends with its list item (third review
        // of PR #574).
        "- ~~~text\n  example\n\nVerdict: FAIL",
        "- ~~~\n  example\n- Verdict: FAIL",
        // A fence on a list continuation line (fourth review of PR #574).
        "- step\n  ~~~\n  example\n    ~~~\n\nVerdict: FAIL",
        // A fence with 4 columns of indent is indented code, not a fence
        // (fifth review of PR #574).
        "\n    ~~~\n\nVerdict: FAIL",
        "- step\n\n      ~~~\n\n  Verdict: FAIL",
        // The fail line in a block of an unclear text still counts.
        "- ~~~\n  Verdict: FAIL\n  ~~~",
    ] {
        let text = format!("{clean}\n{fail}");
        assert_eq!(audit_not_passed(&text), unclear, "{fail}");
        assert!(
            own_lines(&text).iter().any(|line| verdict_fails(line)),
            "{fail}"
        );
    }
    assert_eq!(
        audit_not_passed("Verdict: pass").as_deref(),
        Some("findings unreadable")
    );
    // The findings line of an example with inner fences is not a result.
    let example = format!("~~~\n```\nx\n```\n{clean}\n~~~");
    assert_eq!(
        audit_not_passed(&example).as_deref(),
        Some("findings unreadable")
    );
}

#[test]
fn markers_and_run_links_are_read_strictly() {
    let audit = format!("\n<!-- review-audit: {HEAD} -->\ntable");
    assert_eq!(marker_head(&audit, "review-audit").as_deref(), Some(HEAD));
    assert_eq!(marker_head(&audit, "pr-reviewer"), None);
    assert_eq!(marker_head(&format!("text\n{audit}"), "review-audit"), None);
    assert_eq!(
        marker_head("<!-- review-audit: abc -->", "review-audit"),
        None
    );
    let text = "https://github.com/o/r/actions/runs/77/job/1 https://github.com/x/y/actions/runs/5";
    assert_eq!(run_ids(text, "o/r"), [77]);
}
