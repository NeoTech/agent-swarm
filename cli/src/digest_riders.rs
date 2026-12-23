//! `coor digest --riders` (NeoTech/agent-swarm#535): a read-only list of the open PRs of one author that pass merge loop conditions 1 to 5 of NeoTech/Camcraft docs/process/merge.md on their exact head, with a set key for `coor send --nonce`; GitHub data from the GitHub CLI manual (`gh pr list --json`) and crate::digest_riders_github.

use std::collections::HashMap;

use serde_json::Value;

use crate::digest::{bad, is_login, words, Gh};
use crate::digest_eval::{self, DiffCheck, Pr, Reason};
use crate::digest_github::{self as github, parallel, LIST_LIMIT};
use crate::digest_riders_eval::{check, Ctx, Fail};
use crate::digest_riders_github::{read_one, text_of, unread, Listed};
use crate::digest_riders_red::read_red_main;
use crate::digest_riders_text::set_key;
use crate::digest_rules::DigestRules;
use crate::error::{one_line, CoorError};
use crate::merge_audit::format_time;

/// The fields of the PR list.
pub(crate) const PR_FIELDS: &str = "number,title,author,isDraft,headRefOid,mergeable,labels,createdAt,body,files,statusCheckRollup,closingIssuesReferences,baseRefName,state,updatedAt";
/// What the command reads, and that it is not the merge check.
pub const READS: &str = "Not the merge check: the merger reads each condition again. Read: merge loop conditions 1 to 5, the \"do not ride\" list and the stacked rule, on each exact head. Not read: condition 6.";

/// One line for each PR, in the order of the PR number, then the set key.
pub fn render(header: &str, results: &[(Pr, Vec<Fail>)], notes: &[String]) -> String {
    let mut out = format!("{header}\n{READS}\n");
    for note in notes {
        out.push_str(&format!("note: {}\n", one_line(note)));
    }
    let mut riders = Vec::new();
    for (pr, fails) in results {
        let head = one_line(&pr.head);
        let Some(first) = fails.first() else {
            out.push_str(&format!("RIDER {} {head}\n", pr.number));
            riders.push((pr.number, pr.head.clone()));
            continue;
        };
        let mut also: Vec<&str> = Vec::new();
        for fail in fails.iter().skip(1) {
            if fail.condition != first.condition && !also.contains(&fail.condition) {
                also.push(fail.condition);
            }
        }
        let also = if also.is_empty() {
            String::new()
        } else {
            format!(" (also fails: {})", also.join(", "))
        };
        out.push_str(&format!(
            "#{} {} {} {}{also}\n",
            pr.number,
            head.get(..12).unwrap_or(&head),
            first.condition,
            one_line(&first.reason)
        ));
    }
    match set_key(&riders) {
        Some(key) => out.push_str(&format!("riders: {} · set {key}\n", riders.len())),
        None => out.push_str("riders: 0 · no set key\n"),
    }
    out
}

/// The open PRs of the author (`None`: of each author, #590), in the order
/// of the PR number, each with its state and its base. The whole file list
/// of each PR is read later (crate::digest_riders_github, `read_files`).
fn list(repo: &str, author: Option<&str>, gh: Gh<'_>) -> Result<Vec<Listed>, CoorError> {
    let limit = LIST_LIMIT.to_string();
    let mut call = words(&["pr", "list", "--repo", repo, "--state", "open"]);
    if let Some(author) = author {
        call.extend(words(&["--author", author]));
    }
    call.extend(words(&["--limit", &limit, "--json", PR_FIELDS]));
    let answer = gh(&call)?;
    let raw: Vec<Value> = serde_json::from_str(&answer).map_err(|_| bad("no PR list"))?;
    let meta: HashMap<u64, [String; 3]> = raw
        .iter()
        .filter_map(|item| {
            let field = |key: &str| text_of(item, key);
            Some((
                item["number"].as_u64()?,
                [field("state"), field("baseRefName"), field("updatedAt")],
            ))
        })
        .collect();
    let mut prs = github::parse_prs(&answer, repo)?;
    prs.sort_by_key(|pr| pr.number);
    let listed = prs.into_iter().map(|pr| {
        let [state, base, updated] = meta.get(&pr.number).cloned().unwrap_or_default();
        Listed {
            pr,
            state,
            base,
            updated,
        }
    });
    Ok(listed.collect())
}

/// What changed on a PR between the first and the last PR list. The other
/// facts are read between the two, and they can belong to a different head
/// or priority. The CI state is not a condition and is not compared.
fn changed(old: &Listed, new: Option<&Listed>) -> Option<Fail> {
    let fail = |reason: String| {
        Some(Fail {
            condition: "1",
            reason,
        })
    };
    let Some(new) = new else {
        return fail("not in the PR list any more".into());
    };
    let labels = |item: &Listed| {
        let mut names = item.pr.labels.clone();
        names.sort();
        names
    };
    let (a, b) = (&old.pr, &new.pr);
    let parts = [
        ("head", a.head != b.head),
        ("state", old.state != new.state || a.draft != b.draft),
        ("mergeable", a.mergeable != b.mergeable),
        ("base", old.base != new.base),
        ("labels", labels(old) != labels(new)),
        ("body", a.body != b.body || a.linked != b.linked),
        ("activity", old.updated != new.updated),
    ];
    let what: Vec<&str> = parts.iter().filter(|p| p.1).map(|p| p.0).collect();
    if what.is_empty() {
        return None;
    }
    fail(format!(
        "changed during the read ({}); run the command again",
        what.join(", ")
    ))
}

/// True when the P1 label of the rules was read: on the PR, or on a linked
/// issue that was read. An issue that was not read counts as P1 only in
/// doubt (crate::digest_github `read_issue_labels`).
fn p1_read(
    pr: &Pr,
    rules: &DigestRules,
    labels: &HashMap<u64, Vec<String>>,
    unread: &[u64],
) -> bool {
    let Some(p1) = rules.p1.as_deref() else {
        return false;
    };
    let is_p1 = |names: &[String]| names.iter().any(|l| l.eq_ignore_ascii_case(p1));
    is_p1(&pr.labels)
        || pr
            .linked
            .iter()
            .any(|n| !unread.contains(n) && labels.get(n).is_some_and(|names| is_p1(names)))
}

/// Whose PRs `--riders` reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Authors<'a> {
    /// The login of the GitHub CLI.
    Caller,
    /// `--author <login>`.
    Login(&'a str),
    /// `--all-authors` (#590).
    All,
}

/// Run `coor digest --riders` for this repository and these authors. It
/// writes nothing.
pub fn run_with(
    repo: &str,
    authors: Authors<'_>,
    rules: &DigestRules,
    rules_label: &str,
    gh: Gh<'_>,
    now: i64,
) -> Result<String, CoorError> {
    let riders = rules.riders.as_ref().ok_or_else(|| {
        CoorError::Config("the digest rules have no [riders] table; --riders needs it".into())
    })?;
    let author = match authors {
        Authors::All => None,
        Authors::Login(login) => Some(login.to_string()),
        Authors::Caller => {
            let login = gh(&words(&["api", "user", "--jq", ".login"]))?;
            Some(login.trim().to_string())
        }
    };
    if author.as_deref().is_some_and(|login| !is_login(login)) {
        return Err(bad("no valid login for this account"));
    }
    let listed = list(repo, author.as_deref(), gh)?;
    let mut notes = Vec::new();
    if listed.len() >= LIST_LIMIT {
        notes.push(format!(
            "GitHub gave {LIST_LIMIT} PRs, the limit; the list can be cut"
        ));
    }
    let collaborators = github::read_collaborators(repo, gh)?;
    let prs: Vec<Pr> = listed.iter().map(|item| item.pr.clone()).collect();
    let (issue_labels, issues_unread) =
        github::read_issue_labels_unread(repo, &prs, rules, gh, &mut notes)?;
    let red = match riders.red_main_title.as_deref() {
        Some(title) if !listed.is_empty() => read_red_main(repo, title, gh)?,
        _ => Vec::new(),
    };
    for (issue, _) in &red {
        notes.push(format!(
            "an open issue says that the base is red (#{issue}): condition 6 is not read here"
        ));
    }
    let ctx = Ctx {
        rules,
        riders,
        collaborators: &collaborators,
    };
    let read = parallel(&listed, |item| read_one(item, &red, &ctx, repo, gh));
    // The last read: a PR that changed since the first list is no rider.
    let again = if listed.is_empty() {
        Vec::new()
    } else {
        list(repo, author.as_deref(), gh)?
    };
    let mut results = Vec::new();
    for (item, facts) in listed.iter().zip(read) {
        // A read thread that stopped read nothing: each fact is "not read".
        let (mut facts, diff) = facts.unwrap_or_else(|| (unread(item), DiffCheck::Failed));
        facts.reasons = digest_eval::reasons(&facts.pr, rules, &issue_labels, &collaborators, diff);
        facts.p1_unread = facts.reasons.contains(&Reason::P1)
            && !p1_read(&facts.pr, rules, &issue_labels, &issues_unread);
        let last = again.iter().find(|new| new.pr.number == item.pr.number);
        let mut fails: Vec<Fail> = changed(item, last).into_iter().collect();
        fails.extend(check(&facts, &ctx));
        results.push((facts.pr, fails));
    }
    let header = format!(
        "coor digest --riders of {repo} for {} at {} (rules: {rules_label}; read-only)",
        author.as_deref().map_or("all authors".into(), one_line),
        format_time(now)
    );
    Ok(render(&header, &results, &notes))
}

#[cfg(test)]
#[path = "digest_riders_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "digest_riders_reads_tests.rs"]
mod reads_tests;
