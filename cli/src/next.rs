//! `coor next`: the deterministic dispatcher. It reads the open issues, makes the Pick and asks the broker for the first free candidate, which becomes a lease in one broker step (docs/protocol.md, section 14); design from NeoTech/agent-swarm#11 (Research 7/7).

use std::collections::BTreeMap;
use std::io::Write;
use std::time::Duration;

use serde_json::{json, Value};

use crate::claim::Signs;
use crate::claim_signs;
use crate::credentials::Token;
use crate::error::{one_line, CoorError};
use crate::http::Client;
use crate::issue_source::{self, Source, GH_LIMIT};
use crate::message;
use crate::pick::{self, Candidate, Filter, LeaseView, Plan};
use crate::pick_issue::{self, Issue};
use crate::pick_rules::PickRules;
use crate::settings::Settings;

/// The most candidates of one broker request (docs/protocol.md, section 14).
pub const MAX_CANDIDATES: usize = 50;

/// What one run of `coor next` must do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextOptions {
    pub filter: Filter,
    pub source: Source,
    pub dry_run: bool,
    /// The retry key of an earlier run. `None` makes a new one.
    pub nonce: Option<String>,
    /// Seconds from 1970-01-01 UTC, for the age of a claim comment.
    pub now: i64,
    /// The number of attempts of each broker call.
    pub attempts: u32,
    /// The wait before the second attempt. Each later wait is two times longer.
    pub retry_wait: Duration,
}

/// The time of this computer. It is used only for the age of a GitHub claim
/// comment, never for a lease: only the broker clock sets an expiry.
pub fn system_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|age| i64::try_from(age.as_secs()).ok())
        .unwrap_or(i64::MAX)
}

fn with_retries(
    options: &NextOptions,
    call: impl Fn() -> Result<Value, CoorError>,
) -> Result<Value, CoorError> {
    let mut wait = options.retry_wait;
    let mut attempt = 1;
    loop {
        match call() {
            Err(err) if err.is_transient() && attempt < options.attempts => {
                std::thread::sleep(wait);
                wait *= 2;
                attempt += 1;
            }
            result => return result,
        }
    }
}

/// Read the lease list answer of the broker (docs/protocol.md, section 7).
pub fn lease_views(answer: &Value) -> Result<Vec<LeaseView>, CoorError> {
    let bad = || CoorError::Protocol("the answer has no valid 'leases' list".into());
    let list = answer
        .get("leases")
        .and_then(Value::as_array)
        .ok_or_else(bad)?;
    list.iter()
        .map(|lease| {
            let text = |field: &str| lease.get(field).and_then(Value::as_str).map(str::to_string);
            Ok(LeaseView {
                key: text("key").ok_or_else(bad)?,
                kind: text("kind").ok_or_else(bad)?,
                lane: text("lane"),
            })
        })
        .collect()
}

/// The body of one `POST .../next`: issue numbers, lane names, limits and
/// the retry key. No title, label or comment text goes to the broker.
pub fn request_body(rules: &PickRules, plan: &Plan, page: &[Candidate], nonce: &str) -> Value {
    let lanes: std::collections::BTreeSet<&str> = page.iter().map(|c| c.lane.as_str()).collect();
    let mut limits = BTreeMap::new();
    let mut used = BTreeMap::new();
    for lane in lanes {
        if let Some(limit) = rules.lane(lane).and_then(|l| l.limit) {
            limits.insert(lane, limit);
            // The broker takes a count up to 1000. A larger count fills each lane.
            used.insert(
                lane,
                plan.used
                    .get(lane)
                    .copied()
                    .unwrap_or(0)
                    .min(crate::pick_rules::MAX_LANE_LIMIT),
            );
        }
    }
    let candidates: Vec<Value> = page
        .iter()
        .map(|c| json!({"issue": c.issue, "lane": c.lane}))
        .collect();
    json!({"candidates": candidates, "limits": limits, "used": used, "nonce": nonce})
}

fn print(out: &mut dyn Write, value: &Value) -> Result<(), CoorError> {
    writeln!(out, "{value}")
        .and_then(|()| out.flush())
        .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))
}

fn note(diag: &mut dyn Write, text: &str) {
    // A note that cannot be written must not stop the Pick.
    let _ = writeln!(diag, "{}", one_line(&format!("coor next: note: {text}")));
}

fn is_no_candidate(err: &CoorError) -> bool {
    matches!(err, CoorError::Refused { status: 409, code, .. } if code == "no_candidate")
}

/// The answer must be a lease of an issue. A repeat with `--nonce` can give
/// an issue that is not in the list of this run.
fn check_lease(answer: &Value) -> Result<(), CoorError> {
    let key = answer.get("key").and_then(Value::as_str).unwrap_or("");
    let number = key
        .strip_prefix("issue:")
        .and_then(crate::lease_key::parse_number);
    if number.is_some() && answer.get("expires_at").is_some_and(Value::is_string) {
        Ok(())
    } else {
        Err(CoorError::Protocol(
            "the answer is not the lease object of an issue".into(),
        ))
    }
}

fn load_issues(options: &NextOptions, diag: &mut dyn Write) -> Result<Vec<Issue>, CoorError> {
    let issues = pick_issue::parse_issues(&issue_source::read(&options.source)?)?;
    if matches!(options.source, Source::Gh { .. }) && issues.len() >= GH_LIMIT {
        note(diag, &format!("the issue list has {GH_LIMIT} issues and can be cut: the Pick can miss an older issue"));
    }
    Ok(issues)
}

/// The signs of the claims whose comments are older than the live window:
/// an open pull request or a branch commit of the claimant. They are read
/// with the GitHub CLI. With `--issues`, no sign is read, and such a claim
/// is held as live.
fn load_signs(
    rules: &PickRules,
    options: &NextOptions,
    issues: &[Issue],
    diag: &mut dyn Write,
) -> Signs {
    let Source::Gh {
        program,
        repo,
        timeout,
    } = &options.source
    else {
        return Signs::new();
    };
    let old = claim_signs::old_claims(rules, issues, options.now);
    let mut notes = Vec::new();
    let run = |args: Vec<String>| issue_source::run_program(program, &args, *timeout);
    let signs = claim_signs::gather(
        &old,
        repo,
        crate::claim::cutoff(&rules.claims, options.now),
        &run,
        &mut notes,
    );
    for text in &notes {
        note(diag, text);
    }
    signs
}

/// `coor next --dry-run`: the order of the free issues by the issue list
/// only. It calls no broker and takes no lease.
pub fn dry_run(
    rules: &PickRules,
    options: &NextOptions,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    let issues = load_issues(options, diag)?;
    let signs = load_signs(rules, options, &issues, diag);
    let plan = pick::plan(rules, &issues, &[], &signs, &options.filter, options.now);
    for text in &plan.notes {
        note(diag, text);
    }
    let shown: Vec<Value> = plan
        .candidates
        .iter()
        .take(MAX_CANDIDATES)
        .map(|c| json!({"issue": c.issue, "lane": c.lane, "priority": c.priority}))
        .collect();
    print(
        out,
        &json!({"dry_run": true, "candidates": shown, "total": plan.candidates.len(), "used": plan.used}),
    )?;
    if plan.candidates.is_empty() {
        return Err(CoorError::NoWork(
            "no issue is free by the issue list".into(),
        ));
    }
    Ok(())
}

/// Run `coor next`. `Ok` means: the lease object of the next issue is on
/// `out`, and the caller holds that lease. Each error means: no lease was
/// printed.
pub fn run(
    settings: &Settings,
    token: &Token,
    rules: &PickRules,
    options: &NextOptions,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    let client = Client::new(&settings.endpoint, &settings.channel, token);
    // The broker comes first: if it is down, the GitHub call is not made.
    let leases = lease_views(&with_retries(options, || client.get_json("leases"))?)?;
    let issues = load_issues(options, diag)?;
    let signs = load_signs(rules, options, &issues, diag);
    let plan = pick::plan(
        rules,
        &issues,
        &leases,
        &signs,
        &options.filter,
        options.now,
    );
    for text in &plan.notes {
        note(diag, text);
    }
    let nonce = match &options.nonce {
        Some(nonce) => nonce.clone(),
        None => message::new_nonce().map_err(CoorError::Io)?,
    };
    // With `--nonce`, the broker is asked also for an empty Pick (an empty candidate list): it can hold the lease of the earlier run.
    if plan.candidates.is_empty() && options.nonce.is_none() {
        return Err(CoorError::NoWork("no issue is free: each open issue is leased, claimed, blocked, in review or not triaged".into()));
    }
    let mut pages: Vec<&[Candidate]> = plan.candidates.chunks(MAX_CANDIDATES).collect();
    if pages.is_empty() {
        pages.push(&[]);
    }
    for page in pages {
        let body = request_body(rules, &plan, page, &nonce);
        match with_retries(options, || client.post_json("next", &body)) {
            Ok(answer) => {
                check_lease(&answer)?;
                return print(out, &answer);
            }
            Err(err) if is_no_candidate(&err) => continue,
            // No clear answer: the broker can have given a lease. The retry key finds it.
            Err(err) if err.is_transient() => {
                return Err(CoorError::BrokerUnreachable(format!(
                    "no answer from the broker, and it can hold a lease for you: run the command again with --nonce {nonce}, or see 'coor lease list'; cause: {err}"
                )));
            }
            Err(err) => return Err(err),
        }
    }
    Err(CoorError::NoWork(format!(
        "no issue is free: each of the {} candidate(s) got a lease in this moment or is in a lane that is full",
        plan.candidates.len()
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_has_numbers_lanes_limits_and_the_key_only() {
        let rules = PickRules::builtin().unwrap();
        let page = vec![
            Candidate {
                issue: 104,
                lane: "bug".into(),
                priority: "P1".into(),
            },
            Candidate {
                issue: 203,
                lane: "enhancement".into(),
                priority: "P6".into(),
            },
        ];
        let plan = Plan {
            candidates: page.clone(),
            used: BTreeMap::from([("bug".to_string(), 1), ("other".to_string(), 9)]),
            notes: vec![],
        };
        let body = request_body(&rules, &plan, &page, "retry-key-0001");
        assert_eq!(
            body,
            json!({
                "candidates": [{"issue": 104, "lane": "bug"}, {"issue": 203, "lane": "enhancement"}],
                "limits": {"bug": 2, "enhancement": 2},
                "used": {"bug": 1, "enhancement": 0},
                "nonce": "retry-key-0001",
            })
        );
        // A lane with no limit in the rules sends no limit.
        let free =
            PickRules::parse(&crate::pick_rules::DEFAULT_RULES.replace("limit = 2", "")).unwrap();
        let body = request_body(&free, &plan, &page, "retry-key-0001");
        assert_eq!((&body["limits"], &body["used"]), (&json!({}), &json!({})));
    }

    #[test]
    fn the_lease_list_and_the_lease_answer_are_checked() {
        let views = lease_views(&json!({"leases": [
            {"key": "issue:7", "kind": "work", "lane": "bug", "holder": "a"},
            {"key": "review", "kind": "review", "pr": 4, "holder": "b"},
        ], "now": "2026-11-29T10:15:02.120Z"}))
        .unwrap();
        assert_eq!(
            views[0],
            LeaseView {
                key: "issue:7".into(),
                kind: "work".into(),
                lane: Some("bug".into())
            }
        );
        assert_eq!(views[1].lane, None);
        for bad in [
            json!({}),
            json!({"leases": {}}),
            json!({"leases": [{"key": "issue:7"}]}),
            json!({"leases": [7]}),
        ] {
            assert!(
                matches!(lease_views(&bad), Err(CoorError::Protocol(_))),
                "{bad}"
            );
        }
        assert!(
            check_lease(&json!({"key": "issue:7", "expires_at": "2026-11-29T10:30:02.120Z"}))
                .is_ok()
        );
        for bad in [
            json!({"key": "review", "expires_at": "x"}),
            json!({"key": "issue:7"}),
            json!({"key": "issue:07", "expires_at": "x"}),
            json!({"lease": null}),
        ] {
            assert!(check_lease(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_the_no_candidate_refusal_moves_to_the_next_page() {
        let refused = |status: u16, code: &str| CoorError::Refused {
            status,
            code: code.into(),
            message: "m".into(),
        };
        assert!(is_no_candidate(&refused(409, "no_candidate")));
        assert!(!is_no_candidate(&refused(409, "lease_held")));
        assert!(!is_no_candidate(&refused(404, "no_candidate")));
        assert!(!is_no_candidate(&CoorError::Transport("x".into())));
    }
}
