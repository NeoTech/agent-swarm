//! The leases that one agent holds and their release, shared by `coor agent run`, `coor job` and `coor monitor --release-on-hold` (NeoTech/agent-swarm#528); the routes `GET leases` and `DELETE leases/<key>?reason=<text>` of docs/protocol.md (section 7).

use std::time::Duration;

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

/// Release one lease of the caller. `reason` is the one query value of the route.
pub fn release(client: &Client, key: &str, reason: Option<&str>) -> Result<(), Failure> {
    let parsed = LeaseKey::parse(key).map_err(|_| Failure::BadKey)?;
    let query = reason
        .map(|why| format!("?reason={}", percent_encode(why)))
        .unwrap_or_default();
    client
        .delete_json(&format!("leases/{}{query}", parsed.path_part()))
        .map(|_| ())
        .map_err(Failure::Refused)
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
        }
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
            release(&client, "file:../x", Some("hold")),
            Err(Failure::BadKey)
        ));
    }
}
