//! Tests of conditions 4 and 5 and of the train rules of `coor digest --riders` (NeoTech/agent-swarm#535): the quick gate record, the gate run, the two reviews of a P1 PR, the audit of a safety PR, the maintainer line, the base, a red main and a stacked PR.

use super::tests::{fails, gate_line, note, push, review, rider, with, word, HEAD, OTHER};
use super::*;

#[test]
fn condition_4_the_quick_gate_is_green_on_the_head() {
    let none = "4 no quick gate record read as green at head";
    let body =
        |text: String| move |f: &mut Facts| f.pr.body = format!("Agent: w1 · mkinney\n{text}");
    assert_eq!(with(body(String::new())), [none]);
    assert_eq!(with(body(gate_line(OTHER))), [none]);
    assert_eq!(
        with(body(gate_line(HEAD).replace("0 failed", "1 failed"))),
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
    // A record in a comment: of an agent with no counted review of the head.
    let comment = |agent: &'static str| {
        move |f: &mut Facts| {
            f.pr.body = "Agent: w1 · mkinney".into();
            let text = format!("Agent: {agent} · mkinney\n{}", gate_line(HEAD));
            push(f, note("mkinney", text, "u/gate", 200));
        }
    };
    assert_eq!(with(comment("w1")), Vec::<String>::new());
    assert_eq!(with(comment("w9")), Vec::<String>::new());
    assert_eq!(with(comment("r1")), [none]);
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
            f.runs = vec![GateRun {
                path: ".github/workflows/pr-test.yml".into(),
                title,
                status: "completed".into(),
                conclusion: conclusion.into(),
            }];
        }
    };
    assert_eq!(
        with(run(format!("pr-test #20 {HEAD}"), "success")),
        Vec::<String>::new()
    );
    let none = ["4 no quick gate record read as green at head"];
    assert_eq!(with(run(format!("pr-test #20 {HEAD}"), "failure")), none);
    assert_eq!(with(run(format!("pr-test #20 {OTHER}"), "success")), none);
    assert_eq!(with(run(format!("pr-test #21 {HEAD}"), "success")), none);
    let other_workflow = with(|f| {
        run(format!("pr-test #20 {HEAD}"), "success")(f);
        f.runs[0].path = ".github/workflows/other.yml".into();
    });
    assert_eq!(other_workflow, none);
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
    let none = ["5 safety PR: no review audit at head"];
    for reason in [Reason::SafetyPath, Reason::SafetyWord, Reason::SafetyUnread] {
        assert_eq!(with(|f| f.reasons = vec![reason]), none);
    }
    let audit = |head: &'static str, agent: &'static str| {
        move |f: &mut Facts| {
            f.reasons = vec![Reason::SafetyPath];
            let text =
                format!("<!-- review-audit: {head} -->\nAgent: {agent} · mkinney\naudit table");
            push(f, note("mkinney", text, "u/audit", 200));
        }
    };
    assert_eq!(with(audit(HEAD, "a1")), Vec::<String>::new());
    assert_eq!(with(audit(OTHER, "a1")), none);
    assert_eq!(with(audit(HEAD, "r1")), none, "the agent of the review");
    assert_eq!(with(audit(HEAD, "w1")), none, "the author agent");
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
}
