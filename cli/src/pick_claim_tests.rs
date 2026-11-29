//! Tests of the Pick on old claim comments, the lane merge and a changed rules file (NeoTech/agent-swarm#9).

use super::*;

#[test]
fn an_old_claim_is_decided_by_the_pull_request_and_the_branch_of_the_claimant() {
    let rules = PickRules::builtin().unwrap();
    let mut set = fixed_set();
    set[3]
        .comments
        .push(comment("sam", "NONE", "/claim", "2026-11-29T11:00:00Z"));
    // 49 hours later the comment is not a sign. The other two signs decide.
    let at_49_hours = |set: &[Issue], signs: &[(u64, Sign)]| {
        plan(
            &rules,
            set,
            &[],
            &Signs::from_iter(signs.iter().copied()),
            &Filter::default(),
            now() + 49 * 3600,
        )
    };
    let later = |signs: &[(u64, Sign)]| at_49_hours(&set, signs);
    // An open pull request of the claimant: the issue is held, and the slot is free ("until its PR is open").
    let with_pr = later(&[(104, Sign::OpenPr)]);
    assert_eq!(
        (numbers(&with_pr)[0], with_pr.used.get("bug")),
        (101, Some(&1))
    );
    assert!(with_pr
        .notes
        .iter()
        .all(|note| !note.contains("claim comment")));
    // A branch commit in the last 48 hours: the issue is held with its slot.
    let with_branch = later(&[(104, Sign::Branch)]);
    assert_eq!(
        (numbers(&with_branch)[0], with_branch.used.get("bug")),
        (101, Some(&2))
    );
    // None of the three signs: the claim is stale and the issue is free again.
    let stale = later(&[(104, Sign::Stale)]);
    assert_eq!((numbers(&stale)[0], stale.used.get("bug")), (104, Some(&1)));
    // The signs were not read: the issue is held (the safe side), with one note.
    let unread = later(&[]);
    assert_eq!(
        (numbers(&unread)[0], unread.used.get("bug")),
        (101, Some(&1))
    );
    assert!(
        unread
            .notes
            .iter()
            .any(|note| note
                .starts_with("1 issue(s) have a claim comment older than the live window")),
        "{:?}",
        unread.notes
    );
    // A sign changes nothing for a claim with a new comment or for a skipped issue.
    let live = plan(
        &rules,
        &set,
        &[],
        &Signs::from([(104, Sign::Stale)]),
        &Filter::default(),
        now(),
    );
    assert_eq!(numbers(&live)[0], 101);
    set[3].labels.push("in-review".into());
    let skipped = at_49_hours(&set, &[]);
    assert_eq!(
        (
            numbers(&skipped)[0],
            skipped.used.get("bug"),
            skipped.notes.len()
        ),
        (101, Some(&1), 1)
    );
}

#[test]
fn with_no_lane_option_the_lanes_merge_by_priority() {
    let rules = PickRules::builtin().unwrap();
    // The finding of the review of PR #38: a P7 bug must not come before a P4 enhancement.
    let set = vec![
        issue(1, 1, &["bug", "P7"]),
        issue(2, 2, &["enhancement", "P4"]),
        issue(3, 3, &["bug", "P2"]),
        issue(4, 4, &["enhancement", "P7"]),
        // At the same priority the lane that is first in `lane_order` gives its issue.
        issue(5, 9, &["bug", "P4"]),
        // The order inside a lane holds: the user-filed P9 comes before the agent-filed P1.
        issue(6, 5, &["enhancement", "P1", "source:agent"]),
        issue(7, 6, &["enhancement", "P9"]),
    ];
    let merged = plan(&rules, &set, &[], &Signs::new(), &Filter::default(), now());
    assert_eq!(numbers(&merged), vec![3, 5, 2, 1, 4, 7, 6]);
    let lanes: Vec<&str> = merged.candidates.iter().map(|c| c.lane.as_str()).collect();
    assert_eq!(
        lanes,
        [
            "bug",
            "bug",
            "enhancement",
            "bug",
            "enhancement",
            "enhancement",
            "enhancement"
        ]
    );
    // Each lane keeps its own order in the merged list.
    for lane in ["bug", "enhancement"] {
        let alone = plan(
            &rules,
            &set,
            &[],
            &Signs::new(),
            &Filter {
                lane: Some(lane.into()),
                effort: None,
            },
            now(),
        );
        let part: Vec<u64> = merged
            .candidates
            .iter()
            .filter(|c| c.lane == lane)
            .map(|c| c.issue)
            .collect();
        assert_eq!(numbers(&alone), part, "{lane}");
    }
    // `lane_order` decides only the tie.
    let text = crate::pick_rules::DEFAULT_RULES.replace(
        "lane_order = [\"bug\", \"enhancement\"]",
        "lane_order = [\"enhancement\", \"bug\"]",
    );
    let turned = plan(
        &PickRules::parse(&text).unwrap(),
        &set,
        &[],
        &Signs::new(),
        &Filter::default(),
        now(),
    );
    assert_eq!(numbers(&turned), vec![3, 2, 5, 4, 1, 7, 6]);
}

#[test]
fn a_different_rules_file_changes_the_pick_with_no_code_change() {
    let text = crate::pick_rules::DEFAULT_RULES
        .replace(
            "lane_order = [\"bug\", \"enhancement\"]",
            "lane_order = [\"enhancement\", \"bug\"]",
        )
        .replace(
            "order = [\"priority\", \"user_bug\", \"oldest\"]",
            "order = [\"oldest\"]",
        )
        .replace(
            "skip_labels = [\"claimed\", \"blocked\",",
            "skip_labels = [\"claimed\",",
        );
    let rules = PickRules::parse(&text).unwrap();
    let plan = plan(
        &rules,
        &fixed_set(),
        &[],
        &Signs::new(),
        &Filter::default(),
        now(),
    );
    assert_eq!(
        numbers(&plan),
        vec![203, 105, 107, 102, 110, 101, 103, 104, 202, 201]
    );
}
