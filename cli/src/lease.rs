//! `coor lease`: take, renew, release and list leases over HTTPS; behaviour from NeoTech/agent-swarm#7 and docs/protocol.md (sections 7 to 9 and 11). The CLI sends no time: only the broker clock sets an expiry.

use std::io::Write;
use std::time::Duration;

use serde_json::{json, Value};

use crate::credentials::Token;
use crate::error::CoorError;
use crate::http::Client;
use crate::lease_args::{LeaseAction, Link};
use crate::lease_key::{percent_encode, LeaseKey};
use crate::settings::Settings;

/// How `coor lease` tries a call again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseOptions {
    /// The number of attempts. Each lease call is safe to send again: a
    /// second take by the holder is a renew.
    pub attempts: u32,
    /// The wait before the second attempt. Each later wait is two times longer.
    pub retry_wait: Duration,
}

impl Default for LeaseOptions {
    fn default() -> LeaseOptions {
        LeaseOptions {
            attempts: 3,
            retry_wait: Duration::from_millis(500),
        }
    }
}

/// The result of a call that can be tried again.
struct Tried {
    result: Result<Value, CoorError>,
    /// True if an earlier attempt failed with no clear answer. The broker
    /// can have done the work of that attempt.
    after_lost_answer: bool,
}

fn try_call(options: &LeaseOptions, call: impl Fn() -> Result<Value, CoorError>) -> Tried {
    let mut wait = options.retry_wait;
    let mut attempt = 1;
    loop {
        match call() {
            Err(err) if err.is_transient() && attempt < options.attempts => {
                std::thread::sleep(wait);
                wait *= 2;
                attempt += 1;
            }
            result => {
                return Tried {
                    result,
                    after_lost_answer: attempt > 1,
                }
            }
        }
    }
}

fn with_retries(
    options: &LeaseOptions,
    call: impl Fn() -> Result<Value, CoorError>,
) -> Result<Value, CoorError> {
    try_call(options, call).result
}

/// True for the answer "no live lease has the key" (`404`, `not_found`).
fn is_no_lease(err: &CoorError) -> bool {
    matches!(err, CoorError::Refused { status: 404, code, .. } if code == "not_found")
}

/// The stdout line of a release whose first answer was lost. The broker
/// gave no lease object, so the line has `answer_lost` in its place.
fn lost_release(key: &LeaseKey) -> Value {
    json!({"op": "release", "key": key.as_str(), "answer_lost": true})
}

/// A refusal that means "the caller does not hold the lease" gets its own
/// error, and thus its own exit code.
fn not_holder(err: CoorError) -> CoorError {
    match err {
        CoorError::Refused {
            status,
            code,
            message,
        } if matches!(
            (status, code.as_str()),
            (409, "lease_held") | (403, "not_holder") | (404, "not_found")
        ) =>
        {
            CoorError::NotHolder(format!("you do not hold the lease: {message}"))
        }
        other => other,
    }
}

/// The lease object of an answer must name the key that the call asked for.
fn check_lease(answer: &Value, key: &LeaseKey) -> Result<(), CoorError> {
    let named = answer.get("key").and_then(Value::as_str);
    let has_expiry = answer.get("expires_at").is_some_and(Value::is_string);
    if named == Some(key.as_str()) && has_expiry {
        Ok(())
    } else {
        Err(CoorError::Protocol(
            "the answer is not the lease object of the key".into(),
        ))
    }
}

fn leases_of(answer: &Value) -> Result<&Vec<Value>, CoorError> {
    answer
        .get("leases")
        .and_then(Value::as_array)
        .ok_or_else(|| CoorError::Protocol("the answer has no 'leases' list".into()))
}

fn print(out: &mut dyn Write, answer: &Value) -> Result<(), CoorError> {
    writeln!(out, "{answer}")
        .and_then(|()| out.flush())
        .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))
}

/// The warning line for a take whose modules overlap other leases.
fn overlap_warning(answer: &Value) -> Option<String> {
    let keys: Vec<&str> = answer
        .get("overlap")?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .take(10)
        .collect();
    if keys.is_empty() {
        return None;
    }
    Some(crate::error::one_line(&format!(
        "coor lease: warning: your modules overlap the lease {}",
        keys.join(", ")
    )))
}

/// The take request that sets a new link on the held lease `held` of `key`.
fn link_payload(key: &LeaseKey, held: &Value, link: &Link) -> Result<Value, CoorError> {
    let kind = held
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| CoorError::Protocol("the lease in the answer has no kind".into()))?;
    let mut payload = json!({"key": key.as_str(), "kind": kind});
    if let Some(pr) = link.pr {
        payload["pr"] = json!(pr);
    }
    if let Some(branch) = &link.branch {
        payload["branch"] = json!(branch);
    }
    Ok(payload)
}

/// Run one lease command. The answer goes to `out` as one line of JSON. A
/// warning goes to `diag`. `Ok` means: the broker did what the command says.
pub fn run(
    settings: &Settings,
    token: &Token,
    action: &LeaseAction,
    options: &LeaseOptions,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    let client = Client::new(&settings.endpoint, &settings.channel, token);
    match action {
        LeaseAction::Help => Ok(()),
        LeaseAction::Take {
            key,
            kind,
            modules,
            pr,
            branch,
        } => {
            let mut payload = json!({"key": key.as_str(), "kind": kind});
            if !modules.is_empty() {
                payload["modules"] = json!(modules);
            }
            if let Some(pr) = pr {
                payload["pr"] = json!(pr);
            }
            // Only a new link sends the field, so an older broker gets the request that it knows.
            if let Some(branch) = branch {
                payload["branch"] = json!(branch);
            }
            let answer = with_retries(options, || client.post_json("leases", &payload))
                .map_err(not_holder)?;
            check_lease(&answer, key)?;
            if let Some(warning) = overlap_warning(&answer) {
                // A warning that cannot be written must not undo a lease that the broker gave.
                let _ = writeln!(diag, "{warning}");
            }
            print(out, &answer)
        }
        LeaseAction::Renew { key, link } => {
            let answer = with_retries(options, || client.post_json("heartbeat", &json!({})))?;
            let leases = leases_of(&answer)?;
            if let Some(key) = key {
                let held = leases
                    .iter()
                    .find(|lease| lease.get("key").and_then(Value::as_str) == Some(key.as_str()));
                let Some(held) = held else {
                    return Err(CoorError::NotHolder(format!(
                        "you do not hold the lease {}: it expired, or it was released",
                        key.as_str()
                    )));
                };
                if !link.is_empty() {
                    // The link is a second take of the lease that the caller holds: the same key and kind.
                    let payload = link_payload(key, held, link)?;
                    let linked = with_retries(options, || client.post_json("leases", &payload))
                        .map_err(not_holder)?;
                    check_lease(&linked, key)?;
                    return print(out, &linked);
                }
            }
            print(out, &answer)
        }
        LeaseAction::Release { key, reason } => {
            // The reason of a forced release is the one query value of the route.
            let query = reason
                .as_deref()
                .map(|why| format!("?reason={}", percent_encode(why)))
                .unwrap_or_default();
            let tail = format!("leases/{}{query}", key.path_part());
            let tried = try_call(options, || client.delete_json(&tail));
            match tried.result {
                Ok(answer) => {
                    check_lease(&answer, key)?;
                    print(out, &answer)
                }
                // An earlier attempt got no answer and no lease has the key
                // now: that attempt released the lease, or the lease was
                // already gone. No agent holds the key, so this is not
                // "you do not hold the lease" (exit code 4).
                Err(err) if tried.after_lost_answer && is_no_lease(&err) => {
                    let note = format!(
                        "coor lease: note: an attempt got no answer, and no live lease has the key {} now: the release is done",
                        key.as_str()
                    );
                    // A note that cannot be written must not turn a done release into a failure.
                    let _ = writeln!(diag, "{}", crate::error::one_line(&note));
                    print(out, &lost_release(key))
                }
                Err(err) => Err(not_holder(err)),
            }
        }
        LeaseAction::List { jq } => {
            let jq = jq.as_deref().map(crate::jq::Jq::compile).transpose()?;
            let answer = with_retries(options, || client.get_json("leases"))?;
            leases_of(&answer)?;
            crate::jq::print_or(out, jq.as_ref(), &answer, print)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(status: u16, code: &str) -> CoorError {
        CoorError::Refused {
            status,
            code: code.into(),
            message: "m5-worker-1 holds issue:7".into(),
        }
    }

    #[test]
    fn the_not_holder_refusals_get_exit_code_4() {
        for (status, code) in [(409, "lease_held"), (403, "not_holder"), (404, "not_found")] {
            let err = not_holder(refused(status, code));
            assert_eq!(err.exit_code(), 4, "{code}");
            assert!(err.to_string().contains("m5-worker-1 holds issue:7"));
        }
        assert_eq!(not_holder(refused(409, "lease_differs")).exit_code(), 1);
        assert_eq!(not_holder(refused(401, "unauthorized")).exit_code(), 1);
        assert_eq!(not_holder(refused(500, "internal")).exit_code(), 1);
        assert_eq!(not_holder(CoorError::Transport("x".into())).exit_code(), 1);
    }

    #[test]
    fn a_transient_failure_is_tried_again_and_a_refusal_is_not() {
        let options = LeaseOptions {
            attempts: 3,
            retry_wait: Duration::from_millis(1),
        };
        let calls = std::cell::Cell::new(0);
        let result = with_retries(&options, || {
            calls.set(calls.get() + 1);
            if calls.get() < 3 {
                Err(CoorError::Transport("down".into()))
            } else {
                Ok(json!({"ok": true}))
            }
        });
        assert_eq!((result.is_ok(), calls.get()), (true, 3));
        calls.set(0);
        let result = with_retries(&options, || {
            calls.set(calls.get() + 1);
            Err(refused(409, "lease_held"))
        });
        assert_eq!((result.is_err(), calls.get()), (true, 1));
        calls.set(0);
        let result = with_retries(&options, || {
            calls.set(calls.get() + 1);
            Err(CoorError::Transport("down".into()))
        });
        assert_eq!((result.is_err(), calls.get()), (true, 3));
    }

    #[test]
    fn only_a_call_that_was_tried_again_reports_a_lost_answer() {
        let options = LeaseOptions {
            attempts: 3,
            retry_wait: Duration::from_millis(1),
        };
        let first = try_call(&options, || Err(refused(404, "not_found")));
        assert!(
            !first.after_lost_answer,
            "a 404 on the first attempt is a clear answer"
        );
        let calls = std::cell::Cell::new(0);
        let second = try_call(&options, || {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                Err(CoorError::Transport("no answer".into()))
            } else {
                Err(refused(404, "not_found"))
            }
        });
        assert!(second.after_lost_answer);
        assert!(second.result.as_ref().is_err_and(is_no_lease));
        assert!(!is_no_lease(&refused(403, "not_holder")));
        assert!(!is_no_lease(&refused(404, "unknown")));
        let key = LeaseKey::parse("7").unwrap();
        assert_eq!(
            lost_release(&key),
            json!({"op": "release", "key": "issue:7", "answer_lost": true})
        );
    }

    #[test]
    fn the_answer_must_be_the_lease_of_the_key() {
        let key = LeaseKey::parse("7").unwrap();
        assert!(check_lease(
            &json!({"key": "issue:7", "expires_at": "2026-11-29T10:30:02.120Z"}),
            &key
        )
        .is_ok());
        assert!(check_lease(
            &json!({"key": "issue:8", "expires_at": "2026-11-29T10:30:02.120Z"}),
            &key
        )
        .is_err());
        assert!(check_lease(&json!({"key": "issue:7"}), &key).is_err());
        assert!(check_lease(&json!([]), &key).is_err());
    }

    #[test]
    fn a_link_renew_is_a_take_of_the_held_kind() {
        let key = LeaseKey::parse("188").unwrap();
        let link = Link {
            branch: Some("issue/188-x".into()),
            pr: Some(202),
        };
        let payload = link_payload(&key, &json!({"key": "issue:188", "kind": "fixup"}), &link);
        assert_eq!(
            payload.unwrap(),
            json!({"key": "issue:188", "kind": "fixup", "pr": 202, "branch": "issue/188-x"})
        );
        let only_pr = Link {
            branch: None,
            pr: Some(3),
        };
        let payload = link_payload(&key, &json!({"kind": "work"}), &only_pr).unwrap();
        assert_eq!(
            payload,
            json!({"key": "issue:188", "kind": "work", "pr": 3})
        );
        assert!(link_payload(&key, &json!({"key": "issue:188"}), &link).is_err());
    }

    #[test]
    fn the_overlap_warning_is_one_line() {
        assert_eq!(overlap_warning(&json!({"overlap": []})), None);
        assert_eq!(overlap_warning(&json!({})), None);
        let line = overlap_warning(&json!({"overlap": ["issue:1", "issue:3\nx"]})).unwrap();
        assert_eq!(
            line,
            "coor lease: warning: your modules overlap the lease issue:1, issue:3 x"
        );
    }
}
