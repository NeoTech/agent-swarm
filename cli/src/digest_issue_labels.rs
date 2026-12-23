//! The issue labels that `coor digest` reads for the priority of a PR (NeoTech/agent-swarm#351, #535): `gh issue list --json` and `gh issue view --json`, GitHub CLI manual.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::digest::{bad, words, Gh};
use crate::digest_eval::Pr;
use crate::digest_github::{names, parallel, LIST_LIMIT};
use crate::digest_rules::DigestRules;
use crate::error::CoorError;

/// The labels of the open issues, and of each issue that a PR links and the
/// open list does not hold (a closed issue). An issue that cannot be read
/// counts as P1: in doubt, it waits.
pub(crate) fn read_issue_labels(
    repo: &str,
    prs: &[Pr],
    rules: &DigestRules,
    gh: Gh<'_>,
    notes: &mut Vec<String>,
) -> Result<HashMap<u64, Vec<String>>, CoorError> {
    Ok(read_all(repo, prs, rules, gh, notes)?.0)
}

/// [`read_issue_labels`], and the numbers of the issues that are open: each
/// issue of the open list, and each linked issue outside that list whose
/// own read gives the state `OPEN` and an issue URL. An issue whose state or
/// URL was not read is not in the set (#588: a closed issue puts no PR on the
/// release list; #600: nor does an open PR).
pub(crate) fn read_issue_labels_open(
    repo: &str,
    prs: &[Pr],
    rules: &DigestRules,
    gh: Gh<'_>,
    notes: &mut Vec<String>,
) -> Result<(IssueLabels, HashSet<u64>), CoorError> {
    let (labels, _, open) = read_all(repo, prs, rules, gh, notes)?;
    Ok((labels, open))
}

/// The labels of each issue, by issue number.
pub(crate) type IssueLabels = HashMap<u64, Vec<String>>;

/// [`read_issue_labels`], and the numbers of the issues that could not be
/// read (their labels are only the P1 label of the rules).
pub(crate) fn read_issue_labels_unread(
    repo: &str,
    prs: &[Pr],
    rules: &DigestRules,
    gh: Gh<'_>,
    notes: &mut Vec<String>,
) -> Result<(IssueLabels, Vec<u64>), CoorError> {
    let (labels, unread, _) = read_all(repo, prs, rules, gh, notes)?;
    Ok((labels, unread))
}

/// The labels, the issues that could not be read, and the open issues.
fn read_all(
    repo: &str,
    prs: &[Pr],
    rules: &DigestRules,
    gh: Gh<'_>,
    notes: &mut Vec<String>,
) -> Result<(IssueLabels, Vec<u64>, HashSet<u64>), CoorError> {
    let limit = LIST_LIMIT.to_string();
    let list = words(&[
        "issue",
        "list",
        "--repo",
        repo,
        "--state",
        "open",
        "--limit",
        &limit,
        "--json",
        "number,labels",
    ]);
    let issue_list: Vec<Value> =
        serde_json::from_str(&gh(&list)?).map_err(|_| bad("no issue list"))?;
    if issue_list.len() >= LIST_LIMIT {
        notes.push(format!(
            "GitHub gave {LIST_LIMIT} open issues, the limit; each other linked issue is read one by one"
        ));
    }
    let mut labels: HashMap<u64, Vec<String>> = issue_list
        .iter()
        .filter_map(|i| Some((i["number"].as_u64()?, names(&i["labels"], "name"))))
        .collect();
    let mut open: HashSet<u64> = labels.keys().copied().collect();
    let mut missing: Vec<u64> = prs
        .iter()
        .flat_map(|pr| pr.linked.iter().copied())
        .filter(|n| !labels.contains_key(n))
        .collect();
    missing.sort_unstable();
    missing.dedup();
    let read = parallel(&missing, |n| {
        let number = n.to_string();
        let view = words(&[
            "issue",
            "view",
            &number,
            "--repo",
            repo,
            "--json",
            "labels,state,url",
        ]);
        let text = gh(&view).ok()?;
        let item: Value = serde_json::from_str(&text).ok()?;
        let is_open = item["state"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("OPEN"))
            && is_issue_url(&item["url"]);
        Some((names(&item["labels"], "name"), is_open))
    });
    let p1 = rules.p1.clone().unwrap_or_default();
    let mut unread = Vec::new();
    for (n, found) in missing.into_iter().zip(read) {
        let (found, is_open) = found.flatten().unwrap_or_else(|| {
            notes.push(format!("issue #{n} could not be read; it counts as {p1}"));
            unread.push(n);
            (vec![p1.clone()], false)
        });
        if is_open {
            open.insert(n);
        }
        labels.insert(n, found);
    }
    Ok((labels, unread, open))
}

/// True when the `url` of `gh issue view` is the URL of an issue. `gh issue
/// view` also answers for the number of a PR, with a `/pull/` URL (#600): an
/// open PR is not an open issue. A URL that was not read is not an issue.
fn is_issue_url(url: &Value) -> bool {
    url.as_str().is_some_and(|u| u.contains("/issues/"))
}
