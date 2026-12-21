//! GitHub collection and broker PR-lease selection for `coor digest --help-wanted` (NeoTech/agent-swarm#529); GitHub reads reuse crate::digest_github, and PR leases use `file:pr/<N>` (`--pr <N>`) per NeoTech/agent-swarm#425.

use std::collections::HashSet;
use std::time::Duration;

use serde_json::{json, Value};

use crate::credentials;
use crate::digest::{load_rules, DigestArgs, Gh, DEFAULT_REPO};
use crate::digest_eval::{safety_path_hit, DiffCheck, Note};
use crate::digest_github::{
    diff_check, list_open_prs, parallel, read_collaborators, read_issue_labels, read_notes,
    resolve_overflow_files,
};
use crate::digest_help_eval::{
    evaluate_candidate, pre_skip, sort_wanted, CallerIdentity, HelpKind, WantedEntry, WantedFilter,
};
use crate::digest_help_render::{merge_lease_json, render_text, to_json};
use crate::digest_rules::DigestRules;
use crate::error::{one_line, CoorError};
use crate::http::Client;
use crate::lease_key::percent_encode;
use crate::settings;

/// Retry budget for broker lease calls, matching `coor next` / `coor lease`.
const ATTEMPTS: u32 = 3;
const RETRY_WAIT: Duration = Duration::from_millis(500);

fn with_retries(call: impl Fn() -> Result<Value, CoorError>) -> Result<Value, CoorError> {
    let mut wait = RETRY_WAIT;
    let mut attempt = 1;
    loop {
        match call() {
            Err(err) if err.is_transient() && attempt < ATTEMPTS => {
                std::thread::sleep(wait);
                wait *= 2;
                attempt += 1;
            }
            result => return result,
        }
    }
}

fn is_lease_held(err: &CoorError) -> bool {
    matches!(err, CoorError::Refused { status: 409, code, .. } if code == "lease_held")
}

fn check_pr_lease(answer: &Value, expected_key: &str) -> Result<(), CoorError> {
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

/// Live PR and issue locks returned by `GET .../leases`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrokerClaims {
    pub taken_prs: HashSet<u64>,
    pub taken_issues: HashSet<u64>,
}

impl BrokerClaims {
    pub fn parse(answer: &Value) -> Result<Self, CoorError> {
        let leases = answer
            .get("leases")
            .and_then(Value::as_array)
            .ok_or_else(|| CoorError::Protocol("the answer has no valid 'leases' list".into()))?;
        let mut claims = BrokerClaims::default();
        for lease in leases {
            let Some(key) = lease.get("key").and_then(Value::as_str) else {
                continue;
            };
            if let Some(n) = key
                .strip_prefix("file:pr/")
                .and_then(crate::lease_key::parse_number)
            {
                claims.taken_prs.insert(n);
            } else if let Some(n) = key
                .strip_prefix("issue:")
                .and_then(crate::lease_key::parse_number)
            {
                claims.taken_issues.insert(n);
                claims.taken_prs.insert(n);
            }
            if let Some(pr) = lease.get("pr").and_then(Value::as_u64) {
                claims.taken_prs.insert(pr);
            }
        }
        if let Some(entries) = answer
            .get("queue")
            .and_then(|q| q.get("entries"))
            .and_then(Value::as_array)
        {
            for entry in entries {
                if let Some(pr) = entry.get("pr").and_then(Value::as_u64) {
                    claims.taken_prs.insert(pr);
                }
            }
        }
        Ok(claims)
    }

    pub fn blocks(&self, entry: &WantedEntry) -> bool {
        self.taken_prs.contains(&entry.pr.number) || self.blocks_linked(entry)
    }

    /// True for a takeover whose linked issue has a lease.
    pub fn blocks_linked(&self, entry: &WantedEntry) -> bool {
        entry.kind == HelpKind::Takeover
            && entry
                .pr
                .linked
                .iter()
                .any(|issue| self.taken_issues.contains(issue))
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
    let issue_labels = read_issue_labels(repo, &prs, rules, gh, &mut notes_out)?;
    prs.retain(|pr| !pre_skip(pr, rules, caller));
    let unread = if rules.audit_safety_only {
        resolve_overflow_files(repo, &mut prs, gh)
    } else {
        Vec::new()
    };
    let notes_list: Vec<Option<Result<Vec<Note>, CoorError>>> =
        parallel(&prs, |pr| read_notes(repo, pr.number, gh));
    let diffs: Vec<DiffCheck> = if rules.audit_safety_only {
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
        let is_safety =
            safety_path_hit(&pr, rules) || matches!(diff, DiffCheck::Hit | DiffCheck::Failed);
        if let Some(entry) = evaluate_candidate(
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
            entries.push(entry);
        }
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
    let filter = WantedFilter {
        kinds: parsed.kinds.clone(),
        idle_min_hours: parsed.idle_min_hours,
        idle_max_hours: parsed.idle_max_hours,
    };
    let jq = crate::jq::compile_option(parsed.jq.as_deref())?;
    if parsed.take {
        return run_take(parsed, &filter, gh, now, env);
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
    let (entries, notes) = collect(&parsed.repo, &rules, &caller, &filter, gh, now)?;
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
    let settings = settings::load(&parsed.overrides, env)?;
    let mut effective = parsed.clone();
    effective.repo = take_repo(parsed, settings.channel.as_str())?;
    let token = credentials::load_channel(&settings.home, &settings.channel)?;
    let client = Client::new(&settings.endpoint, &settings.channel, &token);
    // Query the broker first so a broker failure avoids GitHub reads.
    let leases_answer = LeaseBroker::leases(&client)?;
    let claims = BrokerClaims::parse(&leases_answer)?;

    let caller = CallerIdentity {
        agent: parsed.agent.clone().or_else(|| settings.agent_id.clone()),
        account: parsed.account.clone(),
    };
    let (rules, _) = load_rules(&effective, gh)?;
    let (entries, _) = collect(&effective.repo, &rules, &caller, filter, gh, now)?;
    let candidates: Vec<WantedEntry> = entries
        .into_iter()
        .filter(|entry| !claims.blocks(entry))
        .collect();
    if candidates.is_empty() {
        return Err(CoorError::NoWork(
            "no PR needs help: each eligible PR is leased, held or handled".into(),
        ));
    }
    take_first(&client, &candidates)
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
        "--take leases PRs in the channel {}, but --repo is {}; give --channel {} or no --repo",
        one_line(channel),
        one_line(&parsed.repo),
        one_line(&parsed.repo)
    )))
}

/// The broker calls of `--take`, so a test can drive the lease loop.
pub(crate) trait LeaseBroker {
    fn leases(&self) -> Result<Value, CoorError>;
    fn take(&self, payload: &Value) -> Result<Value, CoorError>;
    fn release(&self, key: &str) -> Result<Value, CoorError>;
}

impl LeaseBroker for Client {
    fn leases(&self) -> Result<Value, CoorError> {
        with_retries(|| self.get_json("leases"))
    }
    fn take(&self, payload: &Value) -> Result<Value, CoorError> {
        with_retries(|| self.post_json("leases", payload))
    }
    fn release(&self, key: &str) -> Result<Value, CoorError> {
        let tail = format!("leases/{}", percent_encode(key));
        with_retries(|| self.delete_json(&tail))
    }
}

/// What the second read of the leases says about a PR lease of this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recheck {
    /// The lease is live and no other claim is on the PR.
    Held,
    /// The lease is live, but another claim is on the PR: an `issue:<PR>`
    /// lease, a lease with `pr: <PR>`, a queue entry, or for a takeover a
    /// lease on a linked issue.
    Contested,
    /// The lease is not in the list. It was released, and the key can now
    /// belong to another agent.
    Lost,
}

/// The own lease is the one with the same key and the same `lease_id`: the key
/// alone also matches a lease that another agent took after a forced release.
fn is_own(lease: &Value, own: &Value) -> bool {
    ["key", "lease_id"]
        .iter()
        .all(|field| lease.get(field) == own.get(field))
}

/// Release the own lease only if a new read of the leases still shows it: the
/// broker deletes by key, and an admin token can delete the lease of another.
fn release_own(broker: &dyn LeaseBroker, key: &str, own: &Value) -> Result<(), CoorError> {
    let answer = broker.leases()?;
    let leases = answer.get("leases").and_then(Value::as_array);
    if leases.is_some_and(|list| list.iter().any(|lease| is_own(lease, own))) {
        broker.release(key)?;
    }
    Ok(())
}

/// Compare the lease list with `own`, the answer of the take.
fn recheck(answer: &Value, entry: &WantedEntry, own: &Value) -> Result<Recheck, CoorError> {
    let mut others = answer.clone();
    let mut live = false;
    if let Some(list) = others.get_mut("leases").and_then(Value::as_array_mut) {
        list.retain(|lease| {
            let mine = is_own(lease, own);
            live |= mine;
            !mine
        });
    }
    let claims = BrokerClaims::parse(&others)?;
    Ok(match (live, claims.blocks(entry)) {
        (false, _) => Recheck::Lost,
        (true, true) => Recheck::Contested,
        (true, false) => Recheck::Held,
    })
}

/// Lease `file:pr/<N>` on the first free candidate. The broker checks only
/// the new key, so for each kind the leases are read again after the take:
/// when another claim on the PR (or on a linked issue of a takeover) came
/// in while GitHub was read, the PR lease goes back and the next candidate
/// is tried. A lease that is lost at that read is not released: the key can
/// belong to another agent.
pub(crate) fn take_first(
    broker: &dyn LeaseBroker,
    candidates: &[WantedEntry],
) -> Result<String, CoorError> {
    for entry in candidates {
        let key = format!("file:pr/{}", entry.pr.number);
        let payload = json!({
            "key": key,
            "kind": "file",
            "pr": entry.pr.number,
        });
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
                    eprintln!("coor digest: the lease {key} was not released: {release}");
                }
                return Err(err);
            }
        }
        return Ok(format!("{}\n", merge_lease_json(answer, entry)));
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
#[path = "digest_help_recheck_tests.rs"]
mod recheck_tests;
