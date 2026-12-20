//! `coor digest --riders` (NeoTech/agent-swarm#535): a read-only list of the open PRs of one author that pass merge loop conditions 1 to 5 of NeoTech/Camcraft docs/process/merge.md on their exact head, with a set key for `coor send --nonce`; GitHub data from the GitHub CLI manual (`gh pr list --json`) and crate::digest_riders_github.

use std::collections::HashMap;

use serde_json::Value;

use crate::digest::{bad, is_login, words, Gh};
use crate::digest_eval::{self, DiffCheck, Pr};
use crate::digest_github::{self as github, parallel, FILES_LIMIT, LIST_LIMIT};
use crate::digest_riders_eval::{check, Ctx, Fail};
use crate::digest_riders_github::{read_one, read_red_main, text_of, unread, Listed};
use crate::digest_riders_text::set_key;
use crate::digest_rules::DigestRules;
use crate::error::{one_line, CoorError};
use crate::merge_audit::format_time;

/// The fields of the PR list.
const PR_FIELDS: &str = "number,title,author,isDraft,headRefOid,mergeable,labels,createdAt,body,files,statusCheckRollup,closingIssuesReferences,baseRefName,state";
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

/// The open PRs of the author, in the order of the PR number, each with
/// its state, its base and its whole file list.
fn list(repo: &str, author: &str, gh: Gh<'_>) -> Result<Vec<Listed>, CoorError> {
    let limit = LIST_LIMIT.to_string();
    let call = words(&[
        "pr", "list", "--repo", repo, "--state", "open", "--author", author, "--limit", &limit,
        "--json", PR_FIELDS,
    ]);
    let answer = gh(&call)?;
    let raw: Vec<Value> = serde_json::from_str(&answer).map_err(|_| bad("no PR list"))?;
    let meta: HashMap<u64, (String, String)> = raw
        .iter()
        .filter_map(|item| {
            Some((
                item["number"].as_u64()?,
                (text_of(item, "state"), text_of(item, "baseRefName")),
            ))
        })
        .collect();
    let mut prs = github::parse_prs(&answer, repo)?;
    prs.sort_by_key(|pr| pr.number);
    let listed = prs.into_iter().map(|mut pr| {
        let mut files_read = true;
        if pr.files.len() >= FILES_LIMIT {
            let number = pr.number.to_string();
            let names = words(&["pr", "diff", &number, "--repo", repo, "--name-only"]);
            match gh(&names) {
                Ok(text) => pr.files = text.lines().map(str::to_string).collect(),
                Err(_) => files_read = false,
            }
        }
        let (state, base) = meta.get(&pr.number).cloned().unwrap_or_default();
        Listed {
            pr,
            state,
            base,
            files_read,
        }
    });
    Ok(listed.collect())
}

/// Run `coor digest --riders` for this repository and author (`None`: the
/// login of the GitHub CLI). It writes nothing.
pub fn run_with(
    repo: &str,
    author: Option<&str>,
    rules: &DigestRules,
    rules_label: &str,
    gh: Gh<'_>,
    now: i64,
) -> Result<String, CoorError> {
    let riders = rules.riders.as_ref().ok_or_else(|| {
        CoorError::Config("the digest rules have no [riders] table; --riders needs it".into())
    })?;
    let author = match author {
        Some(login) => login.to_string(),
        None => gh(&words(&["api", "user", "--jq", ".login"]))?
            .trim()
            .to_string(),
    };
    if !is_login(&author) {
        return Err(bad("no valid login for this account"));
    }
    let listed = list(repo, &author, gh)?;
    let mut notes = Vec::new();
    if listed.len() >= LIST_LIMIT {
        notes.push(format!(
            "GitHub gave {LIST_LIMIT} PRs, the limit; the list can be cut"
        ));
    }
    let collaborators = github::read_collaborators(repo, gh)?;
    let prs: Vec<Pr> = listed.iter().map(|item| item.pr.clone()).collect();
    let issue_labels = github::read_issue_labels(repo, &prs, rules, gh, &mut notes)?;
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
    let mut results = Vec::new();
    for (item, facts) in listed.iter().zip(read) {
        // A read thread that stopped read nothing: each fact is "not read".
        let (mut facts, diff) = facts.unwrap_or_else(|| (unread(item), DiffCheck::Failed));
        facts.reasons = digest_eval::reasons(&facts.pr, rules, &issue_labels, &collaborators, diff);
        let fails = check(&facts, &ctx);
        results.push((facts.pr, fails));
    }
    let header = format!(
        "coor digest --riders of {repo} for {} at {} (rules: {rules_label}; read-only)",
        one_line(&author),
        format_time(now)
    );
    Ok(render(&header, &results, &notes))
}

#[cfg(test)]
#[path = "digest_riders_tests.rs"]
mod tests;
