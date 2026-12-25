//! Revoke each broker token that the CLI got and did not store (#254); the identity revoke route of docs/protocol.md (section 13).
//!
//! A path that gets a new token from the broker (`coor join`, `coor login`,
//! `coor login --refresh`, `coor token issue`) calls [`track`] at once. The
//! write of the token calls [`stored`]. Each other exit calls [`settle`]: the
//! CLI then ends the token with the token itself (`POST .../identity/revoke`)
//! and reports the result. So a refusal or an error after the sign-in leaves
//! no live token that no file holds, and a failed revoke is never silent.

use std::sync::{Mutex, MutexGuard};

use serde_json::{json, Value};

use crate::channel::Channel;
use crate::credentials::Token;
use crate::endpoint::Endpoint;
use crate::http::Client;

struct Pending {
    token: Token,
    endpoint: Endpoint,
    channel: Channel,
}

/// The new tokens of this process that no file holds yet.
static PENDING: Mutex<Vec<Pending>> = Mutex::new(Vec::new());

fn pending() -> MutexGuard<'static, Vec<Pending>> {
    // A panic in a different thread does not make the list wrong: each
    // change is one push or one remove.
    PENDING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Remember a new token of the broker of `endpoint` and `channel`.
pub(crate) fn track(endpoint: &Endpoint, channel: &Channel, token: &Token) {
    pending().push(Pending {
        token: token.clone(),
        endpoint: endpoint.clone(),
        channel: channel.clone(),
    });
}

/// A file holds the token now: keep it.
pub(crate) fn stored(token: &Token) {
    pending().retain(|entry| entry.token != *token);
}

/// Revoke the token if it is tracked and not stored. Returns the report for
/// the user, or `None` when there was nothing to do.
pub(crate) fn settle(token: &Token) -> Option<String> {
    let entry = {
        let mut list = pending();
        let index = list.iter().position(|entry| entry.token == *token)?;
        list.swap_remove(index)
    };
    let name = entry
        .token
        .id()
        .map_or_else(|| "a token".to_string(), |id| format!("the token {id}"));
    let answer = Client::new(&entry.endpoint, &entry.channel, &entry.token)
        .post_json("identity/revoke", &json!({}));
    let confirmed = |value: &Value| {
        value["revoked"]
            .as_array()
            .is_some_and(|ids| match entry.token.id() {
                Some(id) => ids.iter().any(|item| item.as_str() == Some(id)),
                None => !ids.is_empty(),
            })
    };
    Some(match answer {
        Ok(value) if confirmed(&value) => {
            format!("the broker issued {name}, but coor did not store it: coor revoked it")
        }
        failed => {
            let why = match failed {
                Ok(_) => "the broker did not confirm the revoke".to_string(),
                Err(err) => entry.token.scrub(&err.to_string()),
            };
            let fix = entry.token.id().map_or_else(
                || "an admin must find it with 'coor token list' and revoke it".to_string(),
                |id| format!("an admin must run 'coor token revoke {id}'"),
            );
            format!(
                "the broker issued {name}, but coor did not store it and could not confirm a revoke ({why}); {fix}"
            )
        }
    })
}

/// [`settle`], with the report on its own stderr line. An error line is cut
/// at 300 characters, so the report does not go into the error.
pub(crate) fn settle_to_stderr(token: &Token) {
    if let Some(report) = settle(token) {
        use std::io::Write;
        // If stderr fails too, no place is left for the report.
        let _ = writeln!(crate::shown::stderr(), "coor: {report}");
    }
}

#[cfg(test)]
#[path = "issued_tests.rs"]
pub(crate) mod tests;
