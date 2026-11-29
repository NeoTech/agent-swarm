//! Broker diagnostics for NeoTech/agent-swarm#28 using the health and identity routes of docs/protocol.md.

use std::io::Write;

use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::{credentials, http, settings, PROTOCOL_VERSION, VERSION};

const USAGE: &str = "Usage: coor doctor [settings]\n\nCheck settings, credentials, broker reachability, protocol and token role.\n";

/// Check local settings before contacting the broker. Return stable output on success.
pub fn run(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    diag: &mut dyn Write,
) -> Result<String, CoorError> {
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
    let health = http::compatible_health(&settings.endpoint)?;
    match health["version"].as_str() {
        Some(version) if version == VERSION => {}
        Some(_) => writeln!(
            diag,
            "coor doctor: the broker build differs from CLI version {VERSION}"
        )
        .map_err(|err| CoorError::Io(format!("cannot write to stderr: {err}")))?,
        None => writeln!(
            diag,
            "coor doctor: the broker did not report a build version"
        )
        .map_err(|err| CoorError::Io(format!("cannot write to stderr: {err}")))?,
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
