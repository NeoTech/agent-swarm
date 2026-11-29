//! Tests of the Pick on a fixed issue set: the order, the skips, the lane slots and the claim comments (NeoTech/agent-swarm#9, "a fixed issue set gives a fixed order").

use super::*;
use crate::pick_issue::parse_time;
use crate::pick_rules::PickRules;

const NOW: &str = "2026-11-29T12:00:00Z";

fn now() -> i64 {
    parse_time(NOW).unwrap()
}

fn issue(number: u64, day: u32, labels: &[&str]) -> Issue {
    Issue {
        number,
        labels: labels.iter().map(|l| l.to_string()).collect(),
        created: parse_time(&format!("2026-10-{day:02}T00:00:00Z")).unwrap(),
        comments: Vec::new(),
    }
}

fn comment(author: &str, association: &str, body: &str, at: &str) -> Comment {
    Comment { author: author.into(), association: association.into(), start: body.to_lowercase(), created: parse_time(at) }
}

fn lease(issue: u64, kind: &str, lane: Option<&str>) -> LeaseView {
    LeaseView { key: format!("issue:{issue}"), kind: kind.into(), lane: lane.map(str::to_string) }
}

fn numbers(plan: &Plan) -> Vec<u64> {
    plan.candidates.iter().map(|c| c.issue).collect()
}

/// A fixed issue set. The hand Pick by AGENTS.md "Issue Law" gives:
/// bug lane 104, 101, 103, 102, 110, 105 and enhancement lane 203, 202, 201.
fn fixed_set() -> Vec<Issue> {
    vec![
        issue(101, 5, &["bug", "P1", "source:agent", "effort:high"]),
        issue(102, 2, &["bug", "P2", "effort:high"]),
        issue(103, 9, &["bug", "P1", "source:agent", "effort:max"]),
        // A bug that a user reported comes before owed work at the same number.
        issue(104, 20, &["bug", "P1", "effort:high"]),
        // No `bug` and no `enhancement` label: the bug lane.
        issue(105, 1, &["P7", "source:agent", "effort:low"]),
        issue(106, 1, &["bug", "P1", "claimed"]),
        issue(107, 1, &["bug", "P1", "blocked"]),
        issue(108, 1, &["bug", "P1", "in-review"]),
        issue(109, 1, &["bug", "P1", "needs-research"]),
        // `enhancement` with `bug` is in the bug lane.
        issue(110, 3, &["bug", "enhancement", "P3", "effort:medium"]),
        issue(111, 1, &["bug", "P?"]),
        issue(112, 1, &["bug"]),
        issue(201, 4, &["enhancement", "P4", "source:agent", "effort:medium"]),
        // An issue that a user filed comes first in the enhancement lane, then the lower number.
        issue(202, 8, &["enhancement", "P8", "effort:max"]),
        issue(203, 9, &["enhancement", "P6", "effort:high"]),
        issue(204, 1, &["enhancement", "P4", "claimed"]),
    ]
}

#[test]
fn a_fixed_issue_set_gives_the_order_of_the_hand_pick() {
    let rules = PickRules::builtin().unwrap();
    let plan = plan(&rules, &fixed_set(), &[], &Filter::default(), now());
    assert_eq!(numbers(&plan), vec![104, 101, 103, 102, 110, 105, 203, 202, 201]);
    let first = &plan.candidates[0];
    assert_eq!((first.lane.as_str(), first.priority.as_str()), ("bug", "P1"));
    assert_eq!(plan.candidates[6].lane, "enhancement");
    // The `claimed` issues hold one slot in each lane.
    assert_eq!(plan.used, BTreeMap::from([("bug".to_string(), 1), ("enhancement".to_string(), 1)]));
    assert_eq!(plan.notes.len(), 1, "{:?}", plan.notes);
    assert!(plan.notes[0].starts_with("1 free issue(s) have no priority label"));
}

#[test]
fn the_order_of_the_input_has_no_effect() {
    let rules = PickRules::builtin().unwrap();
    let base = plan(&rules, &fixed_set(), &[], &Filter::default(), now());
    let mut set = fixed_set();
    for turn in 0..set.len() {
        set.rotate_left(1);
        if turn % 3 == 0 {
            set.reverse();
        }
        assert_eq!(plan(&rules, &set, &[], &Filter::default(), now()), base, "turn {turn}");
    }
}

#[test]
fn the_lane_and_effort_options_select_a_part() {
    let rules = PickRules::builtin().unwrap();
    let pick = |lane: Option<&str>, effort: Option<&str>| {
        let filter = Filter { lane: lane.map(str::to_string), effort: effort.map(str::to_string) };
        numbers(&plan(&rules, &fixed_set(), &[], &filter, now()))
    };
    assert_eq!(pick(Some("bug"), None), vec![104, 101, 103, 102, 110, 105]);
    assert_eq!(pick(Some("enhancement"), None), vec![203, 202, 201]);
    assert_eq!(pick(None, Some("high")), vec![104, 101, 102, 203]);
    assert_eq!(pick(Some("enhancement"), Some("max")), vec![202]);
    assert_eq!(pick(Some("bug"), Some("none")), Vec::<u64>::new());
}

#[test]
fn a_leased_issue_is_skipped_and_a_lease_without_a_lane_holds_a_slot() {
    let rules = PickRules::builtin().unwrap();
    let leases = [lease(104, "work", Some("bug")), lease(101, "work", None), lease(203, "research", None), lease(999, "work", None)];
    let mut other = vec![LeaseView { key: "review".into(), kind: "review".into(), lane: None }, LeaseView { key: "file:docs/a.md".into(), kind: "file".into(), lane: None }];
    other.extend(leases);
    let plan = plan(&rules, &fixed_set(), &other, &Filter::default(), now());
    assert_eq!(numbers(&plan), vec![103, 102, 110, 105, 202, 201]);
    // Bug lane: 106 (`claimed`) and 101 (a work lease with no lane). The broker counts 104.
    // Enhancement lane: 204 (`claimed`). A research lease holds no slot.
    assert_eq!(plan.used, BTreeMap::from([("bug".to_string(), 2), ("enhancement".to_string(), 1)]));
    // A `claimed` issue with a lane lease is counted one time, by the broker.
    let both = plan_with(&[lease(106, "work", Some("bug"))]);
    assert_eq!(both.used.get("bug"), None);
}

fn plan_with(leases: &[LeaseView]) -> Plan {
    plan(&PickRules::builtin().unwrap(), &fixed_set(), leases, &Filter::default(), now())
}

#[test]
fn two_priority_labels_are_read_by_the_lower_number_and_noted() {
    let rules = PickRules::builtin().unwrap();
    let set = vec![issue(1, 1, &["bug", "P5"]), issue(2, 2, &["bug", "P9", "P2"])];
    let plan = plan(&rules, &set, &[], &Filter::default(), now());
    assert_eq!(numbers(&plan), vec![2, 1]);
    assert_eq!(plan.candidates[0].priority, "P2");
    assert!(plan.notes[0].starts_with("1 free issue(s) have two priority labels"));
}

#[test]
fn a_tie_is_decided_by_the_age_and_then_by_the_number() {
    let rules = PickRules::builtin().unwrap();
    let set = vec![issue(9, 5, &["bug", "P3"]), issue(4, 5, &["bug", "P3"]), issue(7, 4, &["bug", "P3"])];
    assert_eq!(numbers(&plan(&rules, &set, &[], &Filter::default(), now())), vec![7, 4, 9]);
}

#[test]
fn a_live_claim_comment_of_a_contributor_holds_the_issue() {
    let rules = PickRules::builtin().unwrap();
    let claims = &rules.claims;
    let live = |comments: &[Comment]| has_live_claim(claims, comments, now());
    let recent = "2026-11-28T12:00:01Z"; // 1 second inside the 48 hours
    let old = "2026-11-27T12:00:00Z"; // exactly 48 hours: not live
    assert!(live(&[comment("sam", "NONE", "claimed: sam · plan: fix", recent)]));
    assert!(live(&[comment("sam", "CONTRIBUTOR", "/claim", recent)]));
    assert!(!live(&[comment("sam", "NONE", "claimed: sam", old)]));
    // A later comment of the claimant keeps the claim live.
    assert!(live(&[comment("sam", "NONE", "/claim", old), comment("sam", "NONE", "still on it", recent)]));
    // A comment of a different person does not.
    assert!(!live(&[comment("sam", "NONE", "/claim", old), comment("kim", "NONE", "any news?", recent)]));
    // The claimant ends the claim.
    for end in ["unclaim", "/unclaim", "claim withdrawn - no time", "releasing this claim", "the issue is free"] {
        assert!(!live(&[comment("sam", "NONE", "/claim", recent), comment("sam", "NONE", end, recent)]), "{end}");
    }
    // Only a new claim line is a claim again.
    assert!(live(&[comment("sam", "NONE", "/claim", old), comment("sam", "NONE", "/unclaim", old), comment("sam", "NONE", "claimed: again", recent)]));
    assert!(!live(&[comment("sam", "NONE", "/claim", old), comment("sam", "NONE", "/unclaim", old), comment("sam", "NONE", "thanks", recent)]));
    // An author who can set labels claims with the label, not with the comment.
    for setter in ["OWNER", "MEMBER", "COLLABORATOR"] {
        assert!(!live(&[comment("boss", setter, "claimed: m5-worker-1", recent)]), "{setter}");
    }
    // A text that only holds the word is not a claim line.
    assert!(!live(&[comment("sam", "NONE", "i think kim claimed: this", recent)]));
    // No time and no association: the safe reading is a live claim.
    let unknown = Comment { author: "".into(), association: "".into(), start: "/claim".into(), created: None };
    assert!(live(&[unknown]));
    assert!(!live(&[]));
}

#[test]
fn a_claim_comment_removes_the_issue_and_fills_a_slot() {
    let rules = PickRules::builtin().unwrap();
    let mut set = fixed_set();
    set[3].comments.push(comment("sam", "NONE", "/claim", "2026-11-29T11:00:00Z"));
    let taken = plan(&rules, &set, &[], &Filter::default(), now());
    assert_eq!(numbers(&taken)[..2], [101, 103]);
    assert_eq!(taken.used.get("bug"), Some(&2));
    // 49 hours later the claim is stale and the issue is free again.
    let later = plan(&rules, &set, &[], &Filter::default(), now() + 49 * 3600);
    assert_eq!(numbers(&later)[0], 104);
    assert_eq!(later.used.get("bug"), Some(&1));
}

#[test]
fn a_different_rules_file_changes_the_pick_with_no_code_change() {
    let text = crate::pick_rules::DEFAULT_RULES
        .replace("lane_order = [\"bug\", \"enhancement\"]", "lane_order = [\"enhancement\", \"bug\"]")
        .replace("order = [\"priority\", \"user_bug\", \"oldest\"]", "order = [\"oldest\"]")
        .replace("skip_labels = [\"claimed\", \"blocked\",", "skip_labels = [\"claimed\",");
    let rules = PickRules::parse(&text).unwrap();
    let plan = plan(&rules, &fixed_set(), &[], &Filter::default(), now());
    assert_eq!(numbers(&plan), vec![203, 202, 201, 105, 107, 102, 110, 101, 103, 104]);
}
