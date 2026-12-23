//! Which branches `coor repo prune` deletes (NeoTech/agent-swarm#530); the rules of the issue, recorded in docs/decisions/530-repo-prune.md.

use crate::message::contains_token;
use crate::repo_prune_github::Branch;

/// Seconds in one day.
const DAY: i64 = 86_400;

/// What the user and the repository say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    pub default_branch: String,
    /// The patterns of `--protect` and of `[repo_prune] protect`.
    pub protect: Vec<String>,
    /// `--closed-days`: also delete after a PR that closed without a merge.
    pub closed_days: Option<u32>,
}

/// The decision for one branch, with its reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Delete(String),
    Keep(String),
}

/// True when the name matches the pattern. `*` is any text, also with `/`.
pub fn matches(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// Decide for one branch. Each doubt keeps the branch.
pub fn decide(branch: &Branch, rules: &Rules, now: i64) -> Choice {
    let keep = |why: String| Choice::Keep(why);
    // No token goes into the log, and without its name the log cannot bring
    // the branch back.
    if contains_token(&branch.name) {
        return keep("its name looks like a token".into());
    }
    if branch.name == rules.default_branch {
        return keep("the default branch".into());
    }
    if let Some(pattern) = rules.protect.iter().find(|p| matches(p, &branch.name)) {
        return keep(format!("protected by '{pattern}'"));
    }
    if branch.protected {
        return keep("protected on GitHub".into());
    }
    if branch.in_ruleset {
        return keep("in an active ruleset on GitHub".into());
    }
    if let Some(pr) = branch.prs.iter().find(|pr| pr.state == "OPEN") {
        return keep(format!("open PR #{} uses it", pr.number));
    }
    if branch.is_base {
        return keep("the base of an open PR in the fork".into());
    }
    if branch.cut {
        return keep("too many PRs to check".into());
    }
    let own = || branch.prs.iter().filter(|pr| pr.from_branch);
    if let Some(pr) = own().find(|pr| pr.state == "MERGED" && pr.head == branch.tip) {
        return Choice::Delete(format!("the head of merged PR #{}", pr.number));
    }
    // The PR that closed last decides: GitHub lists the PRs by the time that
    // they were opened (#578). A PR with no close time counts as the last.
    let Some(newest) = own().max_by_key(|pr| (pr.closed_at.is_none(), pr.closed_at, pr.number))
    else {
        return keep("no PR".into());
    };
    let number = newest.number;
    if newest.head != branch.tip {
        return keep(format!("the tip is not the head of PR #{number}"));
    }
    let (Some(days), Some(closed)) = (rules.closed_days, newest.closed_at) else {
        return keep(format!("PR #{number} closed without a merge"));
    };
    if newest.state == "CLOSED" && now - closed > i64::from(days) * DAY {
        return Choice::Delete(format!(
            "PR #{number} closed without a merge more than {days} days ago"
        ));
    }
    keep(format!(
        "PR #{number} closed without a merge, not more than {days} days ago"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo_prune_github::Pr;

    const NOW: i64 = 1_800_000_000;

    fn pr(number: u64, state: &str, head: &str, days_ago: i64) -> Pr {
        Pr {
            number,
            state: state.into(),
            closed_at: (state != "OPEN").then_some(NOW - days_ago * DAY),
            head: head.repeat(40),
            from_branch: true,
        }
    }

    fn branch(prs: Vec<Pr>) -> Branch {
        Branch {
            name: "issue/1-x".into(),
            tip: "a".repeat(40),
            protected: false,
            in_ruleset: false,
            is_base: false,
            prs,
            cut: false,
        }
    }

    fn rules(closed_days: Option<u32>) -> Rules {
        Rules {
            default_branch: "main".into(),
            protect: vec!["release/*".into()],
            closed_days,
        }
    }

    fn kept(branch: &Branch, closed_days: Option<u32>) -> String {
        match decide(branch, &rules(closed_days), NOW) {
            Choice::Keep(why) => why,
            Choice::Delete(why) => panic!("deleted: {why}"),
        }
    }

    fn deleted(branch: &Branch, closed_days: Option<u32>) -> String {
        match decide(branch, &rules(closed_days), NOW) {
            Choice::Delete(why) => why,
            Choice::Keep(why) => panic!("kept: {why}"),
        }
    }

    #[test]
    fn the_exact_head_of_a_merged_pr_is_deleted_and_a_moved_tip_is_kept() {
        let merged = branch(vec![pr(5, "MERGED", "a", 1)]);
        assert_eq!(deleted(&merged, None), "the head of merged PR #5");
        let moved = branch(vec![pr(5, "MERGED", "b", 1)]);
        assert!(kept(&moved, Some(0)).contains("tip is not the head of PR #5"));
        // A PR of a different branch or fork is no proof.
        let mut other = merged.clone();
        other.prs[0].from_branch = false;
        assert_eq!(kept(&other, Some(0)), "no PR");
        assert_eq!(kept(&branch(vec![]), Some(0)), "no PR");
    }

    #[test]
    fn an_open_pr_keeps_the_branch_also_after_a_merge() {
        let mut both = branch(vec![pr(9, "OPEN", "a", 0), pr(5, "MERGED", "a", 1)]);
        assert!(kept(&both, Some(0)).contains("open PR #9"));
        both.prs[0].from_branch = false;
        assert!(kept(&both, Some(0)).contains("open PR #9"));
        let mut base = branch(vec![pr(5, "MERGED", "a", 1)]);
        base.is_base = true;
        assert!(kept(&base, None).contains("base of an open PR"));
        base.is_base = false;
        base.cut = true;
        assert!(kept(&base, None).contains("too many PRs"));
    }

    #[test]
    fn a_closed_pr_counts_only_with_the_option_and_after_the_days() {
        let closed = branch(vec![pr(7, "CLOSED", "a", 31)]);
        assert!(kept(&closed, None).contains("closed without a merge"));
        assert!(deleted(&closed, Some(30)).contains("PR #7"));
        assert!(kept(&closed, Some(31)).contains("not more than 31 days"));
        let moved = branch(vec![pr(7, "CLOSED", "b", 31)]);
        assert!(kept(&moved, Some(30)).contains("tip is not the head"));
        // Only the PR that closed last counts, in each order of the list.
        for (first, second) in [(2, 31), (31, 2)] {
            let two = branch(vec![
                pr(8, "CLOSED", "a", first),
                pr(7, "CLOSED", "a", second),
            ]);
            let last = if first == 2 { "PR #8" } else { "PR #7" };
            assert!(kept(&two, Some(30)).contains(last), "{first} {second}");
            assert!(deleted(&two, Some(1)).contains(last), "{first} {second}");
        }
        // The PR that closed last has a different head: the tip is not its work.
        let other = branch(vec![pr(8, "CLOSED", "a", 40), pr(7, "CLOSED", "b", 31)]);
        assert!(kept(&other, Some(30)).contains("tip is not the head of PR #7"));
        let mut no_time = closed.clone();
        no_time.prs[0].closed_at = None;
        assert!(kept(&no_time, Some(30)).contains("PR #7"));
    }

    #[test]
    fn the_default_and_the_protected_branches_stay() {
        for (name, why) in [
            ("main", "default"),
            ("release/1.0", "protected by 'release/*'"),
        ] {
            let mut item = branch(vec![pr(5, "MERGED", "a", 1)]);
            item.name = name.into();
            assert!(kept(&item, Some(0)).contains(why), "{name}");
        }
        let mut item = branch(vec![pr(5, "MERGED", "a", 1)]);
        item.protected = true;
        assert_eq!(kept(&item, Some(0)), "protected on GitHub");
        item.protected = false;
        item.in_ruleset = true;
        assert_eq!(kept(&item, Some(0)), "in an active ruleset on GitHub");
    }

    #[test]
    fn a_pattern_matches_the_whole_name() {
        for (pattern, name) in [
            ("main", "main"),
            ("release/*", "release/1/2"),
            ("*-keep", "a/b-keep"),
            ("a*b*c", "a1b2c"),
            ("*", "x"),
            ("a*a", "aa"),
        ] {
            assert!(matches(pattern, name), "{pattern} {name}");
        }
        for (pattern, name) in [
            ("main", "main2"),
            ("main", "a/main"),
            ("release/*", "x/release/1"),
            ("a*b*c", "a1c"),
            ("a*a", "a"),
        ] {
            assert!(!matches(pattern, name), "{pattern} {name}");
        }
    }
}
