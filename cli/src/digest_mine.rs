//! `coor digest --mine` (NeoTech/agent-swarm#421): what changed on the PRs of one author since the last run of this settings folder, one line for each change, newest first; GitHub data from crate::digest_mine_github (GitHub CLI manual, REST timeline route).

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use crate::digest::{bad, is_login, words, Gh};
use crate::digest_mine_github::short;
pub use crate::digest_mine_github::{
    parse_list, parse_timeline, Change, Check, MinePr, PR_FIELDS, TIMELINE_JQ,
};
use crate::digest_mine_state::{self as state, LastRun, SeenPr};
use crate::error::{one_line, CoorError};
use crate::merge_audit::format_time;

/// The window of the first run: the last 24 hours.
pub const FIRST_WINDOW: i64 = 24 * 3600;
/// A run reads again this many seconds before the last run: GitHub can
/// show an event some time after its own time stamp.
pub const OVERLAP: i64 = 600;
/// The limit of the PR list. A list of this size can be cut.
const LIST_LIMIT: usize = 1000;
/// The longest title on a change line.
const TITLE_CHARS: usize = 48;

/// The changes of the state of the open PRs since the last run (a new PR,
/// a new head without a commit line, a conflict that comes or goes) and
/// the checks that completed in the window.
fn state_changes(pr: &MinePr, prev: Option<&SeenPr>, from: i64, now: i64) -> Vec<Change> {
    let n = pr.number;
    let line = |at: i64, what: String, key: String| Change {
        at,
        pr: n,
        what,
        url: String::new(),
        key,
        sha: String::new(),
    };
    let mut out = Vec::new();
    if prev.is_none() && pr.created_at >= from {
        out.push(line(pr.created_at, "opened".into(), format!("{n} opened")));
    }
    if prev.is_some_and(|p| !p.head.is_empty() && p.head != pr.head) {
        out.push(line(
            now,
            format!("new head {}", short(&pr.head)),
            format!("{n} head {}", pr.head),
        ));
    }
    let before = prev.map_or("", |p| p.mergeable.as_str());
    let base = if pr.base.is_empty() {
        "the base"
    } else {
        &pr.base
    };
    if pr.mergeable == "CONFLICTING" && before != "CONFLICTING" {
        out.push(line(
            now,
            format!("conflicts with {base}: merge {base} in"),
            format!("{n} conflict {}", pr.head),
        ));
    } else if before == "CONFLICTING" && pr.mergeable == "MERGEABLE" {
        out.push(line(
            now,
            format!("no conflict with {base} now"),
            format!("{n} no conflict {}", pr.head),
        ));
    }
    for check in pr.checks.iter().filter(|c| c.at >= from) {
        let mut change = line(
            check.at,
            format!("CI {}: {}", check.name, check.result),
            format!("{n} ci {} {} {}", check.name, check.at, check.url),
        );
        change.url = check.url.clone();
        out.push(change);
    }
    out
}

/// The changes since the last run, newest first, and the state to store.
/// `timelines` holds the timeline of each PR that was read.
pub fn changes(
    prs: &[MinePr],
    last: Option<&LastRun>,
    timelines: &HashMap<u64, Vec<Change>>,
    now: i64,
) -> (Vec<Change>, LastRun) {
    let from = last.map_or(now - FIRST_WINDOW, |l| l.at - OVERLAP);
    let seen_before = last.map(|l| &l.seen);
    let prev = |n: u64| last.and_then(|l| l.prs.get(&n));
    let mut candidates: Vec<Change> = Vec::new();
    for events in timelines.values() {
        candidates.extend(events.iter().filter(|c| c.at >= from).cloned());
    }
    for pr in prs {
        let mut found = state_changes(pr, prev(pr.number), from, now);
        let committed = candidates
            .iter()
            .any(|c| c.pr == pr.number && !c.sha.is_empty() && c.sha == pr.head);
        if committed {
            found.retain(|c| !c.what.starts_with("new head "));
        }
        candidates.extend(found);
    }
    let open: BTreeSet<u64> = prs.iter().map(|p| p.number).collect();
    for (number, _) in last.map(|l| l.prs.iter()).into_iter().flatten() {
        let ended = candidates.iter().any(|c| {
            c.pr == *number && (c.what.starts_with("merged ") || c.what.starts_with("closed "))
        });
        if !open.contains(number) && !ended {
            candidates.push(Change {
                at: now,
                pr: *number,
                what: "left the open list".into(),
                url: String::new(),
                key: format!("{number} gone"),
                sha: String::new(),
            });
        }
    }
    let seen: BTreeSet<String> = candidates
        .iter()
        .filter(|c| c.at >= now - OVERLAP)
        .map(|c| c.key.clone())
        .collect();
    let mut listed: Vec<Change> = candidates
        .into_iter()
        .filter(|c| !seen_before.is_some_and(|s| s.contains(&c.key)))
        .collect();
    listed.sort_by(|a, b| {
        (b.at, b.pr, &a.what)
            .cmp(&(a.at, a.pr, &b.what))
            .then_with(|| a.key.cmp(&b.key))
    });
    listed.dedup_by(|a, b| a.key == b.key);
    let prs = prs
        .iter()
        .map(|p| {
            // GitHub gives UNKNOWN while it computes the state (after a
            // push or a new head of the base): keep the last known state, so
            // that a conflict line is not lost or given twice.
            let known = p.mergeable == "MERGEABLE" || p.mergeable == "CONFLICTING";
            let mergeable = match prev(p.number) {
                Some(old) if !known => old.mergeable.clone(),
                _ => p.mergeable.clone(),
            };
            let seen = SeenPr {
                title: p.title.clone(),
                head: p.head.clone(),
                base: p.base.clone(),
                mergeable,
            };
            (p.number, seen)
        })
        .collect();
    (listed, LastRun { at: now, prs, seen })
}

fn title(text_in: &str) -> String {
    let flat = one_line(text_in);
    if flat.chars().count() <= TITLE_CHARS {
        return flat;
    }
    let cut: String = flat.chars().take(TITLE_CHARS - 3).collect();
    format!("{cut}...")
}

/// The text: a header and one line for each change.
pub fn render(
    repo: &str,
    author: &str,
    now: i64,
    last: Option<&LastRun>,
    listed: &[Change],
    titles: &HashMap<u64, String>,
) -> String {
    let since = match last {
        Some(l) => format!("since the last run at {}", format_time(l.at)),
        None => format!(
            "first run: the last 24 hours, since {}",
            format_time(now - FIRST_WINDOW)
        ),
    };
    let count: BTreeSet<u64> = listed.iter().map(|c| c.pr).collect();
    let plural =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut out = format!(
        "coor digest --mine of {repo} for {} at {} ({since}; read-only)\n{} on {}, newest first.\n",
        one_line(author),
        format_time(now),
        plural(listed.len(), "change", "changes"),
        plural(count.len(), "PR", "PRs")
    );
    for change in listed {
        let name = titles.get(&change.pr).map(|t| title(t)).unwrap_or_default();
        let mut line = format!(
            "{} #{} {} · {name}",
            format_time(change.at),
            change.pr,
            one_line(&change.what)
        );
        if !change.url.is_empty() {
            line.push_str(&format!(" · {}", one_line(&change.url)));
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// Run `coor digest --mine` for this repository and author (`None`: the
/// login of the GitHub CLI), with the state in this settings folder.
pub fn run_with(
    repo: &str,
    author: Option<&str>,
    home: &Path,
    gh: Gh<'_>,
    now: i64,
) -> Result<String, CoorError> {
    let author = match author {
        Some(login) => login.to_string(),
        None => gh(&words(&["api", "user", "--jq", ".login"]))?
            .trim()
            .to_string(),
    };
    if !is_login(&author) {
        return Err(bad("no valid login for this account"));
    }
    let key = state::key(repo, &author);
    let last = state::load(home, &key)?;
    let limit = LIST_LIMIT.to_string();
    let list = words(&[
        "pr", "list", "--repo", repo, "--state", "open", "--author", &author, "--limit", &limit,
        "--json", PR_FIELDS,
    ]);
    let prs = parse_list(&gh(&list)?)?;
    let from = last.as_ref().map_or(now - FIRST_WINDOW, |l| l.at - OVERLAP);
    let mut read: Vec<u64> = prs
        .iter()
        .filter(|p| p.updated_at >= from)
        .map(|p| p.number)
        .collect();
    let open: BTreeSet<u64> = prs.iter().map(|p| p.number).collect();
    if let Some(last) = &last {
        read.extend(last.prs.keys().filter(|n| !open.contains(n)));
    }
    let mut timelines = HashMap::new();
    for number in read {
        let path = format!("repos/{repo}/issues/{number}/timeline");
        let lines = gh(&words(&["api", "--paginate", &path, "--jq", TIMELINE_JQ]))?;
        timelines.insert(number, parse_timeline(number, &lines)?);
    }
    let (listed, next) = changes(&prs, last.as_ref(), &timelines, now);
    let mut titles: HashMap<u64, String> = last
        .iter()
        .flat_map(|l| l.prs.iter().map(|(n, p)| (*n, p.title.clone())))
        .collect();
    titles.extend(prs.iter().map(|p| (p.number, p.title.clone())));
    let mut out = render(repo, &author, now, last.as_ref(), &listed, &titles);
    if prs.len() >= LIST_LIMIT {
        out.push_str(&format!(
            "note: GitHub gave {LIST_LIMIT} PRs, the limit; the list can be cut\n"
        ));
    }
    state::save(home, &key, next)?;
    Ok(out)
}

#[cfg(test)]
#[path = "digest_mine_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "digest_mine_recorded_tests.rs"]
mod recorded_tests;
