//! The GitHub reads of `coor digest` (NeoTech/agent-swarm#351): the open PRs, collaborators, issues, diffs, comments and reviews through the GitHub CLI (`gh pr list --json`, `gh pr diff`, `gh api --paginate`, GitHub CLI manual).

use std::collections::HashMap;

use serde_json::Value;

use crate::digest::{bad, words, Gh};
use crate::digest_eval::{self, Ci, DiffCheck, Entry, Note, Pr};
use crate::digest_rules::DigestRules;
use crate::error::CoorError;
use crate::pick_issue::parse_time;

/// The limit of each list. A list of this size can be cut.
const LIST_LIMIT: usize = 1000;
/// gh gives at most this many files for each PR; then the name list is read.
const FILES_LIMIT: usize = 100;
/// GitHub calls at the same time.
const PARALLEL: usize = 8;

/// The issue numbers that a PR body names with Fixes, Closes, Resolves or Refs.
pub fn linked_issues(body: &str) -> Vec<u64> {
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
        let Some(rest) = pair[1].strip_prefix('#') else {
            continue;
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
        return Ci::None;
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

fn names(list: &Value, key: &str) -> Vec<String> {
    list.as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item[key].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Read the JSON of `gh pr list`.
pub fn parse_prs(text: &str) -> Result<Vec<Pr>, CoorError> {
    let list: Vec<Value> = serde_json::from_str(text).map_err(|_| bad("no PR list"))?;
    let mut prs = Vec::new();
    for item in &list {
        let number = item["number"]
            .as_u64()
            .ok_or_else(|| bad("a PR without a number"))?;
        let field = |key: &str| item[key].as_str().unwrap_or("").to_string();
        let body = field("body");
        let mut linked = linked_issues(&body);
        for issue in item["closingIssuesReferences"]
            .as_array()
            .into_iter()
            .flatten()
        {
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
            mergeable: item["mergeable"].as_str().unwrap_or("UNKNOWN").to_string(),
            labels: names(&item["labels"], "name"),
            created_at: item["createdAt"].as_str().and_then(parse_time).unwrap_or(0),
            body,
            files: names(&item["files"], "path"),
            ci: ci_state(&item["statusCheckRollup"]),
            linked,
        });
    }
    Ok(prs)
}

/// Read JSON lines `{"a": login, "b": body, "u": url, "s": state}`.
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
                changes_requested: text("s") == "CHANGES_REQUESTED",
            })
        })
        .collect()
}

/// Run `f` on each item, at most `PARALLEL` at a time, in order. A thread
/// that stops gives `None` in its place, so the order stays.
fn parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<Option<R>> {
    let mut out = Vec::with_capacity(items.len());
    for chunk in items.chunks(PARALLEL) {
        std::thread::scope(|scope| {
            let handles: Vec<_> = chunk.iter().map(|item| scope.spawn(|| f(item))).collect();
            out.extend(handles.into_iter().map(|handle| handle.join().ok()));
        });
    }
    out
}

fn diff_check(pr: &Pr, rules: &DigestRules, repo: &str, gh: Gh<'_>) -> DiffCheck {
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

fn read_notes(repo: &str, number: u64, gh: Gh<'_>) -> Result<Vec<Note>, CoorError> {
    let jq =
        ".[] | {a: (.user.login // \"\"), b: (.body // \"\"), u: .html_url, s: (.state // \"\")}";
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
    Ok(notes)
}

/// The digest entries and the count of PRs that already have his word.
pub fn collect(
    repo: &str,
    rules: &DigestRules,
    gh: Gh<'_>,
) -> Result<(Vec<Entry>, usize, Vec<String>), CoorError> {
    let limit = LIST_LIMIT.to_string();
    let fields = "number,title,author,isDraft,headRefOid,mergeable,labels,createdAt,body,files,statusCheckRollup,closingIssuesReferences";
    let list = words(&[
        "pr", "list", "--repo", repo, "--state", "open", "--limit", &limit, "--json", fields,
    ]);
    let mut prs: Vec<Pr> = parse_prs(&gh(&list)?)?
        .into_iter()
        .filter(|p| !p.draft)
        .collect();
    let mut notes_out = Vec::new();
    if prs.len() >= LIST_LIMIT {
        notes_out.push(format!(
            "GitHub gave {LIST_LIMIT} PRs, the limit; the list can be cut"
        ));
    }
    let collab_path = format!("repos/{repo}/collaborators");
    let jq = ".[] | select(.permissions.push) | .login";
    let collaborators: Vec<String> = gh(&words(&["api", "--paginate", &collab_path, "--jq", jq]))?
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let issues = words(&[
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
        serde_json::from_str(&gh(&issues)?).map_err(|_| bad("no issue list"))?;
    let issue_labels: HashMap<u64, Vec<String>> = issue_list
        .iter()
        .filter_map(|i| Some((i["number"].as_u64()?, names(&i["labels"], "name"))))
        .collect();
    for pr in prs.iter_mut().filter(|p| p.files.len() >= FILES_LIMIT) {
        let number = pr.number.to_string();
        if let Ok(text) = gh(&words(&[
            "pr",
            "diff",
            &number,
            "--repo",
            repo,
            "--name-only",
        ])) {
            pr.files = text.lines().map(str::to_string).collect();
        }
    }
    let checks = parallel(&prs, |pr| diff_check(pr, rules, repo, gh));
    let waiting: Vec<(Pr, Vec<digest_eval::Reason>)> = prs
        .into_iter()
        .zip(checks)
        .map(|(pr, diff)| {
            let diff = diff.unwrap_or(DiffCheck::Failed);
            let reasons = digest_eval::reasons(&pr, rules, &issue_labels, &collaborators, diff);
            (pr, reasons)
        })
        .filter(|(_, reasons)| !reasons.is_empty())
        .collect();
    let notes = parallel(&waiting, |(pr, _)| read_notes(repo, pr.number, gh));
    let (mut entries, mut with_word) = (Vec::new(), 0);
    for ((pr, reasons), notes) in waiting.into_iter().zip(notes) {
        let notes = notes.ok_or_else(|| CoorError::Io("a GitHub read thread stopped".into()))??;
        let mut labels = pr.labels.clone();
        if digest_eval::best_priority(&labels, rules).is_none() {
            for n in &pr.linked {
                labels.extend(issue_labels.get(n).cloned().unwrap_or_default());
            }
        }
        let priority = digest_eval::best_priority(&labels, rules);
        let entry = digest_eval::evaluate(pr, reasons, &notes, rules, &collaborators, priority);
        if entry.word == digest_eval::Word::ForHead {
            with_word += 1;
        } else {
            entries.push(entry);
        }
    }
    digest_eval::sort(&mut entries);
    Ok((entries, with_word, notes_out))
}
