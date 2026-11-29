//! Broker diagnostics for NeoTech/agent-swarm#28 using the health and identity routes of docs/protocol.md.

use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::{credentials, http, settings, PROTOCOL_VERSION};

const USAGE: &str = "Usage: coor doctor [settings]\n\nCheck settings, credentials, broker reachability, protocol and token role.\n";

/// Check local settings before contacting the broker. Return stable output on success.
pub fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let mut flags = settings::Overrides::default();
    let mut help = false;
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        let Word::Option(name, inline) = word else {
            return Err(CoorError::Usage(
                "coor doctor takes no positional argument".into(),
            ));
        };
        if name == "help" {
            no_value(&name, &inline)?;
            help = true;
        } else if !settings_option(&mut flags, &mut words, &name, inline)? {
            return Err(unknown("doctor", &name));
        }
    }
    if help {
        return Ok(format!("{USAGE}\n{SETTINGS_USAGE}"));
    }

    let settings = settings::load(&flags, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel)?;
    let health = http::health(&settings.endpoint)?;
    if health["ok"].as_bool() != Some(true) || health["service"].as_str() != Some("coor") {
        return Err(CoorError::Protocol(
            "the health response does not identify a healthy coor broker".into(),
        ));
    }
    match health["protocol"].as_u64() {
        Some(version) if version == u64::from(PROTOCOL_VERSION) => {}
        Some(version) => {
            return Err(CoorError::Version(format!(
                "broker protocol {version} differs from CLI protocol {PROTOCOL_VERSION}"
            )))
        }
        None => {
            return Err(CoorError::Protocol(
                "the health response has no valid protocol version".into(),
            ))
        }
    }
    let identity =
        http::Client::new(&settings.endpoint, &settings.channel, &token).get_json("identity")?;
    let role = match identity["role"].as_str() {
        Some(
            role @ ("reader" | "sender" | "worker" | "coordinator" | "admin" | "channel-admin"),
        ) => role,
        _ => {
            return Err(CoorError::Protocol(
                "the identity response has no valid token role".into(),
            ))
        }
    };
    Ok(format!(
        "settings=ok\ncredentials=ok\nbroker=ok\nprotocol={PROTOCOL_VERSION}\nrole={role}\n"
    ))
}
