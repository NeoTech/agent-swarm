//! The second read of the leases after `coor digest --help-wanted --take` leases a PR (NeoTech/agent-swarm#529); the lease list and release are the broker routes of `docs/protocol.md`.

use serde_json::Value;

use crate::digest_help::{BrokerClaims, LeaseBroker};
use crate::digest_help_eval::WantedEntry;
use crate::error::CoorError;

/// What the second read of the leases says about a PR lease of this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Recheck {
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
pub(crate) fn release_own(
    broker: &dyn LeaseBroker,
    key: &str,
    own: &Value,
) -> Result<(), CoorError> {
    let answer = broker.leases()?;
    let leases = answer.get("leases").and_then(Value::as_array);
    if leases.is_some_and(|list| list.iter().any(|lease| is_own(lease, own))) {
        broker.release(key)?;
    }
    Ok(())
}

/// Compare the lease list with `own`, the answer of the take.
pub(crate) fn recheck(
    answer: &Value,
    entry: &WantedEntry,
    own: &Value,
) -> Result<Recheck, CoorError> {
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
