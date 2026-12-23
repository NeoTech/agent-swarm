//! The front of the order of `coor digest --help-wanted` (NeoTech/agent-swarm#588): the fix of a red main, then the release list, before the priority; rules from NeoTech/Camcraft docs/process/merge.md ("Red main hold") and docs/process/release.md ("The cut list").

use std::collections::{HashMap, HashSet};

use crate::digest_eval::{has_label, Pr};
use crate::digest_help_fix::is_called_fix;
use crate::digest_rules::DigestRules;

/// What puts a PR in front of the priority order. The order of the
/// variants is the order of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Front {
    /// A comment of an open red-main issue calls the PR its fix.
    RedMainFix,
    /// The PR, or an open issue that it links, has a release list label.
    ReleaseList,
    #[default]
    None,
}

impl Front {
    /// The text in front of the reason of an entry.
    pub fn prefix(self) -> &'static str {
        match self {
            Front::RedMainFix => "fix of a red main; ",
            Front::ReleaseList => "release list; ",
            Front::None => "",
        }
    }
}

/// The front class of a PR. `red` has the open red-main issues, each with
/// the text of its comments. Only a comment that calls the PR the fix makes
/// it the fix (crate::digest_help_fix, #590): a `Fixes #N` line in the PR body does not (Camcraft, "Red main
/// hold"). `issue_labels` has the labels of each issue that was read, open
/// or closed; `open` has the numbers of the open ones. Only an open issue
/// puts its PR on the release list.
pub fn front(
    pr: &Pr,
    rules: &DigestRules,
    issue_labels: &HashMap<u64, Vec<String>>,
    open: &HashSet<u64>,
    red: &[(u64, String)],
) -> Front {
    if red.iter().any(|(_, text)| is_called_fix(text, pr.number)) {
        return Front::RedMainFix;
    }
    let on_list = rules.release_labels.iter().any(|label| {
        has_label(pr, label)
            || pr.linked.iter().filter(|n| open.contains(n)).any(|issue| {
                issue_labels
                    .get(issue)
                    .is_some_and(|names| names.iter().any(|name| name.eq_ignore_ascii_case(label)))
            })
    });
    if on_list {
        Front::ReleaseList
    } else {
        Front::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::digest_eval::{Ci, Note};
    use crate::digest_help_eval::{
        evaluate_candidate, sort_wanted, CallerIdentity, HelpKind, WantedEntry, WantedFilter,
    };
    use crate::digest_rules::camcraft;

    const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";
    const OLD: &str = "85a1a6c7ed4bb7e9a3a7b6e1c3c87e3fbd11a0d2";
    const OLDER: &str = "06e3339cc0c84bb7e9a3a7b6e1c3c87e3fbd11a0";
    const NOW: i64 = 1_797_768_000;

    fn pr(number: u64, labels: &[&str], linked: &[u64], created_at: i64) -> Pr {
        Pr {
            number,
            title: format!("fix: pr {number}"),
            author: "qsmits".into(),
            draft: false,
            head: HEAD.into(),
            head_ref_name: format!("issue/{number}-fix"),
            mergeable: "MERGEABLE".into(),
            labels: labels.iter().map(|l| l.to_string()).collect(),
            created_at,
            updated_at: created_at,
            last_commit_at: Some(created_at),
            body: "Agent: q1-w · qsmits".into(),
            files: vec!["cli/src/lib.rs".into()],
            ci: Ci::Pass,
            linked: linked.to_vec(),
        }
    }

    fn entry(pr: Pr, kind: HelpKind, priority: usize, front: Front) -> WantedEntry {
        WantedEntry {
            pr,
            kind,
            priority: Some(priority),
            priority_label: None,
            counted: vec![],
            needed: 1,
            idle_secs: 0,
            reason: String::new(),
            front,
        }
    }

    #[test]
    fn the_built_in_profile_names_the_release_list_label() {
        let rules = camcraft().expect("built-in profile");
        assert_eq!(rules.release_labels, ["cut-list", "cutlist"]);
    }

    #[test]
    fn a_comment_of_a_red_main_issue_makes_the_fix() {
        let rules = camcraft().expect("built-in profile");
        let labels = HashMap::new();
        let open = HashSet::new();
        let red = vec![(900, "The fix is #30.\nUnrelated to #31.".to_string())];
        assert_eq!(
            front(&pr(30, &["P3"], &[], NOW), &rules, &labels, &open, &red),
            Front::RedMainFix
        );
        // A comment that says "unrelated" does not make the fix.
        assert_eq!(
            front(&pr(31, &["P3"], &[], NOW), &rules, &labels, &open, &red),
            Front::None
        );
        // A link to the red-main issue in the PR is not enough.
        assert_eq!(
            front(&pr(32, &["P3"], &[900], NOW), &rules, &labels, &open, &red),
            Front::None
        );
        // The fix wins over the release list.
        assert_eq!(
            front(
                &pr(30, &["cutlist"], &[], NOW),
                &rules,
                &labels,
                &open,
                &red
            ),
            Front::RedMainFix
        );
    }

    #[test]
    fn a_release_label_on_the_pr_or_on_a_linked_issue_is_the_release_list() {
        let rules = camcraft().expect("built-in profile");
        let labels = HashMap::from([
            (7, vec!["P2".to_string(), "CutList".to_string()]),
            (8, vec!["P2".to_string()]),
        ]);
        let open = HashSet::from([7, 8]);
        let on_pr = pr(40, &["P3", "cutlist"], &[], NOW);
        assert_eq!(
            front(&on_pr, &rules, &labels, &open, &[]),
            Front::ReleaseList
        );
        let on_issue = pr(41, &["P3"], &[8, 7], NOW);
        assert_eq!(
            front(&on_issue, &rules, &labels, &open, &[]),
            Front::ReleaseList
        );
        let neither = pr(42, &["P3"], &[8, 9], NOW);
        assert_eq!(front(&neither, &rules, &labels, &open, &[]), Front::None);
        // A closed issue with the label puts no PR in front.
        let closed = HashSet::from([8]);
        assert_eq!(front(&on_issue, &rules, &labels, &closed, &[]), Front::None);
        assert_eq!(
            front(&on_pr, &rules, &labels, &closed, &[]),
            Front::ReleaseList
        );
        // Rules with no release label put no PR in front.
        let mut none = rules.clone();
        none.release_labels.clear();
        assert_eq!(front(&on_pr, &none, &labels, &open, &[]), Front::None);
    }

    #[test]
    fn the_order_is_fix_then_release_list_then_priority_then_kind_then_age() {
        let mut entries = vec![
            entry(pr(1, &[], &[], NOW - 10), HelpKind::Review, 2, Front::None),
            entry(pr(2, &[], &[], NOW - 50), HelpKind::Review, 2, Front::None),
            entry(pr(3, &[], &[], NOW), HelpKind::Audit, 2, Front::None),
            entry(pr(4, &[], &[], NOW), HelpKind::Takeover, 0, Front::None),
            entry(
                pr(5, &[], &[], NOW),
                HelpKind::Review,
                5,
                Front::ReleaseList,
            ),
            entry(
                pr(6, &[], &[], NOW),
                HelpKind::Review,
                3,
                Front::ReleaseList,
            ),
            entry(pr(7, &[], &[], NOW), HelpKind::Review, 7, Front::RedMainFix),
        ];
        sort_wanted(&mut entries);
        let order: Vec<u64> = entries.iter().map(|e| e.pr.number).collect();
        // 7: the fix. 6, 5: the release list, by priority. 4: the highest
        // priority. 3: the audit before the reviews. 2, 1: the oldest first.
        assert_eq!(order, vec![7, 6, 5, 4, 3, 2, 1]);
    }

    #[test]
    fn the_review_reason_names_a_clean_review_of_an_old_head() {
        let rules = camcraft().expect("built-in profile");
        let collaborators: Vec<String> = vec!["mkinney".into(), "qsmits".into()];
        let review = |sha: &str| {
            Note {
            author: "mkinney".into(),
            body: format!(
                "<!-- pr-reviewer: {sha} -->\nAgent: m1-rev · mkinney\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT"
            ),
            url: "https://x/r".into(),
            state: "COMMENTED".into(),
            at: NOW - 7200,
        }
        };
        let reason = |notes: &[Note]| {
            evaluate_candidate(
                pr(50, &["P3"], &[], NOW - 36_000),
                notes,
                &rules,
                &collaborators,
                &HashMap::new(),
                &CallerIdentity::default(),
                &WantedFilter::default(),
                false,
                NOW,
            )
            .expect("no usage error")
            .map(|e| (e.kind, e.reason))
        };
        assert_eq!(
            reason(&[review(OLD)]),
            Some((
                HelpKind::Review,
                "reviews 0/1 at current head; clean review at old head 85a1a6c7ed4b: classify the later commits first".to_string()
            ))
        );
        // Two old heads: the reason names the newest reviewed head
        // (NeoTech/Camcraft#7997 had reviews of two old heads).
        let newest = |notes: &[Note]| reason(notes).map(|(_, text)| text).unwrap_or_default();
        let at = |sha: &str| format!("clean review at old head {}:", sha.get(..12).unwrap_or(sha));
        assert!(newest(&[review(OLD), review(OLDER)]).contains(&at(OLDER)));
        assert!(newest(&[review(OLDER), review(OLD)]).contains(&at(OLD)));
        assert!(newest(&[review(OLD), review(OLDER), review(OLD)]).contains(&at(OLD)));
        assert_eq!(
            reason(&[]),
            Some((HelpKind::Review, "reviews 0/1 at current head".to_string()))
        );
        // A review of the current head is counted: no review entry.
        assert!(reason(&[review(HEAD)]).is_none());
    }

    #[test]
    fn the_built_in_profile_lists_an_audit_only_under_the_safety_floor() {
        let rules = camcraft().expect("built-in profile");
        assert!(rules.audit_safety_only);
        let collaborators: Vec<String> = vec!["mkinney".into(), "qsmits".into()];
        let review = Note {
            author: "mkinney".into(),
            body: format!(
                "<!-- pr-reviewer: {HEAD} -->\nAgent: m1-rev · mkinney\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT"
            ),
            url: "https://x/r".into(),
            state: "COMMENTED".into(),
            at: NOW - 7200,
        };
        let kind = |is_safety: bool| {
            evaluate_candidate(
                pr(60, &["P3"], &[], NOW - 36_000),
                std::slice::from_ref(&review),
                &rules,
                &collaborators,
                &HashMap::new(),
                &CallerIdentity::default(),
                &WantedFilter::default(),
                is_safety,
                NOW,
            )
            .expect("no usage error")
            .map(|e| e.kind)
        };
        assert_eq!(kind(true), Some(HelpKind::Audit));
        assert_eq!(kind(false), None);
    }
}

#[cfg(test)]
#[path = "digest_help_order_run_tests.rs"]
mod run_tests;
