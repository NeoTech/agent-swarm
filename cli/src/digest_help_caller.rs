//! The caller of `coor digest --help-wanted --take` (NeoTech/agent-swarm#562): the options, the settings, or the identity route of docs/protocol.md.

use serde_json::Value;

use crate::digest_help_eval::CallerIdentity;
use crate::error::CoorError;
use crate::message;

/// Who takes the lease. `--take` must know it, or it can lease a PR of the
/// caller. With no agent id (option or settings) and no account, the id is
/// the one of the broker token: `identity` reads it, and is not called in the
/// other cases. An answer with no valid agent id is refused, before any lease.
pub(crate) fn take_caller(
    agent: Option<String>,
    account: Option<String>,
    identity: impl FnOnce() -> Result<Value, CoorError>,
) -> Result<CallerIdentity, CoorError> {
    if agent.is_some() || account.is_some() {
        return Ok(CallerIdentity { agent, account });
    }
    let answer = identity()?;
    let agent = answer["agent"]
        .as_str()
        .filter(|agent| message::is_agent_id(agent))
        .ok_or_else(|| {
            CoorError::Config(
                "--take does not know the caller: agent_id is not set and the broker gave no agent id; give --agent <id> or --account <login>, or run coor login again".into(),
            )
        })?;
    Ok(CallerIdentity {
        agent: Some(agent.to_owned()),
        account: None,
    })
}

#[cfg(test)]
#[path = "digest_help_caller_tests.rs"]
mod tests;
