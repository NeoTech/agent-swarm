//! The option checks of the one-lease modes of `coor digest --help-wanted`: `--refuse <PR>` (NeoTech/agent-swarm#590) and `--started <PR>` (NeoTech/agent-swarm#589); split from crate::digest_args for its size.

use crate::digest_args::DigestArgs;
use crate::error::CoorError;

/// `--refuse` ends one lease and reads no PR, so it takes no option that
/// selects or prints PRs.
pub(crate) fn validate_refuse(parsed: &DigestArgs, seen: &[String]) -> Result<(), CoorError> {
    const WITH: [&str; 9] = [
        "agent-id",
        "channel",
        "help",
        "help-wanted",
        "home",
        "reason",
        "refuse",
        "repo",
        "worker-url",
    ];
    if parsed.refuse.is_some() != parsed.reason.is_some() {
        return Err(CoorError::Usage(
            "--refuse <PR> and --reason <text> go together".into(),
        ));
    }
    let other = seen.iter().find(|name| !WITH.contains(&name.as_str()));
    match (parsed.refuse, other) {
        (Some(_), Some(other)) => Err(CoorError::Usage(format!("--refuse takes no --{other}"))),
        _ => Ok(()),
    }
}

/// `--started` confirms one take and reads no PR (#589): like `--refuse`, it
/// takes no option that selects or prints PRs. `--repo` stays: the run checks
/// it against the channel like `--take`.
pub(crate) fn validate_started(parsed: &DigestArgs, seen: &[String]) -> Result<(), CoorError> {
    const WITH: [&str; 8] = [
        "agent-id",
        "channel",
        "help",
        "help-wanted",
        "home",
        "repo",
        "started",
        "worker-url",
    ];
    let other = seen.iter().find(|name| !WITH.contains(&name.as_str()));
    match (parsed.started, other) {
        (Some(_), Some(other)) => Err(CoorError::Usage(format!("--started takes no --{other}"))),
        _ => Ok(()),
    }
}
