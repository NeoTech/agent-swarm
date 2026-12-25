//! `coor digest --help-wanted --refuse <PR> --reason <text>` (NeoTech/agent-swarm#590): give back the own `file:pr/<PR>` lease of a `--take` and say why on the channel; the routes of docs/protocol.md, sections 4 and 7.

use std::cell::Cell;

use serde_json::json;

use crate::credentials;
use crate::digest::DigestArgs;
use crate::digest_help::{take_repo, with_retries};
use crate::error::CoorError;
use crate::http::Client;
use crate::lease_release::{self, Failure};
use crate::message;
use crate::settings;

/// Release the lease of the caller on the PR with the reason. The broker
/// writes the one channel line of the release, with the reason in it
/// (docs/protocol.md, section 7): coor sends no second line. The holder is
/// the agent of the token, not an option: an admin token could else end the
/// lease of a different agent.
pub(crate) fn run(
    parsed: &DigestArgs,
    pr: u64,
    reason: &str,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<String, CoorError> {
    let settings = settings::load(&parsed.overrides, env)?;
    take_repo(parsed, settings.channel.as_str())?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    if token.scrub(reason) != reason {
        return Err(CoorError::Usage(
            "--reason must not contain the caller credential".into(),
        ));
    }
    let client = Client::new(&settings.endpoint, &settings.channel, &token);
    let identity = with_retries(|| client.get_json("identity"))?;
    let agent = identity["agent"]
        .as_str()
        .filter(|agent| message::is_agent_id(agent))
        .ok_or_else(|| CoorError::Protocol("the broker gave no agent id for the token".into()))?;
    let key = format!("file:pr/{pr}");
    let not_held =
        || CoorError::NotHolder(format!("{agent} holds no lease {key}; nothing to refuse"));
    let own = with_retries(|| lease_release::held(&client, agent))?
        .into_iter()
        .find(|lease| lease.key == key)
        .ok_or_else(not_held)?;
    // The log position before the release: a retry that finds the lease
    // gone looks there for the line of its own release.
    let tip = with_retries(|| client.replay(0, 1))?.last_seq;
    let tries = Cell::new(0);
    let released = with_retries(|| {
        tries.set(tries.get() + 1);
        lease_release::release_named(&client, &own, Some(reason)).map_err(|failure| match failure {
            Failure::BadKey => CoorError::Protocol(format!("the lease key {key} is not valid")),
            Failure::Refused(err) => err,
        })
    });
    match released {
        Ok(()) => {}
        // A failed first try can have released the lease, or not (a `503`
        // before the work): only the line of the broker says which.
        Err(err) if tries.get() > 1 && lease_release::is_gone(&err) => {
            if !released_with_reason(&client, tip, &own.lease_id, reason)? {
                return Err(not_held());
            }
        }
        // A different run released or replaced the lease after the read.
        Err(err) if lease_release::is_gone(&err) => return Err(not_held()),
        Err(err) => return Err(err),
    }
    let answer = json!({"op": "refuse", "pr": pr, "key": key, "reason": reason});
    Ok(format!("{answer}\n"))
}

/// True when the log after `after` has the release line of the lease
/// `lease_id` with this reason (docs/protocol.md, section 7): the release
/// of this run, or of a run with the same reason.
fn released_with_reason(
    client: &Client,
    mut after: u64,
    lease_id: &str,
    reason: &str,
) -> Result<bool, CoorError> {
    loop {
        let page = with_retries(|| client.replay(after, PAGE))?;
        let found = page.messages.iter().any(|m| {
            let lease = &m["lease"];
            m["kind"] == "lease"
                && lease["op"] == "release"
                && lease["lease_id"] == lease_id
                && lease["reason"] == reason
        });
        let last = page.messages.iter().filter_map(|m| m["seq"].as_u64()).max();
        match last {
            _ if found => return Ok(true),
            Some(seq) if seq > after && seq < page.last_seq => after = seq,
            _ => return Ok(false),
        }
    }
}

/// The replay page size of the log check.
const PAGE: u32 = 500;
