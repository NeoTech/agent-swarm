//! Tests of the conditions of `coor digest --riders` (NeoTech/agent-swarm#535): merge loop conditions 1 to 3, pass and fail, the records that a different account edited, and each fact that was not read. Conditions 4 and 5 are in digest_riders_kind_tests.rs.

use super::*;
use crate::digest_eval::Ci;
use crate::digest_rules;

pub(super) const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";
pub(super) const OTHER: &str = "4ebf175a35401abf12ab6e18f33db3a894ecf3af";

pub(super) fn gate_line(head: &str) -> String {
    format!("Quick gate: `cargo xtask gate quick --base origin/main` on head {head}: 12 steps ok, 0 failed")
}

pub(super) fn note(author: &str, body: String, url: &str, at: i64) -> Note {
    Note {
        author: author.into(),
        body,
        url: url.into(),
        state: "COMMENTED".into(),
        at,
    }
}

pub(super) fn review(head: &str, agent: &str, at: i64) -> Note {
    let body = format!("<!-- pr-reviewer: {head} -->\nAgent: {agent} · mkinney\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT");
    note("mkinney", body, &format!("u/{agent}"), at)
}

/// The findings line of an audit that passes.
pub(super) const PASS: &str = "Findings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT";

/// An audit of a head by an agent of `mkinney`, with its result text.
pub(super) fn audit(head: &str, agent: &str, result: &str) -> Note {
    let body = format!("<!-- review-audit: {head} -->\nAgent: {agent} · mkinney\n{result}");
    note("mkinney", body, "u/audit", 200)
}

pub(super) fn word(head: &str, decision: &str) -> Note {
    let body = format!("Maintainer: #20 · {head} · {decision} · \"ok\" · 2026-12-06");
    note("NeoTech", body, "u/word", 900)
}

fn event(label: &str, added: bool, actor: &str, at: i64) -> LabelEvent {
    LabelEvent {
        label: label.into(),
        added,
        actor: actor.into(),
        at,
    }
}

/// A PR that passes each condition: one clean review of the head, and a
/// green quick gate line for the head in the PR body.
pub(super) fn rider() -> Facts {
    Facts {
        pr: Pr {
            number: 20,
            title: "fix: a".into(),
            author: "mkinney".into(),
            draft: false,
            head: HEAD.into(),
            head_ref_name: "issue/20-a".into(),
            mergeable: "MERGEABLE".into(),
            labels: Vec::new(),
            created_at: 0,
            updated_at: 0,
            last_commit_at: None,
            body: format!("Agent: w1 · mkinney\n{}", gate_line(HEAD)),
            files: vec!["docs/a.md".into()],
            ci: Ci::Unknown,
            linked: Vec::new(),
        },
        state: "OPEN".into(),
        base: "main".into(),
        reasons: Vec::new(),
        files_read: true,
        notes: Some(vec![review(HEAD, "r1", 100)]),
        edits: Some(Edits::default()),
        events: Some(Vec::new()),
        runs: Vec::new(),
        runs_unread: false,
        p1_unread: false,
        parents: Vec::new(),
        stacked_unread: false,
        red_main: None,
    }
}

/// The failed conditions as `<condition> <reason>` lines. Each note counts
/// as listed by GitHub, unless the test gave its own edit facts.
pub(super) fn fails(mut f: Facts) -> Vec<String> {
    let rules = digest_rules::camcraft().expect("profile");
    let riders = rules.riders.clone().expect("riders table");
    if let (Some(notes), Some(edits)) = (&f.notes, &mut f.edits) {
        if edits.known.is_empty() {
            edits.known = notes.iter().map(|n| n.url.clone()).collect();
        }
    }
    let collaborators = vec!["mkinney".to_string(), "NeoTech".to_string()];
    let ctx = Ctx {
        rules: &rules,
        riders: &riders,
        collaborators: &collaborators,
    };
    check(&f, &ctx)
        .into_iter()
        .map(|fail| format!("{} {}", fail.condition, fail.reason))
        .collect()
}

pub(super) fn with(change: impl FnOnce(&mut Facts)) -> Vec<String> {
    let mut f = rider();
    change(&mut f);
    fails(f)
}

pub(super) fn push(f: &mut Facts, note: Note) {
    f.notes.get_or_insert_with(Vec::new).push(note);
}

const NEEDS_WORD: &str =
    "5 no Maintainer: merge line for the head (hold label removed by the maintainer account)";

#[test]
fn a_pr_that_passes_each_condition_is_a_rider() {
    assert_eq!(fails(rider()), Vec::<String>::new());
}

#[test]
fn condition_1_open_not_a_draft_mergeable() {
    assert_eq!(with(|f| f.pr.draft = true), ["1 draft"]);
    assert_eq!(with(|f| f.state = "CLOSED".into()), ["1 not open"]);
    assert_eq!(with(|f| f.state = String::new()), ["1 not open"]);
    assert_eq!(
        with(|f| f.pr.mergeable = "CONFLICTING".into()),
        ["1 conflicting"]
    );
    assert_eq!(
        with(|f| f.pr.mergeable = "UNKNOWN".into()),
        ["1 mergeable unknown"]
    );
    assert_eq!(with(|f| f.pr.head = "abc".into())[0], "1 head not read");
}

#[test]
fn condition_2_a_counted_clean_review_of_the_head() {
    let none = with(|f| f.notes = Some(Vec::new()));
    assert_eq!(none, ["2 reviews 0/1 at head"]);
    let old = with(|f| f.notes = Some(vec![review(OTHER, "r1", 100)]));
    assert_eq!(old, ["2 reviews 0/1 at head (reviewed at 4ebf175a3540)"]);
    // The author agent's own review does not count.
    let own = with(|f| f.notes = Some(vec![review(HEAD, "w1", 100)]));
    assert_eq!(own, ["2 reviews 0/1 at head"]);
    let request = with(|f| {
        let mut change = note("NeoTech", "no".into(), "u/cr", 200);
        change.state = "CHANGES_REQUESTED".into();
        push(f, change);
    });
    assert_eq!(request, ["2 change request open"]);
    let finding = with(|f| {
        let body = format!("<!-- pr-reviewer: {HEAD} -->\nAgent: r2 · mkinney\nFindings: 1 BLOCKER, 0 SHOULD-FIX, 0 NIT");
        push(f, note("mkinney", body, "u/r2", 200));
    });
    assert_eq!(
        finding,
        ["2 findings open at c0bc61782fc9: 1 BLOCKER, 0 SHOULD-FIX u/r2"]
    );
}

#[test]
fn a_record_that_a_different_account_edited_or_that_github_did_not_list_does_not_count() {
    let edited = with(|f| {
        let edits = f.edits.get_or_insert_with(Edits::default);
        edits.known.insert("u/r1".into());
        edits.by_other.insert("u/r1".into());
    });
    assert_eq!(edited, ["2 reviews 0/1 at head"]);
    let unlisted = with(|f| {
        f.edits
            .get_or_insert_with(Edits::default)
            .known
            .insert("u/else".into());
    });
    assert_eq!(unlisted, ["2 reviews 0/1 at head"]);
    // An edited finding still holds.
    let finding = with(|f| {
        let body = format!("<!-- pr-reviewer: {HEAD} -->\nAgent: r2 · mkinney\nFindings: 1 BLOCKER, 0 SHOULD-FIX, 0 NIT");
        push(f, note("mkinney", body, "u/r2", 200));
        let edits = f.edits.get_or_insert_with(Edits::default);
        edits.known = ["u/r1", "u/r2"].iter().map(|u| u.to_string()).collect();
        edits.by_other.insert("u/r2".into());
    });
    assert_eq!(
        finding,
        ["2 findings open at c0bc61782fc9: 1 BLOCKER, 0 SHOULD-FIX u/r2"]
    );
}

#[test]
fn facts_that_were_not_read_fail_closed() {
    let unread = ["2 reviews and comments not read"];
    assert_eq!(with(|f| f.notes = None), unread);
    assert_eq!(with(|f| f.edits = None), unread);
    assert_eq!(with(|f| f.events = None), ["3 label events not read"]);
    assert_eq!(with(|f| f.files_read = false), ["5 file list not read"]);
    let both = with(|f| {
        f.notes = None;
        f.base = "side/x".into();
    });
    assert_eq!(
        both,
        [
            "2 reviews and comments not read",
            "ride base side/x is not main"
        ]
    );
}

#[test]
fn condition_3_no_hold_label() {
    for label in [
        "needs-rework",
        "needs-maintainer",
        "held-for-merge",
        "conflicts",
    ] {
        let got = with(|f| f.pr.labels = vec![label.to_string()]);
        assert_eq!(got, [format!("3 label {label}")]);
    }
    assert_eq!(
        with(|f| f.pr.labels = vec!["clean-head".into()]),
        Vec::<String>::new()
    );
}

#[test]
fn condition_3_a_removal_of_needs_maintainer_counts_only_from_the_maintainer_account() {
    let events = |actor: &'static str| {
        move |f: &mut Facts| {
            f.events = Some(vec![
                event("needs-maintainer", true, "mkinney", 10),
                event("needs-maintainer", false, actor, 20),
            ])
        }
    };
    assert_eq!(
        with(events("mkinney")),
        ["3 removal of needs-maintainer by mkinney is void"]
    );
    assert_eq!(with(events("NeoTech")), [NEEDS_WORD]);
    let mut f = rider();
    events("NeoTech")(&mut f);
    push(&mut f, word(HEAD, "merge"));
    assert_eq!(fails(f), Vec::<String>::new());
    // A removal that is not the last event of the label is not read. The
    // label was set again after it: it holds, also when the PR list (read
    // before the events) does not show it.
    let again = with(|f| {
        f.events = Some(vec![
            event("needs-maintainer", false, "mkinney", 10),
            event("needs-maintainer", true, "mkinney", 20),
        ])
    });
    assert_eq!(
        again,
        ["3 label needs-maintainer (added after the PR list)"]
    );
}

#[test]
fn condition_3_a_removal_of_held_for_merge_needs_its_setter_or_the_maintainer() {
    let held = |setter: &'static str, remover: &'static str| {
        move |f: &mut Facts| {
            f.events = Some(vec![
                event("held-for-merge", true, setter, 150),
                event("held-for-merge", false, remover, 300),
            ])
        }
    };
    let void = "3 removal of held-for-merge by mkinney is void";
    assert_eq!(with(held("mkinney", "mkinney")), [void]);
    let release = |account: &str, agent: &str, at: i64| {
        note(
            account,
            format!("Agent: {agent} · mkinney\nheld-for-merge: each PR has its review."),
            "u/rel",
            at,
        )
    };
    let mut f = rider();
    held("mkinney", "mkinney")(&mut f);
    push(&mut f, release("mkinney", "w1", 310));
    assert_eq!(fails(f), Vec::<String>::new());
    // A comment of a different agent or account, or from before the removal:
    // the comment that set the label (at 155) is not its removal record.
    for (account, agent, at) in [
        ("mkinney", "w2", 310),
        ("NeoTech", "w1", 310),
        ("mkinney", "w1", 155),
        ("mkinney", "w1", 299),
    ] {
        let mut f = rider();
        held("mkinney", "mkinney")(&mut f);
        push(&mut f, release(account, agent, at));
        assert_eq!(fails(f), [void], "{account} {agent} {at}");
    }
    // An account that did not set the label removed it.
    let mut f = rider();
    held("mkinney", "qsmits")(&mut f);
    push(&mut f, release("mkinney", "w1", 155));
    push(&mut f, release("mkinney", "w1", 310));
    assert_eq!(fails(f), ["3 removal of held-for-merge by qsmits is void"]);
    // The maintainer set it: the comment of the author agent is not enough,
    // also with his merge line for the head.
    let mut f = rider();
    held("NeoTech", "mkinney")(&mut f);
    push(&mut f, release("mkinney", "w1", 310));
    push(&mut f, word(HEAD, "merge"));
    assert_eq!(fails(f), [void]);
    // No event that set it was read.
    let unset = with(|f| f.events = Some(vec![event("held-for-merge", false, "mkinney", 300)]));
    assert_eq!(unset, [void]);
}

#[test]
fn condition_3_a_removal_by_the_maintainer_needs_his_line_newer_than_the_hold() {
    let held = |setter: &'static str, remover: &'static str| {
        move |f: &mut Facts| {
            f.events = Some(vec![
                event("held-for-merge", true, setter, 150),
                event("held-for-merge", false, remover, 300),
            ])
        }
    };
    assert_eq!(with(held("mkinney", "NeoTech")), [NEEDS_WORD]);
    for (setter, at, want) in [
        ("NeoTech", 900, None),
        ("mkinney", 900, None),
        ("NeoTech", 100, Some(NEEDS_WORD)),
    ] {
        let mut f = rider();
        held(setter, "NeoTech")(&mut f);
        let mut line = word(HEAD, "merge");
        line.at = at;
        push(&mut f, line);
        assert_eq!(fails(f), want.into_iter().collect::<Vec<_>>(), "{at}");
    }
    // An old merge line and a newer one in a code block: the example does
    // not make the word newer than the hold (NeoTech/agent-swarm#572).
    let mut f = rider();
    held("NeoTech", "NeoTech")(&mut f);
    let mut old = word(HEAD, "merge");
    old.at = 100;
    push(&mut f, old);
    let mut example = word(HEAD, "merge");
    example.body = format!("```\n{}\n```", example.body);
    example.url = "u/example".into();
    example.at = 900;
    push(&mut f, example);
    assert_eq!(fails(f), [NEEDS_WORD]);
    // A merge line that is older than the hold lifts no removal of a
    // different account.
    let mut f = rider();
    held("mkinney", "mkinney")(&mut f);
    let mut line = word(HEAD, "merge");
    line.at = 100;
    push(&mut f, line);
    assert_eq!(fails(f), ["3 removal of held-for-merge by mkinney is void"]);
}

#[test]
fn a_pr_body_that_a_different_account_edited_gives_no_author_agent() {
    let edited = |f: &mut Facts| f.edits.get_or_insert_with(Edits::default).body_by_other = true;
    let got = with(edited);
    assert_eq!(
        got,
        [
            "2 author agent not read: a different account edited the PR body",
            "4 no quick gate record read as green at head"
        ]
    );
    // The audit and the removal record need the author agent too.
    let got = with(|f| {
        edited(f);
        f.reasons = vec![Reason::SafetyPath];
        push(f, audit(HEAD, "a1", PASS));
        f.events = Some(vec![
            event("held-for-merge", true, "mkinney", 150),
            event("held-for-merge", false, "mkinney", 300),
        ]);
        let text = "Agent: w1 · mkinney\nheld-for-merge: each PR has its review.";
        push(f, note("mkinney", text.into(), "u/rel", 310));
    });
    assert!(
        got.contains(&"3 removal of held-for-merge by mkinney is void".to_string())
            && got.contains(&"5 safety floor: no review audit at head".to_string()),
        "{got:?}"
    );
}
