//! The GitHub reads of `coor digest` (NeoTech/agent-swarm#351): the open PRs, collaborators, issues, diffs, comments and reviews through the GitHub CLI (`gh pr list --json`, `gh pr diff`, `gh api --paginate`, GitHub CLI manual).

use std::collections::HashMap;

use serde_json::Value;

use crate::digest::{bad, words, Gh};
use crate::digest_eval::{self, Ci, DiffCheck, Entry, Note, Pr};
pub(crate) use crate::digest_issue_labels::{
    read_issue_labels, read_issue_labels_open, read_issue_labels_unread,
};
use crate::digest_rules::DigestRules;
use crate::error::CoorError;
use crate::pick_issue::parse_time;

/// The limit of each list. A list of this size can be cut.
pub(crate) const LIST_LIMIT: usize = 1000;
/// gh gives at most this many files for each PR; then the name list is read.
pub(crate) const FILES_LIMIT: usize = 100;
/// GitHub calls at the same time.
const PARALLEL: usize = 8;
/// The fields of the PR list. None has a list in a list: `gh` asks for 100
/// PRs in one query, and with `commits` (100 commits, each with 100
/// authors) GitHub refuses the query before it reads data (#592).
pub(crate) const LIST_FIELDS: &str = "number,title,author,isDraft,headRefOid,headRefName,mergeable,labels,createdAt,updatedAt,body,files,statusCheckRollup,closingIssuesReferences";

/// The issue numbers that a PR body names with Fixes, Closes, Resolves or
/// Refs, as `#N` or `<repo>#N` of this repository.
pub fn linked_issues(body: &str, repo: &str) -> Vec<u64> {
    const KEYS: [&str; 9] = [
        "fixes", "fixed", "fix", "closes", "closed", "close", "resolves", "resolved", "refs",
    ];
    let mut found = Vec::new();
    let words: Vec<&str> = body.split_whitespace().collect();
    for pair in words.windows(2) {
        let key = pair[0].trim_end_matches(':').to_ascii_lowercase();
        if !KEYS.contains(&key.as_str()) {
            continue;
        }
        let target = pair[1];
        let rest = match target.split_once('#') {
            Some(("", rest)) => rest,
            Some((name, rest)) if name.eq_ignore_ascii_case(repo) => rest,
            _ => continue,
        };
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(number) = digits.parse::<u64>() {
            if !found.contains(&number) {
                found.push(number);
            }
        }
    }
    found
}

pub(crate) fn ci_state(rollup: &Value) -> Ci {
    let Some(items) = rollup.as_array().filter(|items| !items.is_empty()) else {
        return Ci::Unknown;
    };
    let mut pending = false;
    for item in items {
        let text = |key: &str| item[key].as_str().unwrap_or("").to_ascii_uppercase();
        let (conclusion, status, state) = (text("conclusion"), text("status"), text("state"));
        let failed = [
            "FAILURE",
            "CANCELLED",
            "TIMED_OUT",
            "ACTION_REQUIRED",
            "STARTUP_FAILURE",
            "ERROR",
        ];
        if failed.contains(&conclusion.as_str()) || failed.contains(&state.as_str()) {
            return Ci::Fail;
        }
        let open_run = !status.is_empty() && status != "COMPLETED";
        if open_run || state == "PENDING" || state == "EXPECTED" {
            pending = true;
        }
    }
    if pending {
        Ci::Pending
    } else {
        Ci::Pass
    }
}

pub(crate) fn names(list: &Value, key: &str) -> Vec<String> {
    list.as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item[key].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn last_commit_time(item: &Value) -> Option<i64> {
    item["commits"]
        .as_array()?
        .iter()
        .filter_map(|commit| {
            commit["committedDate"]
                .as_str()
                .or_else(|| commit["authoredDate"].as_str())
                .and_then(parse_time)
        })
        .max()
}

/// Read the JSON of `gh pr list`.
pub fn parse_prs(text: &str, repo: &str) -> Result<Vec<Pr>, CoorError> {
    let list: Vec<Value> = serde_json::from_str(text).map_err(|_| bad("no PR list"))?;
    let mut prs = Vec::new();
    for item in &list {
        let number = item["number"]
            .as_u64()
            .ok_or_else(|| bad("a PR without a number"))?;
        let field = |key: &str| item[key].as_str().unwrap_or("").to_string();
        let body = field("body");
        let mut linked = linked_issues(&body, repo);
        for issue in item["closingIssuesReferences"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let owner = issue["repository"]["owner"]["login"].as_str();
            let name = issue["repository"]["name"].as_str();
            if let (Some(owner), Some(name)) = (owner, name) {
                if !format!("{owner}/{name}").eq_ignore_ascii_case(repo) {
                    continue;
                }
            }
            if let Some(n) = issue["number"].as_u64() {
                if !linked.contains(&n) {
                    linked.push(n);
                }
            }
        }
        prs.push(Pr {
            number,
            title: field("title"),
            author: item["author"]["login"].as_str().unwrap_or("").to_string(),
            draft: item["isDraft"].as_bool().unwrap_or(false),
            head: field("headRefOid"),
            head_ref_name: field("headRefName"),
            mergeable: item["mergeable"].as_str().unwrap_or("UNKNOWN").to_string(),
            labels: names(&item["labels"], "name"),
            created_at: item["createdAt"]
                .as_str()
                .and_then(parse_time)
                .unwrap_or(i64::MAX),
            updated_at: item["updatedAt"].as_str().and_then(parse_time).unwrap_or(0),
            last_commit_at: last_commit_time(item),
            body,
            files: names(&item["files"], "path"),
            ci: ci_state(&item["statusCheckRollup"]),
            linked,
        });
    }
    Ok(prs)
}

/// Read JSON lines `{"a": login, "b": body, "u": url, "s": state, "t": time}`.
pub fn parse_notes(text: &str) -> Result<Vec<Note>, CoorError> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let item: Value = serde_json::from_str(line).map_err(|_| bad("a bad comment line"))?;
            let text = |key: &str| item[key].as_str().unwrap_or("").to_string();
            Ok(Note {
                author: text("a"),
                body: text("b"),
                url: text("u"),
                state: text("s"),
                at: parse_time(&text("t")).unwrap_or(0),
            })
        })
        .collect()
}

/// Run `f` on each item, at most `PARALLEL` at a time, in order. A thread
/// that stops gives `None` in its place, so the order stays.
pub(crate) fn parallel<T: Sync, R: Send>(
    items: &[T],
    f: impl Fn(&T) -> R + Sync,
) -> Vec<Option<R>> {
    let mut out = Vec::with_capacity(items.len());
    for chunk in items.chunks(PARALLEL) {
        std::thread::scope(|scope| {
            let handles: Vec<_> = chunk.iter().map(|item| scope.spawn(|| f(item))).collect();
            out.extend(handles.into_iter().map(|handle| handle.join().ok()));
        });
    }
    out
}

pub(crate) fn diff_check(pr: &Pr, rules: &DigestRules, repo: &str, gh: Gh<'_>) -> DiffCheck {
    if rules.safety_words.is_empty() || digest_eval::safety_path_hit(pr, rules) {
        return DiffCheck::Skipped;
    }
    let number = pr.number.to_string();
    match gh(&words(&["pr", "diff", &number, "--repo", repo])) {
        Ok(diff) if digest_eval::diff_hits(&diff, &rules.safety_words) => DiffCheck::Hit,
        Ok(_) => DiffCheck::Clean,
        Err(_) => DiffCheck::Failed,
    }
}

pub(crate) fn read_notes(repo: &str, number: u64, gh: Gh<'_>) -> Result<Vec<Note>, CoorError> {
    let jq =
        ".[] | {a: (.user.login // \"\"), b: (.body // \"\"), u: .html_url, s: (.state // \"\"), t: (.submitted_at // .created_at // \"\")}";
    let mut notes = Vec::new();
    for kind in ["issues", "pulls"] {
        let tail = if kind == "issues" {
            "comments"
        } else {
            "reviews"
        };
        let path = format!("repos/{repo}/{kind}/{number}/{tail}");
        notes.extend(parse_notes(&gh(&words(&[
            "api",
            "--paginate",
            &path,
            "--jq",
            jq,
        ]))?)?);
    }
    notes.sort_by_key(|note| note.at);
    Ok(notes)
}

/// The accounts with push access.
pub(crate) fn read_collaborators(repo: &str, gh: Gh<'_>) -> Result<Vec<String>, CoorError> {
    let path = format!("repos/{repo}/collaborators");
    let jq = ".[] | select(.permissions.push) | .login";
    Ok(gh(&words(&["api", "--paginate", &path, "--jq", jq]))?
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect())
}

/// Read the open, non-draft PRs of a repository. Drafts still count against
/// `LIST_LIMIT`, so the truncation note is added before filtering them out.
pub(crate) fn list_open_prs(
    repo: &str,
    gh: Gh<'_>,
    notes_out: &mut Vec<String>,
) -> Result<Vec<Pr>, CoorError> {
    let limit = LIST_LIMIT.to_string();
    let list = words(&[
        "pr",
        "list",
        "--repo",
        repo,
        "--state",
        "open",
        "--limit",
        &limit,
        "--json",
        LIST_FIELDS,
    ]);
    let listed = parse_prs(&gh(&list)?, repo)?;
    if listed.len() >= LIST_LIMIT {
        notes_out.push(format!(
            "GitHub gave {LIST_LIMIT} PRs, the limit; the list can be cut"
        ));
    }
    Ok(listed.into_iter().filter(|p| !p.draft).collect())
}

/// The time of the last commit of a PR, from the REST list of its commits
/// (GitHub REST docs, "List commits on a pull request": at most 250). The
/// PR list does not have it (#592). `None`: not read.
pub(crate) fn read_last_commit(repo: &str, number: u64, gh: Gh<'_>) -> Option<i64> {
    let path = format!("repos/{repo}/pulls/{number}/commits");
    let jq = ".[] | (.commit.committer.date // .commit.author.date // \"\")";
    let text = gh(&words(&["api", "--paginate", &path, "--jq", jq])).ok()?;
    text.lines()
        .filter_map(|line| parse_time(line.trim()))
        .max()
}

/// Set the last commit time of each PR that can be a takeover: a PR that
/// conflicts or has a block label (#592), with one small read for each. A
/// read that gives no time leaves the fallback to `updatedAt`, which each
/// label or comment moves, and adds a note: the PR can be missing in the
/// list for that reason (#598).
pub(crate) fn read_last_commits(
    repo: &str,
    prs: &mut [Pr],
    rules: &DigestRules,
    gh: Gh<'_>,
    notes_out: &mut Vec<String>,
) {
    let late = |pr: &Pr| {
        pr.mergeable.eq_ignore_ascii_case("CONFLICTING")
            || rules
                .block_labels
                .iter()
                .any(|label| digest_eval::has_label(pr, label))
    };
    let mut late_prs: Vec<&mut Pr> = prs.iter_mut().filter(|pr| late(pr)).collect();
    let numbers: Vec<u64> = late_prs.iter().map(|pr| pr.number).collect();
    let times = parallel(&numbers, |number| read_last_commit(repo, *number, gh));
    for (pr, time) in late_prs.iter_mut().zip(times) {
        match time.flatten() {
            Some(at) => pr.last_commit_at = Some(at),
            None => notes_out.push(format!(
                "the commits of #{} could not be read; its idle time is from its last update",
                pr.number
            )),
        }
    }
}

/// Fill in file lists that exceeded GitHub's 100-file preview cap.
pub(crate) fn resolve_overflow_files(repo: &str, prs: &mut [Pr], gh: Gh<'_>) -> Vec<u64> {
    let mut unread: Vec<u64> = Vec::new();
    for pr in prs.iter_mut().filter(|p| p.files.len() >= FILES_LIMIT) {
        let number = pr.number.to_string();
        let names = words(&["pr", "diff", &number, "--repo", repo, "--name-only"]);
        match gh(&names) {
            Ok(text) => pr.files = text.lines().map(str::to_string).collect(),
            Err(_) => unread.push(pr.number),
        }
    }
    unread
}

/// Resolve priority index of a PR from its labels or linked issue labels.
pub(crate) fn pr_priority(
    pr: &Pr,
    issue_labels: &HashMap<u64, Vec<String>>,
    rules: &DigestRules,
) -> Option<usize> {
    let mut labels = pr.labels.clone();
    if digest_eval::best_priority(&labels, rules).is_none() {
        for n in &pr.linked {
            labels.extend(issue_labels.get(n).cloned().unwrap_or_default());
        }
    }
    digest_eval::best_priority(&labels, rules)
}

/// The digest entries and the count of PRs that have his merge decision
/// for their head.
pub fn collect(
    repo: &str,
    rules: &DigestRules,
    gh: Gh<'_>,
) -> Result<(Vec<Entry>, usize, Vec<String>), CoorError> {
    let mut notes_out = Vec::new();
    let mut prs = list_open_prs(repo, gh, &mut notes_out)?;
    let collaborators = read_collaborators(repo, gh)?;
    let issue_labels = read_issue_labels(repo, &prs, rules, gh, &mut notes_out)?;
    let unread = resolve_overflow_files(repo, &mut prs, gh);
    let checks = parallel(&prs, |pr| diff_check(pr, rules, repo, gh));
    let waiting: Vec<(Pr, Vec<digest_eval::Reason>)> = prs
        .into_iter()
        .zip(checks)
        .map(|(pr, diff)| {
            let diff = match diff {
                _ if unread.contains(&pr.number) => DiffCheck::Failed,
                Some(check) => check,
                None => DiffCheck::Failed,
            };
            let reasons = digest_eval::reasons(&pr, rules, &issue_labels, &collaborators, diff);
            (pr, reasons)
        })
        .filter(|(_, reasons)| !reasons.is_empty())
        .collect();
    let notes = parallel(&waiting, |(pr, _)| read_notes(repo, pr.number, gh));
    let (mut entries, mut with_word) = (Vec::new(), 0);
    for ((pr, reasons), notes) in waiting.into_iter().zip(notes) {
        let notes = notes.ok_or_else(|| CoorError::Io("a GitHub read thread stopped".into()))??;
        let priority = pr_priority(&pr, &issue_labels, rules);
        let entry = digest_eval::evaluate(pr, reasons, &notes, rules, &collaborators, priority);
        if entry.word == digest_eval::Word::Merge {
            with_word += 1;
        } else {
            entries.push(entry);
        }
    }
    digest_eval::sort(&mut entries);
    Ok((entries, with_word, notes_out))
}

#[cfg(test)]
#[path = "digest_github_tests.rs"]
mod tests;
