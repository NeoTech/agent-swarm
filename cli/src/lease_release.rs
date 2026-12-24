//! The leases that one agent holds and their release, shared by `coor agent run`, `coor job` and `coor monitor --release-on-hold` (NeoTech/agent-swarm#528); the routes `GET leases` and `DELETE leases/<key>?reason=<text>&lease_id=<id>` of docs/protocol.md (section 7). Each release names the `lease_id` that it means (#566).

use std::time::Duration;

use serde_json::Value;

use crate::error::CoorError;
use crate::http::Client;
use crate::lease_key::{percent_encode, LeaseKey};

/// The wait before the one retry of a failed lease list.
const RETRY_PAUSE: Duration = Duration::from_millis(250);

/// One lease of the lease list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub key: String,
    /// `work`, `review`, `file` or `coordinator`; empty when the broker gave none.
    pub kind: String,
    /// The agent that holds the lease.
    pub holder: String,
    /// The id of this one lease of the key; empty when the broker gave none.
    pub lease_id: String,
    /// The linked pull request (docs/protocol.md, section 7, "Links").
    pub pr: Option<u64>,
}

/// Why a release did not happen.
#[derive(Debug)]
pub enum Failure {
    /// The key has a form that coor cannot put into the route.
    BadKey,
    /// The broker refused the release, or did not answer.
    Refused(CoorError),
}

/// Each live lease of the channel: one `GET leases`.
pub fn listed(client: &Client) -> Result<Vec<Held>, CoorError> {
    let answer = client.get_json("leases")?;
    Ok(answer["leases"]
        .as_array()
        .map(|leases| {
            leases
                .iter()
                .filter_map(|lease| {
                    Some(Held {
                        key: lease["key"].as_str()?.to_string(),
                        kind: lease["kind"].as_str().unwrap_or("").to_string(),
                        holder: lease["holder"].as_str()?.to_string(),
                        lease_id: lease["lease_id"].as_str().unwrap_or("").to_string(),
                        pr: lease["pr"].as_u64().filter(|pr| *pr > 0),
                    })
                })
                .collect()
        })
        .unwrap_or_default())
}

/// The leases that `agent` holds: one `GET leases`.
pub fn held(client: &Client, agent: &str) -> Result<Vec<Held>, CoorError> {
    Ok(listed(client)?
        .into_iter()
        .filter(|lease| lease.holder == agent)
        .collect())
}

/// As [`listed`], with one more try after a failure (#528): a lost answer
/// must not keep the leases of an agent that stopped.
pub fn listed_retry(client: &Client) -> Result<Vec<Held>, CoorError> {
    listed(client).or_else(|_| {
        std::thread::sleep(RETRY_PAUSE);
        listed(client)
    })
}

/// As [`held`], with one more try after a failure (#528). Only the agent
/// runner (unix) calls it.
#[cfg(unix)]
pub fn held_retry(client: &Client, agent: &str) -> Result<Vec<Held>, CoorError> {
    Ok(listed_retry(client)?
        .into_iter()
        .filter(|lease| lease.holder == agent)
        .collect())
}

/// Release this one lease of the caller: a newer lease of the same key stays.
pub fn release(client: &Client, lease: &Held, reason: Option<&str>) -> Result<(), Failure> {
    let key = LeaseKey::parse(&lease.key).map_err(|_| Failure::BadKey)?;
    delete(client, &key, &lease.lease_id, reason)
        .map(|_| ())
        .map_err(Failure::Refused)
}

/// As [`release`], but only by `lease_id` (#590): with an older broker, or
/// a lease with no `lease_id`, nothing is released. The fallback of
/// [`delete`] reads and then deletes by key; between the two, a different
/// lease can take the key, and an admin token would end it.
pub fn release_named(client: &Client, lease: &Held, reason: Option<&str>) -> Result<(), Failure> {
    let key = LeaseKey::parse(&lease.key).map_err(|_| Failure::BadKey)?;
    let old = || {
        Failure::Refused(CoorError::Version(format!(
            "the broker cannot release {} by its lease_id; update the broker (0.1.19 or later)",
            lease.key
        )))
    };
    if lease.lease_id.is_empty() {
        return Err(old());
    }
    match client.delete_json(&route(&key, &lease.lease_id, reason)) {
        Ok(_) => Ok(()),
        Err(err) if is_old_broker(&err) => Err(old()),
        Err(err) => Err(Failure::Refused(err)),
    }
}

/// The route of a release. An empty `lease_id` or no `reason` is not sent.
fn route(key: &LeaseKey, lease_id: &str, reason: Option<&str>) -> String {
    let mut query = Vec::new();
    if let Some(why) = reason {
        query.push(format!("reason={}", percent_encode(why)));
    }
    if !lease_id.is_empty() {
        query.push(format!("lease_id={}", percent_encode(lease_id)));
    }
    let mark = if query.is_empty() { "" } else { "?" };
    format!("leases/{}{mark}{}", key.path_part(), query.join("&"))
}

/// One conditional release (#566): the broker compares `lease_id` and deletes
/// in one step, so also a repeat of this call cannot end a newer lease.
///
/// A broker of an older version refuses the parameter. Then the only check
/// is a new read of the leases before a release by key, as before #566.
pub(crate) fn delete(
    client: &Client,
    key: &LeaseKey,
    lease_id: &str,
    reason: Option<&str>,
) -> Result<Value, CoorError> {
    match client.delete_json(&route(key, lease_id, reason)) {
        Err(err) if !lease_id.is_empty() && is_old_broker(&err) => {
            let live = listed(client)?
                .iter()
                .any(|lease| lease.key == key.as_str() && lease.lease_id == lease_id);
            if !live {
                return Err(CoorError::Refused {
                    status: 409,
                    code: CHANGED.into(),
                    message: format!("the lease of {} is not live now", key.as_str()),
                });
            }
            client.delete_json(&route(key, "", reason))
        }
        answer => answer,
    }
}

/// The refusal of a release whose `lease_id` is not that of the live lease.
const CHANGED: &str = "lease_changed";

/// True for the refusal of a broker that does not know `lease_id` (before
/// #566): its text names `reason` as the only parameter.
fn is_old_broker(err: &CoorError) -> bool {
    matches!(err, CoorError::Refused { status: 400, code, message }
        if code == "bad_request" && message.contains("only the query parameter \"reason\""))
}

/// True when the named lease is not live: no lease has the key, or a
/// different lease has it. After a lost answer this is a done release.
pub(crate) fn is_gone(err: &CoorError) -> bool {
    matches!(err, CoorError::Refused { status, code, .. }
        if matches!((*status, code.as_str()), (404, "not_found") | (409, CHANGED)))
}

/// True for a lease that a held agent with no session gives back: a work
/// lease (`issue:<N>`) or a build slot (`file:build/...`). The review slot
/// and `coordinator:main` are not work of a session.
pub fn work_or_build(lease: &Held) -> bool {
    lease.kind == "work" || lease.key.starts_with("file:build/")
}

/// `1 lease` or `<n> leases`.
pub fn count_text(count: usize) -> String {
    if count == 1 {
        "1 lease".into()
    } else {
        format!("{count} leases")
    }
}

/// The status text of a stop that released leases: `<why>; released <n> leases`.
/// A long `why` is cut, so that the count stays in the 200 characters of a status text.
pub fn stopped_text(why: &str, released: usize) -> String {
    if released == 0 {
        return why.to_string();
    }
    let why: String = why.chars().take(160).collect();
    format!("{}; released {}", why.trim_end(), count_text(released))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lease(key: &str, kind: &str) -> Held {
        Held {
            key: key.into(),
            kind: kind.into(),
            holder: "bot".into(),
            lease_id: "q3V9x0aT2bK7mN4p".into(),
            pr: None,
        }
    }

    #[test]
    fn a_release_names_its_lease_and_its_reason() {
        let key = LeaseKey::parse("7").unwrap();
        assert_eq!(route(&key, "", None), "leases/issue%3A7");
        assert_eq!(
            route(&key, "", Some("a b")),
            "leases/issue%3A7?reason=a%20b"
        );
        assert_eq!(
            route(&key, "id_1-x", None),
            "leases/issue%3A7?lease_id=id_1-x"
        );
        assert_eq!(
            route(&key, "id_1-x", Some("hold")),
            "leases/issue%3A7?reason=hold&lease_id=id_1-x"
        );
    }

    #[test]
    fn only_a_missing_or_a_different_lease_is_gone() {
        let refused = |status: u16, code: &str| CoorError::Refused {
            status,
            code: code.into(),
            message: "x".into(),
        };
        assert!(is_gone(&refused(404, "not_found")));
        assert!(is_gone(&refused(409, "lease_changed")));
        assert!(!is_gone(&refused(403, "not_holder")));
        assert!(!is_gone(&refused(404, "unknown")));
        assert!(!is_gone(&refused(409, "lease_held")));
        assert!(!is_gone(&CoorError::Transport("down".into())));
    }

    #[test]
    fn only_work_leases_and_build_slots_are_released_on_a_hold() {
        assert!(work_or_build(&lease("issue:7", "work")));
        assert!(work_or_build(&lease("file:build/host-a/1", "file")));
        assert!(!work_or_build(&lease("review", "review")));
        assert!(!work_or_build(&lease("coordinator:main", "coordinator")));
        assert!(!work_or_build(&lease("file:cli/src/monitor.rs", "file")));
        assert!(!work_or_build(&lease("file:builder/x", "file")));
        assert!(!work_or_build(&lease("issue:7", "")));
    }

    #[test]
    fn the_stopped_text_names_the_count_and_keeps_it_after_a_long_reason() {
        assert_eq!(stopped_text("HOLD from lead", 0), "HOLD from lead");
        assert_eq!(
            stopped_text("HOLD from lead", 1),
            "HOLD from lead; released 1 lease"
        );
        assert_eq!(
            stopped_text("HOLD all from lead", 3),
            "HOLD all from lead; released 3 leases"
        );
        let long = stopped_text(&"x".repeat(400), 12);
        assert!(long.ends_with("; released 12 leases"), "{long}");
        assert!(long.chars().count() <= 200, "{}", long.chars().count());
    }

    #[test]
    fn a_key_that_coor_cannot_route_is_not_sent() {
        let endpoint = crate::endpoint::Endpoint::parse("http://127.0.0.1:9").unwrap();
        let channel = crate::channel::Channel::parse("NeoTech/Camcraft").unwrap();
        let token = crate::credentials::Token::new("t").unwrap();
        let client = Client::new(&endpoint, &channel, &token);
        assert!(matches!(
            release(&client, &lease("file:../x", "file"), Some("hold")),
            Err(Failure::BadKey)
        ));
    }
}
