//! The broker calls of `coor job run` (NeoTech/agent-swarm#399): the identity of the job token, the release of its leases and the revoke of the own token; routes of docs/protocol.md (identity, leases, `identity/revoke` of #254).

use std::io::Write;

use serde_json::json;

use crate::credentials::Token;
use crate::error::CoorError;
use crate::http::Client;
use crate::lease_key::LeaseKey;
use crate::settings::Settings;

use super::Identity;

/// The identity of a token. No error shows the token.
pub(super) fn identity(settings: &Settings, token: &Token) -> Result<Identity, CoorError> {
    let answer = Client::new(&settings.endpoint, &settings.channel, token)
        .get_json("identity")
        .map_err(|err| match err {
            CoorError::Refused { status, .. } => CoorError::Config(format!(
                "the broker refused the job token (HTTP {status}); coor job wrote nothing"
            )),
            other => CoorError::Transport(token.scrub(&other.to_string())),
        })?;
    let agent = answer["agent"]
        .as_str()
        .filter(|agent| crate::message::is_agent_id(agent))
        .ok_or_else(|| CoorError::Protocol("the identity answer has no agent id".into()))?;
    let role = answer["role"]
        .as_str()
        .ok_or_else(|| CoorError::Protocol("the identity answer has no role".into()))?;
    Ok(Identity {
        agent: agent.to_string(),
        role: role.chars().take(32).collect(),
    })
}

/// Release each lease that the job id holds (no process of the job runs
/// now), then end the token when `revoke` is true.
pub(super) fn release(
    settings: &Settings,
    token: &Token,
    agent: &str,
    revoke: bool,
    diag: &mut dyn Write,
) {
    let client = Client::new(&settings.endpoint, &settings.channel, token);
    let scrub = |err: CoorError| token.scrub(&err.to_string());
    match client.get_json("leases") {
        Ok(answer) => {
            let leases = answer["leases"].as_array().cloned().unwrap_or_default();
            for key in leases
                .iter()
                .filter(|l| l["holder"].as_str() == Some(agent))
                .filter_map(|l| l["key"].as_str())
            {
                let line = match LeaseKey::parse(key) {
                    Ok(parsed) => {
                        match client.delete_json(&format!("leases/{}", parsed.path_part())) {
                            Ok(_) => format!("coor job: released the lease {key} of {agent}"),
                            Err(err) => {
                                format!("coor job: cannot release the lease {key}: {}", scrub(err))
                            }
                        }
                    }
                    Err(_) => {
                        format!("coor job: the lease {key:?} has a key that coor cannot release")
                    }
                };
                let _ = writeln!(diag, "{line}");
            }
        }
        Err(err) => {
            let _ = writeln!(
                diag,
                "coor job: cannot list the leases of {agent}: {}",
                scrub(err)
            );
        }
    }
    if revoke {
        let line = match client.post_json("identity/revoke", &json!({})) {
            Ok(_) => format!("coor job: revoked the job token of {agent}"),
            Err(err) => format!(
                "coor job: cannot revoke the job token of {agent}: {}; run coor token revoke --agent {agent}",
                scrub(err)
            ),
        };
        let _ = writeln!(diag, "{line}");
    }
}
