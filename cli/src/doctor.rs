//! Broker diagnostics for NeoTech/agent-swarm#28 using the health and identity routes of docs/protocol.md.

use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::{credentials, http, settings, PROTOCOL_VERSION};

#[cfg(windows)]
pub(crate) const SECRET_FILES: [&str; 3] = [
    credentials::CREDENTIALS_FILE,
    crate::install::admin::ADMIN_FILE,
    crate::install::cf_credentials::CLOUDFLARE_FILE,
];

#[cfg(windows)]
const REPAIR_USAGE: &str =
    "\n  --fix-permissions  Set owner-only access on the settings folder's credential files.\n";

const USAGE: &str = "Usage: coor doctor [settings]\n\nCheck settings, credentials, broker reachability, protocol and token role.\n";

/// Check local settings before contacting the broker. Return stable output on success.
pub fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let mut flags = settings::Overrides::default();
    let mut help = false;
    #[cfg(windows)]
    let mut repair = false;
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        let Word::Option(name, inline) = word else {
            return Err(CoorError::Usage(
                "coor doctor takes no positional argument".into(),
            ));
        };
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                help = true;
            }
            #[cfg(windows)]
            "fix-permissions" => {
                no_value(&name, &inline)?;
                repair = true;
            }
            _ => {
                if !settings_option(&mut flags, &mut words, &name, inline)? {
                    return Err(unknown("doctor", &name));
                }
            }
        }
    }
    if help {
        let usage = format!("{USAGE}\n{SETTINGS_USAGE}");
        #[cfg(windows)]
        let usage = usage + REPAIR_USAGE;
        return Ok(usage);
    }
    #[cfg(windows)]
    if repair {
        let home = settings::home_dir(&flags, env)?;
        return repair_permissions(&home);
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

#[cfg(windows)]
fn repair_permissions(home: &std::path::Path) -> Result<String, CoorError> {
    let mut count = 0;
    for name in SECRET_FILES {
        let path = home.join(name);
        match crate::secret_permissions::repair(&path) {
            Ok(repaired) => count += usize::from(repaired),
            Err(err) => {
                return Err(CoorError::Config(format!(
                    "cannot set an owner-only Windows ACL on {}: {err} ({count} credential files repaired)",
                    path.display()
                )))
            }
        }
    }
    Ok(format!("Credential files repaired: {count}\n"))
}
