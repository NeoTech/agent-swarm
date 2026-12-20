//! Tests of the wait reasons, counted reviews, maintainer's word, ready mark and order of `coor digest` (NeoTech/agent-swarm#351).

use std::collections::HashMap;

use super::*;
use crate::digest_github::linked_issues;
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
        head_ref_name: "issue/5795-label".into(),
        mergeable: "MERGEABLE".into(),
        labels: vec!["merge-ready".into(), "P3".into()],
        created_at: 1000,
        updated_at: 1000,
        last_commit_at: None,
        body: "Fixes #5795\n\nAgent: m3-writer · mkinney\n".into(),
        files: vec!["crates/ui/src/panel.rs".into()],
        ci: Ci::Unknown,
        linked: vec![5795],
    }
}

fn reasons_of(pr: &Pr, diff: DiffCheck) -> Vec<Reason> {
    reasons(pr, &rules(), &HashMap::new(), &collabs(), diff)
}

fn review(sha: &str, agent: &str) -> Note {
    Note {
        author: "mkinney".into(),
        body: format!("<!-- pr-reviewer: {sha} -->\nAgent: {agent} · mkinney\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT\nReady to merge"),
        url: format!("https://github.com/NeoTech/Camcraft/pull/5831#review-{agent}"),
        state: String::new(),
        at: 0,
    }
}

fn word_note(author: &str, sha: &str) -> Note {
    Note {
        author: author.into(),
        body: format!("Maintainer: #5831 · {sha} · merge · \"ok\" · 2026-12-06"),
        url: "u".into(),
        state: String::new(),
        at: 0,
    }
}

fn eval(pr: Pr, reasons: Vec<Reason>, notes: &[Note]) -> Entry {
    evaluate(pr, reasons, notes, &rules(), &collabs(), Some(2))
}

#[test]
fn a_plain_collaborator_pr_does_not_wait() {
    assert!(reasons_of(&pr(), DiffCheck::Clean).is_empty());
}

#[test]
fn p1_waits_by_its_label_or_by_a_linked_p1_issue() {
    let mut labelled = pr();
    labelled.labels.push("P1".into());
    assert_eq!(reasons_of(&labelled, DiffCheck::Clean), vec![Reason::P1]);
    let issues = HashMap::from([(5795, vec!["P1".to_string(), "bug".to_string()])]);
    let found = reasons(&pr(), &rules(), &issues, &collabs(), DiffCheck::Clean);
    assert_eq!(found, vec![Reason::P1]);
}

#[test]
fn a_safety_path_waits() {
    let mut p = pr();
    p.files
        .push("crates/motion/src/machining3d/floor_levels.rs".into());
    assert!(safety_path_hit(&p, &rules()));
    assert_eq!(reasons_of(&p, DiffCheck::Skipped), vec![Reason::SafetyPath]);
    let mut post = pr();
    post.files = vec!["assets/posts/fanuc.lua".into()];
    assert_eq!(
        reasons_of(&post, DiffCheck::Skipped),
        vec![Reason::SafetyPath]
    );
    let mut near = pr();
    near.files = vec!["crates/motionless/src/lib.rs".into()];
    assert!(!safety_path_hit(&near, &rules()));
}

#[test]
fn a_safety_word_in_a_changed_line_or_hunk_header_waits() {
    let words = rules().safety_words;
    assert!(diff_hits(
        "@@ -1,3 +1,4 @@ fn check_gouge()\n context\n",
        &words
    ));
    assert!(diff_hits("+    let hit = Collision::new();\n", &words));
    assert!(diff_hits("-// collides with the clamp\n", &words));
    assert!(!diff_hits(" context line with gouge\n+other\n", &words));
    assert_eq!(reasons_of(&pr(), DiffCheck::Hit), vec![Reason::SafetyWord]);
}

#[test]
fn an_unread_diff_counts_as_a_safety_pr() {
    assert_eq!(
        reasons_of(&pr(), DiffCheck::Failed),
        vec![Reason::SafetyUnread]
    );
}

#[test]
fn a_github_folder_change_waits() {
    let mut p = pr();
    p.files.push(".github/workflows/post-merge.yml".into());
    assert_eq!(
        reasons_of(&p, DiffCheck::Clean),
        vec![Reason::MaintainerPath]
    );
}

#[test]
fn an_outside_author_waits() {
    let mut p = pr();
    p.author = "someone-else".into();
    assert_eq!(reasons_of(&p, DiffCheck::Clean), vec![Reason::Outside]);
    p.author = "QSMITS".into();
    assert!(reasons_of(&p, DiffCheck::Clean).is_empty());
}

#[test]
fn a_process_pr_that_loosens_a_rule_waits() {
    let mut p = pr();
    p.body.push_str("\nLoosened rules: the quick gate\n");
    assert_eq!(reasons_of(&p, DiffCheck::Clean), vec![Reason::Process]);
}

#[test]
fn the_hold_labels_wait() {
    let mut p = pr();
    p.labels.push("needs-maintainer".into());
    p.labels.push("held-for-merge".into());
    assert_eq!(
        reasons_of(&p, DiffCheck::Clean),
        vec![
            Reason::Label("needs-maintainer".into()),
            Reason::Label("held-for-merge".into())
        ]
    );
}

#[test]
fn a_clean_review_at_the_head_by_another_agent_counts() {
    let e = eval(pr(), vec![Reason::SafetyPath], &[review(HEAD, "h1-grok")]);
    assert_eq!(e.counted.len(), 1);
    assert_eq!(e.counted[0].agent, "h1-grok");
    assert!(e.reviewed());
}

#[test]
fn reviews_that_do_not_count() {
    let own = review(HEAD, "m3-writer");
    let mut outsider = review(HEAD, "x1");
    outsider.author = "drive-by".into();
    let mut blocker = review(HEAD, "x2");
    blocker.body = blocker.body.replace("0 BLOCKER", "2 BLOCKER");
    let mut changes = review(HEAD, "x3");
    changes.state = "CHANGES_REQUESTED".into();
    let mut no_agent = review(HEAD, "x4");
    no_agent.body = format!("<!-- pr-reviewer: {HEAD} -->\nclean");
    let notes = [own, outsider, blocker, changes, no_agent];
    let e = eval(pr(), vec![Reason::SafetyPath], &notes);
    assert!(e.counted.is_empty());
    assert_eq!(e.missing.len(), 3, "{:?}", e.missing);
    assert!(e.missing[0].starts_with("findings open at c0bc61782fc9: 2 BLOCKER"));
    // No Findings line: in doubt, the findings are open.
    assert!(e.missing[1].starts_with("findings open at c0bc61782fc9: findings unreadable"));
    assert_eq!(e.missing[2], "reviews 0/1");
}

#[test]
fn p1_needs_two_reviews_by_different_agents() {
    let one = [review(HEAD, "h1-grok"), review(HEAD, "h1-grok")];
    let e = eval(pr(), vec![Reason::P1], &one);
    assert_eq!((e.counted.len(), e.needed), (1, 2));
    assert!(!e.reviewed());
    let two = [review(HEAD, "h1-grok"), review(HEAD, "h2-tbob")];
    assert!(eval(pr(), vec![Reason::P1], &two).reviewed());
}

#[test]
fn a_moved_head_voids_the_review_and_the_maintainer_line() {
    let notes = [review(OLD, "h1-grok"), word_note("NeoTech", OLD)];
    let e = eval(pr(), vec![Reason::SafetyPath], &notes);
    assert!(e.counted.is_empty());
    assert_eq!(e.old_reviews, vec![OLD.to_string()]);
    assert_eq!(e.word, Word::OldHead(OLD.into()));
    assert!(!e.reviewed());
}

#[test]
fn a_maintainer_line_for_the_head_is_his_word_only_from_his_account() {
    let given = eval(pr(), vec![Reason::P1], &[word_note("neotech", HEAD)]);
    assert_eq!(given.word, Word::Merge);
    let other = eval(pr(), vec![Reason::P1], &[word_note("mkinney", HEAD)]);
    assert_eq!(other.word, Word::None);
    let mut wrong_pr = word_note("NeoTech", HEAD);
    wrong_pr.body = wrong_pr.body.replace("#5831 ", "#58310 ");
    assert_eq!(eval(pr(), vec![Reason::P1], &[wrong_pr]).word, Word::None);
}

#[test]
fn the_ready_mark_needs_each_condition_except_the_word() {
    let notes = [review(HEAD, "h1-grok")];
    let mut p = pr();
    p.labels.push("needs-maintainer".into());
    assert!(eval(p, vec![Reason::Label("needs-maintainer".into())], &notes).reviewed());
    let mut conflicting = pr();
    conflicting.mergeable = "CONFLICTING".into();
    conflicting.labels.push("conflicts".into());
    let e = eval(conflicting, vec![Reason::SafetyPath], &notes);
    assert_eq!(
        e.missing,
        vec!["conflicting".to_string(), "label conflicts".into()]
    );
    let mut red = pr();
    red.ci = Ci::Fail;
    assert_eq!(
        eval(red, vec![Reason::SafetyPath], &notes).missing,
        vec!["CI fail".to_string()]
    );
    let mut rework = pr();
    rework.labels.push("needs-rework".into());
    assert!(!eval(rework, vec![Reason::SafetyPath], &notes).reviewed());
}

#[test]
fn ready_first_then_priority_then_age() {
    let notes = [review(HEAD, "h1-grok")];
    let make = |number: u64, priority: Option<usize>, created: i64, ready: bool| {
        let mut p = pr();
        p.number = number;
        p.created_at = created;
        if !ready {
            p.mergeable = "CONFLICTING".into();
        }
        evaluate(
            p,
            vec![Reason::SafetyPath],
            &notes,
            &rules(),
            &collabs(),
            priority,
        )
    };
    let mut entries = vec![
        make(1, Some(0), 10, false),
        make(2, None, 1, true),
        make(3, Some(2), 50, true),
        make(4, Some(2), 20, true),
        make(5, Some(0), 99, true),
    ];
    sort(&mut entries);
    let order: Vec<u64> = entries.iter().map(|e| e.pr.number).collect();
    assert_eq!(order, vec![5, 4, 3, 2, 1]);
}

#[test]
fn linked_issues_and_agent_lines_are_read_from_the_text() {
    assert_eq!(
        linked_issues(
            "Fixes #12, refs #7\nCloses: #12 and #99 fixes o/r#5 Refs neotech/camcraft#3",
            "NeoTech/Camcraft"
        ),
        vec![12, 7, 3]
    );
    assert_eq!(
        agent_id("x\nAgent: h1-grok · mkinney\n"),
        Some("h1-grok".into())
    );
    assert_eq!(agent_id("Agent:  · x"), None);
    assert_eq!(reviewer_marker("<!-- pr-reviewer: abc -->"), None);
    assert!(has_blocker("Findings: 1 BLOCKER, 0 SHOULD-FIX, 0 NIT"));
    assert!(!has_blocker("Findings: 0 BLOCKER, 0 SHOULD-FIX, 3 NIT"));
    assert!(has_blocker("Findings: 0 BLOCKER, 3 NIT"));
}

#[test]
fn a_process_marker_counts_only_at_the_start_of_a_line() {
    let mut p = pr();
    p.body.push_str("\nThus no `Loosened rules:` list.\n");
    assert!(reasons_of(&p, DiffCheck::Clean).is_empty());
    p.body.push_str("\n- **Loosened rules:** the quick gate\n");
    assert_eq!(reasons_of(&p, DiffCheck::Clean), vec![Reason::Process]);
}

#[test]
fn an_open_change_request_of_a_collaborator_stops_the_ready_mark() {
    let mut request = review(OLD, "x9");
    request.author = "qsmits".into();
    request.state = "CHANGES_REQUESTED".into();
    let notes = [request.clone(), review(HEAD, "h1-grok")];
    let e = eval(pr(), vec![Reason::SafetyPath], &notes);
    assert_eq!(e.missing, vec!["change request open".to_string()]);
    let mut approve = request.clone();
    approve.state = "APPROVED".into();
    let later = [request, approve, review(HEAD, "h1-grok")];
    assert!(eval(pr(), vec![Reason::SafetyPath], &later).reviewed());
}

#[test]
fn without_an_agent_line_on_the_pr_a_review_of_the_author_account_is_its_own() {
    let mut p = pr();
    p.body = "Fixes #5795".into();
    let e = eval(
        p.clone(),
        vec![Reason::SafetyPath],
        &[review(HEAD, "h1-grok")],
    );
    assert!(e.counted.is_empty());
    let mut other = review(HEAD, "h1-grok");
    other.author = "qsmits".into();
    assert_eq!(eval(p, vec![Reason::SafetyPath], &[other]).counted.len(), 1);
}

#[test]
fn a_posted_digest_of_the_maintainer_account_is_not_his_word() {
    let digest = Note {
        author: "NeoTech".into(),
        body: format!(
            "{POST_MARKER}\n```text\n      Maintainer: #5831 · {HEAD} · <decision> · \"<his words>\" · 2026-12-06\n```\n"
        ),
        url: "u".into(),
        state: String::new(),
        at: 0,
    };
    assert_eq!(eval(pr(), vec![Reason::P1], &[digest]).word, Word::None);
    let mut template = word_note("NeoTech", HEAD);
    template.body = template.body.replace("merge", "<decision>");
    assert_eq!(eval(pr(), vec![Reason::P1], &[template]).word, Word::None);
}

#[test]
fn the_newest_maintainer_line_names_the_old_head() {
    let notes = [word_note("NeoTech", HEAD), word_note("NeoTech", OLD)];
    let mut moved = pr();
    moved.head = "1111111111111111111111111111111111111111".into();
    assert_eq!(
        eval(moved, vec![Reason::P1], &notes).word,
        Word::OldHead(OLD.into())
    );
}
