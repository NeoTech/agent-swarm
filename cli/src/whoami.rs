//! `coor whoami` (NeoTech/agent-swarm#424): the agent id, channel, role and settings folder of this session, from the settings and the identity route of docs/protocol.md; never the token.

use std::io::Write;

use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::{credentials, http, message, settings};

const USAGE: &str = "Usage: coor whoami [--json] [settings]\n\nPrint the agent id, channel, role and settings folder of this session.\nThe role and the id of the token come from the broker; with no broker or no\ncredential the role is 'unknown'. The token is never printed.\n";

/// The roles of the identity route (docs/protocol.md), as in coor doctor.
const ROLES: [&str; 8] = [
    "reader",
    "sender",
    "worker",
    "coordinator",
    "admin",
    "channel-admin",
    "bridge",
    "ci-reporter",
];

/// The broker identity of the stored token: its agent id and role.
fn identity(settings: &settings::Settings) -> Result<(Option<String>, String), CoorError> {
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let answer =
        http::Client::new(&settings.endpoint, &settings.channel, &token).get_json("identity")?;
    let role = answer["role"]
        .as_str()
        .filter(|role| ROLES.contains(role))
        .ok_or_else(|| {
            CoorError::Protocol("the identity response has no valid token role".into())
        })?;
    let agent = answer["agent"]
        .as_str()
        .filter(|agent| message::is_agent_id(agent))
        .map(str::to_owned);
    Ok((agent, role.to_owned()))
}

fn say(diag: &mut dyn Write, line: &str) -> Result<(), CoorError> {
    writeln!(diag, "coor whoami: {line}")
        .map_err(|err| CoorError::Io(format!("cannot write to stderr: {err}")))
}

/// Print who this session is. The id is the id of the token when the broker
/// gives one (the broker uses it), else `agent_id` of the settings. A
/// difference, or an id that is not in config.toml, gives a stderr line with
/// the fix.
pub fn run(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    diag: &mut dyn Write,
) -> Result<String, CoorError> {
    let mut flags = settings::Overrides::default();
    let (mut help, mut json) = (false, false);
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        let Word::Option(name, inline) = word else {
            return Err(CoorError::Usage(
                "coor whoami takes no positional argument".into(),
            ));
        };
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                help = true;
            }
            "json" => {
                no_value(&name, &inline)?;
                json = true;
            }
            _ => {
                if !settings_option(&mut flags, &mut words, &name, inline)? {
                    return Err(unknown("whoami", &name));
                }
            }
        }
    }
    if help {
        return Ok(format!("{USAGE}\n{SETTINGS_USAGE}"));
    }
    let settings = settings::load(&flags, env)?;
    let config = settings.home.join(settings::CONFIG_FILE);
    let (token_agent, role) = match identity(&settings) {
        Ok(found) => found,
        Err(err) => {
            say(
                diag,
                &format!("cannot read the identity of the token: {err}"),
            )?;
            (None, "unknown".to_owned())
        }
    };
    let agent = match (settings.agent_id.as_deref(), token_agent.as_deref()) {
        (Some(set), Some(token)) if set != token => {
            // The fix names the place that set the id: the option, the variable or the file.
            let place = if flags.agent_id.is_some() {
                "the --agent-id option".to_owned()
            } else if env(settings::ENV_AGENT_ID).is_some_and(|id| !id.trim().is_empty()) {
                format!("{} in the environment", settings::ENV_AGENT_ID)
            } else {
                format!("agent_id in {}", config.display())
            };
            say(diag, &format!(
                "the agent_id in the settings is {set}, but the token belongs to agent {token}; the broker uses {token}. Change {place} to {token}"
            ))?;
            token
        }
        (Some(set), _) => set,
        (None, Some(token)) => {
            say(diag, &format!(
                "agent_id is not set; the token belongs to agent {token}. Run coor login again, or set agent_id = \"{token}\" in {}",
                config.display()
            ))?;
            token
        }
        (None, None) => {
            return Err(CoorError::Config(format!(
                "no agent id: agent_id is not set in {}, COOR_AGENT_ID or --agent-id, and the broker gave no identity; run coor login --channel {} --home \"{}\"",
                config.display(),
                settings.channel.as_str(),
                settings.home.display()
            )))
        }
    }
    .to_owned();
    let home = settings.home.to_string_lossy().into_owned();
    if json {
        let value = serde_json::json!({
            "agent_id": agent,
            "channel": settings.channel.as_str(),
            "role": role,
            "home": home,
        });
        return Ok(format!("{value}\n"));
    }
    Ok(format!(
        "agent_id={agent}\nchannel={}\nrole={role}\nhome={home}\n",
        settings.channel.as_str()
    ))
}

#[cfg(test)]
#[path = "whoami_tests.rs"]
mod tests;
