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
use crate::error::CoorError;
use crate::http::Client;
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
    let has_expiry = answer.get("expires_at").is_some_and(Value::is_string);
    if key == Some(expected_key) && has_expiry {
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
        self.taken_prs.contains(&entry.pr.number)
            || (entry.kind == HelpKind::Takeover
                && entry
                    .pr
                    .linked
                    .iter()
                    .any(|issue| self.taken_issues.contains(issue)))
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
    let caller = CallerIdentity {
        agent: parsed.agent.clone().or_else(|| {
            env("COOR_AGENT_ID")
                .map(|v| v.trim().to_string())
                .filter(|v| crate::message::is_agent_id(v))
        }),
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
    let token = credentials::load_channel(&settings.home, &settings.channel)?;
    let client = Client::new(&settings.endpoint, &settings.channel, &token);
    // Query the broker first so a broker failure avoids GitHub reads.
    let leases_answer = with_retries(|| client.get_json("leases"))?;
    let claims = BrokerClaims::parse(&leases_answer)?;

    let mut effective = parsed.clone();
    if !parsed.repo_explicit && parsed.repo == DEFAULT_REPO {
        effective.repo = settings.channel.as_str().to_string();
    }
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
    let total = candidates.len();
    for entry in &candidates {
        let key = format!("file:pr/{}", entry.pr.number);
        let payload = json!({
            "key": key,
            "kind": "file",
            "pr": entry.pr.number,
        });
        match with_retries(|| client.post_json("leases", &payload)) {
            Ok(answer) => {
                check_pr_lease(&answer, &key)?;
                return Ok(format!("{}\n", merge_lease_json(answer, entry)));
            }
            Err(err) if is_lease_held(&err) => continue,
            Err(err) => return Err(err),
        }
    }
    Err(CoorError::NoWork(format!(
        "no PR is free: each of the {total} candidate(s) got a lease in this moment"
    )))
}

#[cfg(test)]
#[path = "digest_help_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "digest_help_run_tests.rs"]
mod run_tests;
