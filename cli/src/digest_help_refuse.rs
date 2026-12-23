//! `coor digest --help-wanted --refuse <PR> --reason <text>` (NeoTech/agent-swarm#590): give back the own `file:pr/<PR>` lease of a `--take` and say why on the channel; the routes of docs/protocol.md, sections 4 and 7.

use serde_json::{json, Value};

use crate::credentials;
use crate::digest::DigestArgs;
use crate::digest_help::{take_repo, with_retries};
use crate::error::CoorError;
use crate::http::Client;
use crate::lease_release::{self, Failure};
use crate::message;
use crate::send::{self, SendOptions};
use crate::settings;

/// The channel line of a refusal.
fn line(pr: u64, reason: &str) -> String {
    format!("PR #{pr} refused, lease file:pr/{pr} released: {reason}")
}

/// Release the lease of the caller on the PR, then send the line. The
/// holder is the agent of the token, not an option: an admin token could
/// else end the lease of a different agent.
pub(crate) fn run(
    parsed: &DigestArgs,
    pr: u64,
    reason: &str,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<String, CoorError> {
    let settings = settings::load(&parsed.overrides, env)?;
    take_repo(parsed, settings.channel.as_str())?;
    let token = credentials::load_channel(&settings.home, &settings.channel)?;
    let options = SendOptions::new("all", &line(pr, reason));
    // A line that cannot be sent is refused before the release.
    send::check(&options)?;
    if token.scrub(&options.message) != options.message {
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
    let released = with_retries(|| {
        lease_release::release(&client, &own, Some(reason)).map_err(|failure| match failure {
            Failure::BadKey => CoorError::Protocol(format!("the lease key {key} is not valid")),
            Failure::Refused(err) => err,
        })
    });
    match released {
        // The answer of the first try was lost: the lease was live above.
        Err(err) if !lease_release::is_gone(&err) => return Err(err),
        _ => {}
    }
    let mut stored = Vec::new();
    if let Err(err) = send::run(&settings, &token, &options, &mut stored) {
        eprintln!("coor digest: the lease {key} is released, but the line with the reason is not confirmed");
        return Err(err);
    }
    let seq = serde_json::from_slice::<Value>(&stored)
        .ok()
        .and_then(|stored| message::seq_of(&stored));
    let answer = json!({"op": "refuse", "pr": pr, "key": key, "reason": reason, "seq": seq});
    Ok(format!("{answer}\n"))
}
