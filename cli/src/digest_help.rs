//! GitHub collection and broker PR-lease selection for `coor digest --help-wanted` (NeoTech/agent-swarm#529); GitHub reads reuse crate::digest_github, and PR leases use `file:pr/<N>` (`--pr <N>`) per NeoTech/agent-swarm#425.

use serde_json::{json, Value};

use crate::credentials;
use crate::digest::{load_rules, DigestArgs, Gh, DEFAULT_REPO};
use crate::digest_eval::{DiffCheck, Note};
use crate::digest_github::{
    diff_check, list_open_prs, parallel, read_collaborators, read_issue_labels_open,
    read_last_commits, resolve_overflow_files,
};
use crate::digest_help_audit::floor_path_hit;
pub(crate) use crate::digest_help_broker::with_retries;
pub(crate) use crate::digest_help_broker::LeaseBroker;
use crate::digest_help_broker::{run_started, start_within};
use crate::digest_help_caller::take_caller;
use crate::digest_help_claims::BrokerClaims;
use crate::digest_help_eval::{
    pre_skip, sort_wanted, CallerIdentity, HelpKind, WantedEntry, WantedFilter,
};
use crate::digest_help_order::front;
use crate::digest_help_outside::{self as outside, read_notes_checked};
use crate::digest_help_recheck::{recheck, release_own, Recheck};
use crate::digest_help_render::{
    merge_lease_json, notes_to_stderr, render_text, to_json, to_stderr,
};
use crate::digest_help_vendor as vendor;
use crate::digest_help_writer::{drop_commit_writers, has_writer_record};
use crate::digest_live::unchanged;
use crate::digest_riders_red::read_red_main;
use crate::digest_rules::DigestRules;
use crate::error::{one_line, CoorError};
use crate::http::Client;
use crate::settings;

/// How often `--take` reads the PRs when the chosen one changed (#634).
const TAKE_READS: usize = 3;

fn is_lease_held(err: &CoorError) -> bool {
    matches!(err, CoorError::Refused { status: 409, code, .. } if code == "lease_held")
}

pub(crate) fn check_pr_lease(answer: &Value, expected_key: &str) -> Result<(), CoorError> {
    let key = answer.get("key").and_then(Value::as_str);
    let has_text = |field: &str| answer.get(field).is_some_and(Value::is_string);
    if key == Some(expected_key) && has_text("expires_at") && has_text("lease_id") {
        Ok(())
    } else {
        Err(CoorError::Protocol(
            "the answer is not the lease object of the PR".into(),
        ))
    }
}

/// Collect and sort help-wanted PR entries for `repo`.
pub fn collect(
    repo: &str,
    rules: &DigestRules,
    caller: &CallerIdentity,
    filter: &WantedFilter,
    gh: Gh<'_>,
    now: i64,
) -> Result<(Vec<WantedEntry>, Vec<String>), CoorError> {
    let _ = filter.idle_bounds(rules)?;
    let mut notes_out = Vec::new();
    let mut prs = list_open_prs(repo, gh, &mut notes_out)?;
    let collaborators = read_collaborators(repo, gh)?;
    let (issue_labels, open) = read_issue_labels_open(repo, &prs, rules, gh, &mut notes_out)?;
    prs.retain(|pr| !filter.skip.contains(&pr.number) && !pre_skip(pr, rules, caller));
    // #592: the PR list has no commits; only a takeover needs their time.
    if filter.includes(HelpKind::Takeover) {
        read_last_commits(repo, &mut prs, rules, gh, &mut notes_out);
    }
    // #622: the wait of other_vendor_wait_hours starts at the last commit.
    vendor::read_commit_times(repo, &mut prs, rules, gh, &mut notes_out);
    // The diffs are read only for the audit list.
    let audits = rules.audit_safety_only && filter.includes(HelpKind::Audit);
    let unread = if audits {
        resolve_overflow_files(repo, &mut prs, gh)
    } else {
        Vec::new()
    };
    let notes_list: Vec<Option<Result<Vec<Note>, CoorError>>> = parallel(&prs, |pr| {
        read_notes_checked(repo, pr, &collaborators, rules, gh)
    });
    let diffs: Vec<DiffCheck> = if audits {
        parallel(&prs, |pr| diff_check(pr, rules, repo, gh))
            .into_iter()
            .zip(&prs)
            .map(|(res, pr)| match res {
                _ if unread.contains(&pr.number) => DiffCheck::Failed,
                Some(check) => check,
                None => DiffCheck::Failed,
            })
            .collect()
    } else {
        vec![DiffCheck::Clean; prs.len()]
    };
    let mut entries = Vec::new();
    for ((pr, notes), diff) in prs.into_iter().zip(notes_list).zip(diffs) {
        let notes: Vec<Note> =
            notes.ok_or_else(|| CoorError::Io("a GitHub read thread stopped".into()))??;
        notes_out.extend(vendor::own_account_note(&pr, &notes));
        notes_out.extend(vendor::caller_record_note(
            &pr,
            &notes,
            &collaborators,
            caller,
            rules,
        ));
        let wrote = has_writer_record(&notes, &collaborators, caller);
        let is_safety =
            floor_path_hit(&pr, rules) || matches!(diff, DiffCheck::Hit | DiffCheck::Failed);
        if let Some(entry) = outside::evaluate(
            pr,
            &notes,
            rules,
            &collaborators,
            &issue_labels,
            caller,
            filter,
            is_safety,
            now,
        )? {
            // #590: a writer of the PR gets no review and no audit of it.
            if !wrote || entry.kind == HelpKind::Takeover {
                entries.push(entry);
            }
        }
    }
    let mut entries = drop_commit_writers(repo, entries, caller, gh, &mut notes_out);
    // #588: the fix of a red main and the release list come first.
    let red_title = rules
        .riders
        .as_ref()
        .and_then(|r| r.red_main_title.as_deref());
    let red = match red_title {
        Some(title) if !entries.is_empty() => read_red_main(repo, title, gh)?,
        _ => Vec::new(),
    };
    for entry in &mut entries {
        entry.front = front(&entry.pr, rules, &issue_labels, &open, &red);
        entry.reason.insert_str(0, entry.front.prefix());
    }
    sort_wanted(&mut entries);
    Ok((entries, notes_out))
}

/// Run `coor digest --help-wanted` (read-only list or `--take` PR lease).
pub fn run(
    parsed: &DigestArgs,
    gh: Gh<'_>,
    now: i64,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<String, CoorError> {
    if let (Some(pr), Some(reason)) = (parsed.refuse, parsed.reason.as_deref()) {
        return crate::digest_help_refuse::run(parsed, pr, reason, env);
    }
    let filter = WantedFilter {
        kinds: parsed.kinds.clone(),
        idle_min_hours: parsed.idle_min_hours,
        idle_max_hours: parsed.idle_max_hours,
        skip: parsed.skip.clone(),
        capacity: parsed.capacity.unwrap_or_default(),
    };
    let jq = crate::jq::compile_option(parsed.jq.as_deref())?;
    if parsed.take {
        return run_take(parsed, &filter, gh, now, env);
    }
    if let Some(pr) = parsed.started {
        return run_started(parsed, pr, env);
    }
    let agent = match parsed.agent.clone() {
        Some(agent) => Some(agent),
        None => settings::agent_id_only(&parsed.overrides, env)?,
    };
    let caller = CallerIdentity {
        agent,
        account: parsed.account.clone(),
    };
    let (rules, source) = load_rules(parsed, gh)?;
    let (mut entries, mut notes) = collect(&parsed.repo, &rules, &caller, &filter, gh, now)?;
    // #622: with --vendor the list has only what the caller may take.
    if parsed.vendor.is_some() {
        entries = vendor::for_caller(entries, parsed.vendor, &rules, now, &mut notes);
    }
    if parsed.json || jq.is_some() {
        notes_to_stderr(&notes);
    }
    if let Some(jq) = jq {
        let line = format!("{}\n", to_json(&entries));
        return jq.render_lines(&line);
    }
    if parsed.json {
        return Ok(format!("{}\n", to_json(&entries)));
    }
    Ok(render_text(
        &parsed.repo,
        &source.label(),
        now,
        &entries,
        &notes,
    ))
}

fn run_take(
    parsed: &DigestArgs,
    filter: &WantedFilter,
    gh: Gh<'_>,
    now: i64,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<String, CoorError> {
    if !filter.any() {
        return Err(CoorError::NoWork(
            "--capacity permits none of the kinds that you ask for".into(),
        ));
    }
    let settings = settings::load(&parsed.overrides, env)?;
    let mut effective = parsed.clone();
    effective.repo = take_repo(parsed, settings.channel.as_str())?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let client = Client::new(&settings.endpoint, &settings.channel, &token);
    // Query the broker first so a broker failure avoids GitHub reads.
    let leases_answer = LeaseBroker::leases(&client)?;
    let claims = BrokerClaims::parse(&leases_answer)?;

    let caller = take_caller(
        parsed.agent.clone().or_else(|| settings.agent_id.clone()),
        parsed.account.clone(),
        || with_retries(|| client.get_json("identity")),
    )?;
    let (rules, _) = load_rules(&effective, gh)?;
    let start = start_within(&settings.endpoint);
    let live = |entry: &WantedEntry| unchanged(&effective.repo, &entry.pr, gh);
    for _ in 0..TAKE_READS {
        let (entries, mut notes) = collect(&effective.repo, &rules, &caller, filter, gh, now)?;
        // #622: skip a PR whose review by the caller would not count.
        let entries = vendor::for_caller(entries, parsed.vendor, &rules, now, &mut notes);
        notes_to_stderr(&notes);
        let candidates: Vec<WantedEntry> = entries
            .into_iter()
            .filter(|entry| !claims.blocks(entry))
            .collect();
        if candidates.is_empty() {
            return Err(CoorError::NoWork(
                "no PR needs help: each eligible PR is leased, held or handled".into(),
            ));
        }
        if let Some(taken) = take_live(&client, &candidates, start, &live)? {
            return Ok(taken);
        }
    }
    Err(CoorError::NoWork(format!(
        "the chosen PR changed during each of {TAKE_READS} reads; run the command again"
    )))
}

/// The repository that `--take` reads: the channel of the leases. An
/// explicit `--repo` for another repository is refused before any broker
/// call: its PRs would be leased in the wrong channel
/// (`file:pr/<N>` of the channel names a PR of the channel's repository).
pub(crate) fn take_repo(parsed: &DigestArgs, channel: &str) -> Result<String, CoorError> {
    if !parsed.repo_explicit && parsed.repo == DEFAULT_REPO {
        return Ok(channel.to_string());
    }
    if parsed.repo.eq_ignore_ascii_case(channel) {
        return Ok(parsed.repo.clone());
    }
    Err(CoorError::Usage(format!(
        "the PR leases are in the channel {}, but --repo is {}; give --channel {} or no --repo",
        one_line(channel),
        one_line(&parsed.repo),
        one_line(&parsed.repo)
    )))
}

/// [`take_live`] without the check at GitHub.
#[cfg(test)]
pub(crate) fn take_first(
    broker: &dyn LeaseBroker,
    candidates: &[WantedEntry],
    start_within: Option<u64>,
) -> Result<String, CoorError> {
    take_live(broker, candidates, start_within, &|_| Ok(true))?
        .ok_or_else(|| CoorError::NoWork("a candidate changed".into()))
}

/// Lease `file:pr/<N>` on the first free candidate. The broker does not check
/// a queue entry or a linked issue, and an older broker checks only the new
/// key, so for each kind the leases are read again after the take:
/// when another claim on the PR (or on a linked issue of a takeover) came
/// in while GitHub was read, the PR lease goes back and the next candidate
/// is tried. A lease that is lost at that read is not released: the key can
/// belong to another agent.
///
/// `start_within`: the start limit in seconds (#589), or None for a broker
/// without `take-start`. The take then ends unless `--started` confirms it.
///
/// `live` checks each candidate at GitHub before its take (#634): the list
/// can be a minute old. `None`: that PR changed; read the list again.
pub(crate) fn take_live(
    broker: &dyn LeaseBroker,
    candidates: &[WantedEntry],
    start_within: Option<u64>,
    live: &dyn Fn(&WantedEntry) -> Result<bool, CoorError>,
) -> Result<Option<String>, CoorError> {
    for entry in candidates {
        if !live(entry)? {
            return Ok(None);
        }
        let key = format!("file:pr/{}", entry.pr.number);
        let mut payload = json!({
            "key": key,
            "kind": "file",
            "pr": entry.pr.number,
        });
        if let Some(seconds) = start_within {
            payload["start_within_s"] = json!(seconds);
        }
        let answer = match broker.take(&payload) {
            Ok(answer) => answer,
            Err(err) if is_lease_held(&err) => continue,
            Err(err) => return Err(err),
        };
        check_pr_lease(&answer, &key)?;
        match broker.leases().and_then(|v| recheck(&v, entry, &answer)) {
            Ok(Recheck::Held) => {}
            Ok(Recheck::Lost) => continue,
            Ok(Recheck::Contested) => {
                release_own(broker, &key, &answer)?;
                continue;
            }
            Err(err) => {
                if let Err(release) = release_own(broker, &key, &answer) {
                    to_stderr(&format!("the lease {key} was not released: {release}"));
                }
                return Err(err);
            }
        }
        return Ok(Some(format!("{}\n", merge_lease_json(answer, entry))));
    }
    Err(CoorError::NoWork(format!(
        "no PR is free: each of the {} candidate(s) got a lease in this moment",
        candidates.len()
    )))
}

#[cfg(test)]
#[path = "digest_help_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "digest_help_run_tests.rs"]
mod run_tests;

#[cfg(test)]
#[path = "digest_help_review_fix_tests.rs"]
mod review_fix_tests;

#[cfg(test)]
#[path = "digest_help_commit_tests.rs"]
mod commit_tests;

#[cfg(test)]
#[path = "digest_help_recheck_tests.rs"]
mod recheck_tests;

#[cfg(test)]
#[path = "digest_help_broker_tests.rs"]
mod broker_tests;
