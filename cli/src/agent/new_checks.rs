//! The checks of `coor agent new` before a write (NeoTech/agent-swarm#497): the agent id against the pattern of the channel notes, the live streams of the presence route (docs/protocol.md) and the other local agent folders, and no link as the agent folder.

use std::path::Path;

use crate::credentials::Token;
use crate::error::CoorError;
use crate::settings::Settings;

use super::layout::Layout;

/// Refuse a new agent id that the channel notes do not permit, or that has
/// a live stream: a second agent with the id of a running one (#497).
pub(super) fn check_id(
    (settings, token, agent): (&Settings, &Token, &str),
    layout: &Layout,
    force: bool,
) -> Result<(), CoorError> {
    if force {
        return Ok(());
    }
    // A second local folder with the same id on the same channel: two agents
    // would share one id (its leases and direct messages), as with a live
    // stream. Leases and messages are per channel: the same id on a
    // different channel is a different agent (#500).
    let agents = layout.root.parent().unwrap_or(&layout.root);
    if let Some(other) = super::list::holders(agents, &settings.channel, agent)?
        .into_iter()
        .find(|name| *name != layout.name)
    {
        return Err(CoorError::Config(format!(
            "the agent id {agent} is the id of the local agent {other} too; use a token of a different id, or give --force"
        )));
    }
    let client = crate::http::Client::new(&settings.endpoint, &settings.channel, token);
    if let Some(why) = crate::notes::pattern_refusal(&client, agent)? {
        return Err(CoorError::Config(why));
    }
    let live = crate::who::live_agents(client.get_json("presence")?)?;
    if live.iter().any(|id| id == agent) {
        return Err(CoorError::Config(format!(
            "the agent id {agent} has a live stream on the channel (coor who --live); stop that agent, use a new name, or give --force"
        )));
    }
    Ok(())
}

/// A link as the agent folder would let `new` change a different folder.
/// `coor agent init` keeps its rule: it resolves the link.
pub(super) fn no_link(agents: &Path, name: &str) -> Result<(), CoorError> {
    let named = agents.join(name);
    if std::fs::symlink_metadata(&named).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(CoorError::Config(format!(
            "{} is a symbolic link; coor agent new uses a real folder: remove the link or use a new name",
            named.display()
        )));
    }
    Ok(())
}
