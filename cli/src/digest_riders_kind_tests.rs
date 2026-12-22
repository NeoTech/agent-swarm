//! Tests of conditions 4 and 5 and of the train rules of `coor digest --riders` (NeoTech/agent-swarm#535): the quick gate record, the gate run, the two reviews of a P1 PR, the audit of a safety PR, the maintainer line, the base, a red main and a stacked PR.

use super::tests::{
    audit, fails, gate_line, note, push, review, rider, with, word, HEAD, OTHER, PASS,
};
use super::*;

#[test]
fn condition_4_the_quick_gate_is_green_on_the_head() {
    let none = "4 no quick gate record read as green at head";
    let body =
        |text: String| move |f: &mut Facts| f.pr.body = format!("Agent: w1 · mkinney\n{text}");
    assert_eq!(with(body(String::new())), [none]);
    assert_eq!(with(body(gate_line(OTHER))), [none]);
    assert_eq!(
        with(body(gate_line(HEAD).replace(", 0 failed", ", 1 failed"))),
        [none]
    );
    assert_eq!(
        with(body(format!("{}; site tests SKIPPED", gate_line(HEAD)))),
        [none]
    );
    assert_eq!(with(body(format!("> {}", gate_line(HEAD)))), [none]);
    // No Agent: line in the body: no record, and a review of the author's
    // own account is not counted.
    assert_eq!(
        with(|f| f.pr.body = gate_line(HEAD)),
        ["2 reviews 0/1 at head", none]
    );
    // A record in a comment counts only from the author agent, on the
    // account of the author. A takeover record is not read.
    let comment = |account: &'static str, agent: &'static str| {
        move |f: &mut Facts| {
            f.pr.body = "Agent: w1 · mkinney".into();
            let text = format!("Agent: {agent} · mkinney\n{}", gate_line(HEAD));
            push(f, note(account, text, "u/gate", 200));
        }
    };
    assert_eq!(with(comment("mkinney", "w1")), Vec::<String>::new());
    assert_eq!(with(comment("mkinney", "w9")), [none]);
    assert_eq!(with(comment("mkinney", "r1")), [none]);
    assert_eq!(with(comment("NeoTech", "w1")), [none]);
    // A red row in the table of the record, and a plan to run the gate.
    let table = format!(
        "head {HEAD}\n\n| Step | Result |\n|---|---|\n| `cargo xtask gate quick` | ok |\n| site tests | FAIL |"
    );
    assert_eq!(with(body(table)), [none]);
    let plan = format!("I will run `cargo xtask gate quick` on {HEAD} until it is ok");
    assert_eq!(with(body(plan)), [none]);
    let swapped = gate_line(HEAD).replace("12 steps ok, 0 failed", "passed 0, failed 3");
    assert_eq!(with(body(swapped)), [none]);
    assert_eq!(
        with(|f| f.pr.author = "outsider".into())[0],
        "4 outside PR: no quick gate record counts"
    );
}

#[test]
fn condition_4_a_green_run_of_the_gate_workflow_for_the_head_counts() {
    let run = |title: String, conclusion: &'static str| {
        move |f: &mut Facts| {
            f.pr.body = "Agent: w1 · mkinney".into();
            f.runs = vec![gate_run(&title, conclusion)];
        }
    };
    assert_eq!(
        with(run(format!("pr-test #20 {HEAD}"), "success")),
        Vec::<String>::new()
    );
    let none = ["4 no quick gate record read as green at head"];
    assert_eq!(with(run(format!("pr-test #20 {OTHER}"), "success")), none);
    assert_eq!(with(run(format!("pr-test #21 {HEAD}"), "success")), none);
    let other_workflow = with(|f| {
        run(format!("pr-test #20 {HEAD}"), "success")(f);
        f.runs[0].path = ".github/workflows/other.yml".into();
    });
    assert_eq!(other_workflow, none);
}

fn gate_run(title: &str, conclusion: &str) -> GateRun {
    GateRun {
        path: ".github/workflows/pr-test.yml".into(),
        title: title.into(),
        status: "completed".into(),
        conclusion: conclusion.into(),
        branch: "main".into(),
        event: "workflow_dispatch".into(),
    }
}

#[test]
fn condition_4_a_run_counts_only_from_the_workflow_file_of_the_base_branch() {
    let none = ["4 no quick gate record read as green at head"];
    let title = format!("pr-test #20 {HEAD}");
    // A run that was started from a branch can use a changed workflow file.
    for (branch, event) in [
        ("issue/20-x", "workflow_dispatch"),
        ("", "workflow_dispatch"),
        ("Main", "workflow_dispatch"),
        ("main", "push"),
        ("main", "pull_request_target"),
        ("main", ""),
    ] {
        let got = with(|f| {
            f.pr.body = "Agent: w1 · mkinney".into();
            let mut run = gate_run(&title, "success");
            run.branch = branch.into();
            run.event = event.into();
            f.runs = vec![run];
        });
        assert_eq!(got, none, "{branch} {event}");
    }
}

#[test]
fn condition_4_a_red_run_for_the_head_wins_against_each_green_record() {
    let red = ["4 a quick gate run at head is not green"];
    let title = format!("pr-test #20 {HEAD}");
    for conclusion in ["failure", "cancelled", "timed_out", ""] {
        // Next to a green run of the same head, in each order, and next to
        // the green record of the author agent in the PR body.
        for green_first in [true, false] {
            let got = with(|f| {
                f.runs = vec![gate_run(&title, "success"), gate_run(&title, conclusion)];
                if !green_first {
                    f.runs.reverse();
                }
            });
            assert_eq!(got, red, "{conclusion} {green_first}");
        }
    }
    // A red run from a different branch is red too.
    let branch = with(|f| {
        let mut run = gate_run(&title, "failure");
        run.branch = "issue/20-x".into();
        f.runs = vec![run];
    });
    assert_eq!(branch, red);
    // A red run of a different head or PR, and a run that is not completed,
    // do not hold the record of the author agent.
    for (title, status) in [
        (format!("pr-test #20 {OTHER}"), "completed"),
        (format!("pr-test #21 {HEAD}"), "completed"),
        (title.clone(), "in_progress"),
    ] {
        let got = with(|f| {
            let mut run = gate_run(&title, "failure");
            run.status = status.into();
            f.runs = vec![run];
        });
        assert_eq!(got, Vec::<String>::new(), "{title} {status}");
    }
}

#[test]
fn condition_4_a_p1_pr_needs_two_counted_reviews_of_different_agents() {
    let one = with(|f| f.reasons = vec![Reason::P1]);
    assert_eq!(one, ["4 P1: reviews 1/2 at head"]);
    let same = with(|f| {
        f.reasons = vec![Reason::P1];
        let mut second = review(HEAD, "r1", 200);
        second.url = "u/r1b".into();
        push(f, second);
    });
    assert_eq!(same, ["4 P1: reviews 1/2 at head"]);
    let two = with(|f| {
        f.reasons = vec![Reason::P1, Reason::SafetyPath];
        push(f, review(HEAD, "r2", 200));
    });
    assert_eq!(two, Vec::<String>::new(), "two reviews need no audit");
}

#[test]
fn condition_5_a_safety_pr_needs_an_audit_of_the_head() {
    let none = ["5 safety floor: no review audit at head"];
    for reason in [Reason::SafetyPath, Reason::SafetyWord, Reason::SafetyUnread] {
        assert_eq!(with(|f| f.reasons = vec![reason]), none);
    }
    // A path under the safety floor with no hit in the two safety tests.
    for path in ["crates/geometry/src/x.rs", "crates/motion/src/a.rs"] {
        assert_eq!(
            with(|f| f.pr.files = vec![path.to_string()]),
            none,
            "{path}"
        );
    }
    let tests_only = with(|f| f.pr.files = vec!["crates/geometry/tests/x.rs".into()]);
    assert_eq!(tests_only, Vec::<String>::new());
    let audited_path = with(|f| {
        f.pr.files = vec!["crates/geometry/src/x.rs".into()];
        push(f, audit(HEAD, "a1", PASS));
    });
    assert_eq!(audited_path, Vec::<String>::new());
    let safety = |head: &'static str, agent: &'static str| {
        move |f: &mut Facts| {
            f.reasons = vec![Reason::SafetyPath];
            push(f, audit(head, agent, PASS));
        }
    };
    assert_eq!(with(safety(HEAD, "a1")), Vec::<String>::new());
    assert_eq!(with(safety(OTHER, "a1")), none);
    assert_eq!(with(safety(HEAD, "r1")), none, "the agent of the review");
    assert_eq!(with(safety(HEAD, "w1")), none, "the author agent");
}

#[test]
fn an_audit_that_is_not_read_as_a_pass_does_not_count_and_drops_the_review() {
    let none = "5 safety floor: no review audit at head".to_string();
    for (result, what) in [
        (
            "Findings: 1 BLOCKER, 0 SHOULD-FIX, 0 NIT",
            "1 BLOCKER, 0 SHOULD-FIX",
        ),
        (
            "Findings: 0 BLOCKER, 2 SHOULD-FIX, 0 NIT",
            "0 BLOCKER, 2 SHOULD-FIX",
        ),
        ("audit table", "findings unreadable"),
        (
            "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT\nVerdict: FAIL",
            "verdict fail or pre-check",
        ),
        (
            "**Verdict:** the review is a Pre-Check\n\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT",
            "verdict fail or pre-check",
        ),
        (
            "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT\nVerdict: not clean",
            "findings unreadable",
        ),
        (
            "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT\nVerdict: needs rework",
            "1 BLOCKER, 0 SHOULD-FIX",
        ),
    ] {
        let dropped = format!("2 review audit not read as a pass: {what} u/audit");
        // On a safety PR the audit is no audit, and the review is dropped.
        let got = with(|f| {
            f.reasons = vec![Reason::SafetyPath];
            push(f, audit(HEAD, "a1", result));
        });
        assert_eq!(got, [dropped.clone(), none.clone()], "{result}");
        // A PR of the normal level loses its counted review too.
        let got = with(|f| push(f, audit(HEAD, "a1", result)));
        assert_eq!(got, std::slice::from_ref(&dropped), "{result}");
        // A later audit that passes does not end it, and an audit that a
        // different account edited still holds.
        let got = with(|f| {
            push(f, audit(HEAD, "a1", result));
            let mut later = audit(HEAD, "a2", PASS);
            (later.url, later.at) = ("u/later".into(), 300);
            push(f, later);
            let edits = f.edits.get_or_insert_with(Edits::default);
            edits.known = ["u/r1", "u/audit", "u/later"].map(String::from).into();
            edits.by_other.insert("u/audit".into());
        });
        assert_eq!(got, [dropped], "{result}");
    }
    // An audit of a different head, and a record of an account with no
    // push access, drop nothing.
    assert_eq!(
        with(|f| push(f, audit(OTHER, "a1", "audit table"))),
        Vec::<String>::new()
    );
    let outside = with(|f| {
        let mut record = audit(HEAD, "a1", "audit table");
        record.author = "outsider".into();
        push(f, record);
    });
    assert_eq!(outside, Vec::<String>::new());
}

#[test]
fn condition_5_a_merge_that_waits_needs_his_line_for_the_head() {
    let waits = |f: &mut Facts| {
        f.pr.files = vec![".github/workflows/a.yml".into()];
        f.reasons = vec![Reason::MaintainerPath];
    };
    let none = "5 no Maintainer: merge line for the head (maintainer-path)";
    assert_eq!(with(waits), [none]);
    for (head, decision, want) in [
        (HEAD, "merge", None),
        (HEAD, "rework first", Some(none.to_string())),
        (
            OTHER,
            "merge",
            Some(format!("{none}; his line is for old head 4ebf175a3540")),
        ),
    ] {
        let mut f = rider();
        waits(&mut f);
        push(&mut f, word(head, decision));
        assert_eq!(fails(f), want.into_iter().collect::<Vec<_>>(), "{decision}");
    }
    assert_eq!(
        with(|f| f.reasons = vec![Reason::Process]),
        ["5 no Maintainer: merge line for the head (process)"]
    );
    let lock = with(|f| f.pr.files = vec!["Cargo.lock".into(), "crates/ui/build.rs".into()]);
    assert_eq!(
        lock,
        ["5 no Maintainer: merge line for the head (path Cargo.lock)"]
    );
    // A dependency edit with no lock change: each `Cargo.toml`.
    for path in ["Cargo.toml", "crates/ui/Cargo.toml"] {
        assert_eq!(
            with(|f| f.pr.files = vec![path.to_string()]),
            ["5 no Maintainer: merge line for the head (path Cargo.toml)"],
            "{path}"
        );
    }
    // The old path of a renamed file is in the file list too.
    let renamed = with(|f| f.pr.files = vec!["docs/x.txt".into(), "scripts/gate.sh".into()]);
    assert_eq!(
        renamed,
        ["5 no Maintainer: merge line for the head (path scripts/)"]
    );
    // A line of a different account is data.
    let mut f = rider();
    waits(&mut f);
    let mut quote = word(HEAD, "merge");
    quote.author = "mkinney".into();
    push(&mut f, quote);
    assert_eq!(fails(f), [none]);
}

#[test]
fn the_train_rules_base_red_main_and_a_stacked_pr() {
    assert_eq!(
        with(|f| f.base = "side/kernel".into()),
        ["ride base side/kernel is not main"]
    );
    assert_eq!(with(|f| f.base = String::new()), ["ride base  is not main"]);
    assert_eq!(
        with(|f| f.red_main = Some(7)),
        ["ride fix of a red main (#7)"]
    );
    assert_eq!(
        with(|f| f.parents = vec![(11, Some("MERGED".into()))]),
        Vec::<String>::new()
    );
    let open = with(|f| {
        f.parents = vec![
            (11, Some("MERGED".into())),
            (12, Some("OPEN".into())),
            (13, None),
        ]
    });
    assert_eq!(
        open,
        [
            "ride stacked on #12 (open)",
            "ride stacked on #13 (not read)"
        ]
    );
    assert_eq!(
        with(|f| f.stacked_unread = true),
        ["ride stacked: the parent is not read"]
    );
}

/// #594: only a `BLOCKER` holds a merge (Camcraft docs/process/review.md).
/// A second review of the head with only `SHOULD-FIX` findings does not
/// fail the rider; findings that cannot be read still do.
#[test]
fn a_review_with_only_should_fix_findings_does_not_fail_a_rider() {
    let second = |line: &str| {
        let body = format!("<!-- pr-reviewer: {HEAD} -->\nAgent: r2 · mkinney\n{line}");
        with(|f| push(f, note("mkinney", body, "u/r2", 200)))
    };
    // NeoTech/Camcraft#8204 review 6464486206.
    let should_fix = second("Findings: 0 BLOCKER, 1 SHOULD-FIX, 1 NIT (inline).");
    assert!(should_fix.is_empty(), "{should_fix:?}");
    // NeoTech/Camcraft#7998 review 6467081908.
    let remark = second("Findings: 0 BLOCKER, 0 SHOULD-FIX, 1 NIT (in this body)");
    assert!(remark.is_empty(), "{remark:?}");
    assert_eq!(
        second("Findings: none"),
        ["2 findings open at c0bc61782fc9: findings unreadable u/r2"]
    );
    assert_eq!(
        second("Not built - needs a maintainer look"),
        ["2 not built - maintainer look at c0bc61782fc9 u/r2"]
    );
}
