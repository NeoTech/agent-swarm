//! `coor queue merge audit`: report the merges into a base branch that have no merge queue lease in the channel log (issue #187, report only); PR list from the GitHub CLI manual (`gh pr list --json`), queue events from docs/protocol.md sections 5 and 20.

use serde_json::Value;

use crate::args::{no_value, settings_option, unknown, Word, Words};
use crate::error::{one_line, CoorError};
use crate::pick_issue::parse_time;
use crate::settings::Overrides;

pub const USAGE: &str = "\
Usage: coor queue merge audit [--repo <owner/repo>] [--base <branch>] [--since <age>] [--post] [settings]

Report each PR merged into the base branch that has no merge queue lease in
the channel log. The report blocks nothing. A person who merges by hand is not
bound by the queue rule, so a finding is \"outside the queue\", not an error.

  --repo <owner/repo>  the GitHub repository (default: the channel name)
  --base <branch>      the base branch (default: main)
  --since <age>        how far back: <N>m, <N>h or <N>d, at most 14d (default: 24h)
  --post               also send one channel message for each finding
                       (needs a sender token; a repeat run sends no duplicate)

The PR list comes from the GitHub CLI (`gh`, or the program in COOR_GH) with
its own login. The channel log keeps 14 days of events.
";

/// The longest window: the broker keeps the log for 14 days.
pub const MAX_SINCE_SECS: i64 = 14 * 24 * 3600;
/// A merge lease is taken at most this long before the merge: the hard limit
/// of a merge lease (10 minutes) and 5 minutes of clock difference.
pub const LEAD_SECS: i64 = 15 * 60;
/// The clock difference between GitHub and the broker that is accepted.
pub const SKEW_SECS: i64 = 5 * 60;
/// The limit of `gh pr list`. A list of this size can be cut.
pub const GH_LIMIT: usize = 1000;

/// The parsed options.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditArgs {
    pub overrides: Overrides,
    pub repo: Option<String>,
    pub base: String,
    pub since_secs: i64,
    pub post: bool,
    pub help: bool,
}

/// Read `<N>m`, `<N>h` or `<N>d` as seconds, from 1 minute to 14 days.
pub fn parse_since(text: &str) -> Option<i64> {
    let (number, unit) = text.split_at(text.len().checked_sub(1)?);
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let scale = match unit {
        "m" => 60,
        "h" => 3600,
        "d" => 86_400,
        _ => return None,
    };
    number
        .parse::<i64>()
        .ok()?
        .checked_mul(scale)
        .filter(|secs| (60..=MAX_SINCE_SECS).contains(secs))
}

/// Parse the words after `coor queue merge audit`.
pub fn parse(args: &[String]) -> Result<AuditArgs, CoorError> {
    let mut parsed = AuditArgs {
        base: "main".into(),
        since_secs: 24 * 3600,
        ..AuditArgs::default()
    };
    let mut seen = Vec::new();
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        let (name, inline) = match word {
            Word::Plain(_) => {
                return Err(CoorError::Usage("queue merge audit takes no word".into()))
            }
            Word::Option(name, inline) => (name, inline),
        };
        if ["repo", "base", "since", "post"].contains(&name.as_str()) {
            if seen.contains(&name) {
                return Err(CoorError::Usage(format!("repeated option --{name}")));
            }
            seen.push(name.clone());
        }
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                parsed.help = true;
            }
            "post" => {
                no_value(&name, &inline)?;
                parsed.post = true;
            }
            "repo" => {
                let repo = words.value(&name, inline)?;
                if !is_repo(&repo) {
                    return Err(CoorError::Usage("--repo needs <owner>/<repo>".into()));
                }
                parsed.repo = Some(repo);
            }
            "base" => {
                let base = words.value(&name, inline)?;
                if !is_branch(&base) {
                    return Err(CoorError::Usage("--base needs a branch name".into()));
                }
                parsed.base = base;
            }
            "since" => {
                let value = words.value(&name, inline)?;
                parsed.since_secs = parse_since(&value).ok_or_else(|| {
                    CoorError::Usage("--since needs <N>m, <N>h or <N>d, from 1m to 14d".into())
                })?;
            }
            _ => {
                if !settings_option(&mut parsed.overrides, &mut words, &name, inline)? {
                    return Err(unknown("queue merge audit", &name));
                }
            }
        }
    }
    Ok(parsed)
}

fn is_repo(text: &str) -> bool {
    let mut parts = text.split('/');
    let ok = |part: Option<&str>| {
        part.is_some_and(|p| {
            !p.is_empty()
                && p.len() <= 100
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
    };
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

fn is_branch(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 200
        && !text.starts_with('-')
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))
}

/// Days from 1970-01-01 to a civil date, inverse (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Seconds from 1970-01-01 UTC as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn format_time(secs: i64) -> String {
    let (year, month, day) = civil_from_days(secs.div_euclid(86_400));
    let rest = secs.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The arguments of the GitHub CLI: the PRs merged into `base` since `since`.
pub fn gh_args(repo: &str, base: &str, since: i64) -> Vec<String> {
    [
        "pr".to_string(),
        "list".into(),
        "--repo".into(),
        repo.into(),
        "--state".into(),
        "merged".into(),
        "--base".into(),
        base.into(),
        "--search".into(),
        format!("merged:>={}", format_time(since)),
        "--limit".into(),
        GH_LIMIT.to_string(),
        "--json".into(),
        "number,headRefOid,baseRefName,mergedAt,mergedBy".into(),
    ]
    .to_vec()
}

/// One merged PR from GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merge {
    pub pr: u64,
    pub head: String,
    pub merged_at: i64,
    /// The GitHub login that merged, if GitHub gives one.
    pub merged_by: Option<String>,
}

/// Read the JSON of `gh pr list`. Only the PRs into `base`, merged at or
/// after `since`, are kept. An entry with a bad field is a clean error.
pub fn parse_merges(text: &str, base: &str, since: i64) -> Result<Vec<Merge>, CoorError> {
    let bad = |what: &str| CoorError::Protocol(format!("the PR list from GitHub has {what}"));
    let list: Vec<Value> = serde_json::from_str(text).map_err(|_| bad("no JSON list"))?;
    let mut merges = Vec::new();
    for item in &list {
        let pr = item["number"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(|| bad("an entry without a PR number"))?;
        let merged_at = item["mergedAt"]
            .as_str()
            .and_then(parse_time)
            .ok_or_else(|| bad("an entry without a merge time"))?;
        if item["baseRefName"].as_str() != Some(base) || merged_at < since {
            continue;
        }
        let login = item["mergedBy"]["login"].as_str();
        merges.push(Merge {
            pr,
            head: item["headRefOid"]
                .as_str()
                .unwrap_or("")
                .to_ascii_lowercase(),
            merged_at,
            merged_by: login.map(|l| one_line(l).chars().take(64).collect()),
        });
    }
    merges.sort_by_key(|m| (m.merged_at, m.pr));
    Ok(merges)
}

/// One merge queue event of the broker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueRecord {
    pub event: String,
    pub pr: u64,
    pub head: String,
    pub base: String,
    pub at: i64,
}

/// The merge queue event in a log message, if the message is one. Only
/// events written by the broker count: a client cannot send an event.
pub fn queue_record(message: &Value) -> Option<QueueRecord> {
    if message["kind"] != "event" || message["from"] != "broker" {
        return None;
    }
    let event = message["event"].as_str()?;
    if !["queue_enqueued", "queue_taken", "queue_released"].contains(&event) {
        return None;
    }
    let body: Value = serde_json::from_str(message["body"].as_str()?).ok()?;
    if body["kind"] != "merge" {
        return None;
    }
    Some(QueueRecord {
        event: event.into(),
        pr: body["pr"].as_u64()?,
        head: body["head"].as_str()?.to_string(),
        base: body["base"].as_str()?.to_string(),
        at: message["ts"].as_str().and_then(parse_time)?,
    })
}

/// What the log shows for one merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// A merge lease for this PR, head and base near the merge time.
    Queued,
    /// No merge queue event for the PR near the merge time.
    NoEntry,
    /// The PR was enqueued, but no merge lease was taken.
    NotTaken,
    /// A merge lease was taken for a different head.
    OtherHead,
    /// The log does not reach back to the merge time.
    NotCovered,
}

impl Verdict {
    pub fn text(self) -> &'static str {
        match self {
            Verdict::Queued => "queued",
            Verdict::NoEntry => "no merge queue entry",
            Verdict::NotTaken => "enqueued, but no merge lease was taken",
            Verdict::OtherHead => "the merge lease was for a different head",
            Verdict::NotCovered => "the channel log does not reach back to this merge",
        }
    }
}

/// Compare one merge with the queue events. `covered_from` is the broker time
/// of the oldest kept message when the broker deleted older messages.
pub fn verdict(
    merge: &Merge,
    base: &str,
    records: &[QueueRecord],
    covered_from: Option<i64>,
) -> Verdict {
    let near: Vec<&QueueRecord> = records
        .iter()
        .filter(|r| {
            r.pr == merge.pr
                && r.base == base
                && r.at >= merge.merged_at.saturating_sub(LEAD_SECS)
                && r.at <= merge.merged_at.saturating_add(SKEW_SECS)
        })
        .collect();
    let leased = |r: &&QueueRecord| r.event != "queue_enqueued";
    if near.iter().any(|r| leased(r) && r.head == merge.head) {
        return Verdict::Queued;
    }
    if covered_from.is_some_and(|from| merge.merged_at.saturating_sub(LEAD_SECS) < from) {
        return Verdict::NotCovered;
    }
    if near.iter().any(leased) {
        Verdict::OtherHead
    } else if near.is_empty() {
        Verdict::NoEntry
    } else {
        Verdict::NotTaken
    }
}

/// The finding line for one merge.
pub fn finding_line(repo: &str, base: &str, merge: &Merge, verdict: Verdict) -> String {
    let label = if verdict == Verdict::NotCovered {
        "not covered"
    } else {
        "outside the queue"
    };
    format!(
        "{label}: {repo}#{} merged into {base} by {} at {}: {}",
        merge.pr,
        merge.merged_by.as_deref().unwrap_or("an unknown account"),
        format_time(merge.merged_at),
        verdict.text()
    )
}

/// The retry key of the channel message for one finding. The same finding
/// gets the same key, so a repeat run sends no second message.
pub fn finding_nonce(merge: &Merge) -> String {
    let head: String = merge
        .head
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(12)
        .collect();
    format!("merge-audit-{}-{head}-{}", merge.pr, merge.merged_at)
}

#[cfg(test)]
#[path = "merge_audit_tests.rs"]
mod tests;

pub use crate::merge_audit_run::{read_records, run};
