//! The live PR and issue claims of the broker for `coor digest --help-wanted --take` (NeoTech/agent-swarm#529): the lease list and the queue of docs/protocol.md, section 7.

use std::collections::HashSet;

use serde_json::Value;

use crate::digest_help_eval::{HelpKind, WantedEntry};
use crate::error::CoorError;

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
