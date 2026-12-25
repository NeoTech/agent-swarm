//! The broker and GitHub side of `coor queue merge audit` (issue #187): log replay from docs/protocol.md section 5, the PR list through the GitHub CLI as a child process, and one channel message for each finding (section 6 retry keys).

use std::time::Duration;

use serde_json::Value;

use crate::args::SETTINGS_USAGE;
use crate::error::CoorError;
use crate::http::{Client, ReplayPage};
use crate::issue_source::{run_program, ENV_GH};
use crate::merge_audit::{
    finding_line, finding_nonce, gh_args, parse, parse_merges, queue_record, verdict, QueueRecord,
    Verdict, GH_LIMIT, LEAD_SECS, MAX_SINCE_SECS, USAGE,
};
use crate::pick_issue::parse_time;
use crate::{credentials, next, settings};

/// The number of messages in one replay request (the broker maximum).
const PAGE: u32 = 500;
/// A guard against a broker that never ends its log.
const MAX_PAGES: usize = 20_000;

fn message_time(message: &Value) -> Option<i64> {
    message["ts"].as_str().and_then(parse_time)
}

/// Read the merge queue events of the log from the broker time `from` to
/// the end. A binary search on the sequence numbers finds the start, so
/// the older part of the log is not read. The second value is the start of
/// the time that the log covers, when the broker deleted older messages.
pub fn read_records(
    replay: &dyn Fn(u64, u32) -> Result<ReplayPage, CoorError>,
    from: i64,
    now: i64,
) -> Result<(Vec<QueueRecord>, Option<i64>), CoorError> {
    let first = replay(0, 1)?;
    let covered_from = first.gap.map(|_| now.saturating_sub(MAX_SINCE_SECS));
    // True when the first message after `after` is at or after `from`, or
    // when there is none. A message without a time counts as late, so the
    // search starts earlier, never later.
    let late = |after: u64| -> Result<bool, CoorError> {
        let page = replay(after, 1)?;
        Ok(page
            .messages
            .first()
            .is_none_or(|m| message_time(m).is_none_or(|t| t >= from)))
    };
    let (mut low, mut high) = (0, first.last_seq);
    while low < high {
        let mid = low + (high - low) / 2;
        if late(mid)? {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let mut records = Vec::new();
    let mut after = low;
    for _ in 0..MAX_PAGES {
        let page = replay(after, PAGE)?;
        let Some(last) = page.messages.last() else {
            return Ok((records, covered_from));
        };
        let next = last["seq"]
            .as_u64()
            .filter(|seq| *seq > after)
            .ok_or_else(|| CoorError::Protocol("the replay answer did not move forward".into()))?;
        records.extend(page.messages.iter().filter_map(queue_record));
        after = next;
    }
    Err(CoorError::Protocol(
        "the channel log did not end after the page limit".into(),
    ))
}

/// Run `coor queue merge audit`. The answer is the report text.
pub fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let parsed = parse(args)?;
    if parsed.help {
        return Ok(format!("{USAGE}\n{SETTINGS_USAGE}"));
    }
    let settings = settings::load(&parsed.overrides, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let repo = parsed
        .repo
        .as_ref()
        .unwrap_or(&settings.channel)
        .as_str()
        .to_string();
    let base = parsed.base.as_str();
    let now = next::system_now();
    let since = now.saturating_sub(parsed.since_secs);
    let program = env(ENV_GH)
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| "gh".into());
    let text = run_program(
        &program,
        &gh_args(&repo, base, since),
        Duration::from_secs(120),
    )?;
    let merges = parse_merges(&text, base, since)?;
    let client = Client::new(&settings.endpoint, &settings.channel, &token);
    let (records, covered_from) = if merges.is_empty() {
        (Vec::new(), None)
    } else {
        read_records(
            &|after, limit| client.replay(after, limit),
            since.saturating_sub(LEAD_SECS),
            now,
        )?
    };
    let mut out = String::new();
    let (mut outside, mut uncovered, mut posted) = (0, 0, 0);
    for merge in &merges {
        let found = verdict(merge, base, &records, covered_from);
        match found {
            Verdict::Queued => continue,
            Verdict::NotCovered => uncovered += 1,
            _ => outside += 1,
        }
        let line = finding_line(&repo, base, merge, found);
        out.push_str(&line);
        out.push('\n');
        if parsed.post && found != Verdict::NotCovered {
            let body = format!("merge audit, report only: {line}");
            client.post_message("all", &body, &finding_nonce(merge), false)?;
            posted += 1;
        }
    }
    if merges.len() >= GH_LIMIT {
        out.push_str(&format!(
            "note: GitHub gave {GH_LIMIT} PRs, the limit; the list can be cut. Use a shorter --since.\n"
        ));
    }
    out.push_str(&format!(
        "merge audit of {repo} into {base} since {}: {} merges, {outside} outside the queue, {uncovered} not covered by the log (report only)\n",
        crate::merge_audit::format_time(since),
        merges.len()
    ));
    if parsed.post {
        out.push_str(&format!("posted {posted} channel messages\n"));
    }
    Ok(token.scrub(&out))
}
