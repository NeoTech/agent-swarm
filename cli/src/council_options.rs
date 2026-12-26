//! The vote options of `coor council seek` (NeoTech/agent-swarm#666): `--voters`, `--quorum` and `--minutes`; own design, docs/decisions/666-council-voters.md.

use super::{usage, Parsed};
use crate::council_state::{self as state, Quorum, VoteRule};
use crate::error::CoorError;
use crate::message;

/// The voters, the quorum and the time of a round, from the command line.
pub(super) fn vote_options(
    parsed: &Parsed,
) -> Result<(Vec<String>, Option<VoteRule>, i64), CoorError> {
    let round_secs = match &parsed.minutes {
        None => state::ROUND_SECS,
        Some(text) => text
            .parse::<i64>()
            .ok()
            .filter(|n| (state::MIN_MINUTES..=state::MAX_MINUTES).contains(n))
            .map(|n| n * 60)
            .ok_or_else(|| usage("--minutes needs a whole number from 1 to 1440"))?,
    };
    let Some(list) = &parsed.voters else {
        return Ok((Vec::new(), None, round_secs));
    };
    let mut voters: Vec<String> = Vec::new();
    for name in list
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|name| !name.is_empty())
    {
        if !message::is_agent_id(name) {
            return Err(usage(&format!(
                "--voters: '{}' is not an agent id",
                state::fit(name, 40)
            )));
        }
        if voters.iter().any(|voter| voter == name) {
            return Err(usage(&format!("--voters names {name} twice")));
        }
        voters.push(name.to_string());
    }
    if !(state::MIN_VOTERS..=state::MAX_VOTERS).contains(&voters.len()) {
        return Err(usage("--voters needs 2 to 20 agent ids"));
    }
    let quorum = match &parsed.quorum {
        None => Quorum::All,
        Some(word) => Quorum::read(word).ok_or_else(|| usage("--quorum is 'all' or 'majority'"))?,
    };
    let count = voters.len();
    Ok((voters, Some(VoteRule { count, quorum }), round_secs))
}
