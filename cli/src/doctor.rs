//! Broker diagnostics for NeoTech/agent-swarm#28 using the health and identity routes of docs/protocol.md.

use std::io::Write;

use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::{credentials, http, settings, PROTOCOL_VERSION, VERSION};

#[cfg(windows)]
pub(crate) const SECRET_FILES: [&str; 3] = [
    credentials::CREDENTIALS_FILE,
    crate::install::admin::ADMIN_FILE,
    crate::install::cf_credentials::CLOUDFLARE_FILE,
];

#[cfg(windows)]
const REPAIR_USAGE: &str =
    "\n  --fix-permissions  Set owner-only access on the settings folder's credential files.\n";

const USAGE: &str = "Usage: coor doctor [settings]\n\nCheck settings, credentials, broker reachability, protocol and token role.\n\n  --github           Also read with the GitHub CLI (gh, or the program in COOR_GH) if its\n                     login can push to the default branch or merge, and warn if it can.\n";

/// Check local settings before contacting the broker. Return stable output on success.
pub fn run(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    diag: &mut dyn Write,
) -> Result<String, CoorError> {
    let mut flags = settings::Overrides::default();
    let mut help = false;
    let mut github = false;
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
            "github" => {
                no_value(&name, &inline)?;
                github = true;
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
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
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
    let client = http::Client::new(&settings.endpoint, &settings.channel, &token);
    let identity = client.get_json("identity")?;
    let role = match identity["role"].as_str() {
        Some(
            role @ ("reader" | "sender" | "worker" | "coordinator" | "admin" | "channel-admin"
            | "bridge" | "ci-reporter"),
        ) => role,
        _ => {
            return Err(CoorError::Protocol(
                "the identity response has no valid token role".into(),
            ))
        }
    };
    if let (Some(config), Some(token_agent)) =
        (settings.agent_id.as_deref(), identity["agent"].as_str())
    {
        if config != token_agent {
            writeln!(
                diag,
                "coor doctor: the agent_id in the settings is {config}, but the token belongs to agent {token_agent}; the broker uses {token_agent}. Use the id of the token: set agent_id = \"{token_agent}\" in config.toml (or run coor join again) and send direct messages to {token_agent}. Use one token for each running process"
            )
            .map_err(|err| CoorError::Io(format!("cannot write to stderr: {err}")))?;
        }
    }
    // The agent id pattern of the channel notes (#338): a warning, not a failure.
    if let Some(agent) = identity["agent"]
        .as_str()
        .filter(|agent| crate::message::is_agent_id(agent))
    {
        crate::notes::doctor_check(&client, agent, diag)?;
    }
    // Issue #652: no other command shows the pending sends that a flush leaves. A warning, not a failure.
    let outbox = match crate::outbox::doctor_note(&settings, &token) {
        Ok(note) => note,
        Err(err) => Some(format!("cannot count the pending sends: {err}")),
    };
    if let Some(note) = outbox {
        writeln!(diag, "coor doctor: {note}")
            .map_err(|err| CoorError::Io(format!("cannot write to stderr: {err}")))?;
    }
    let mut text = format!(
        "settings=ok\ncredentials=ok\nbroker=ok\nprotocol={PROTOCOL_VERSION}\nrole={role}\n"
    );
    // Issue #355: the model of the [model] table; a local model also gets its endpoint check.
    if let Some(model) = crate::model_check::load(&settings.home)? {
        let health = crate::model_check::health(&model);
        let class = if model.local { "local" } else { "hosted" };
        text.push_str(&format!("model={class} {}\n", model.id));
        if let Some(endpoint) = &model.endpoint {
            text.push_str(&match health {
                Ok(()) => format!("endpoint=up {endpoint}\n"),
                Err(down) => format!("endpoint=down {endpoint} {}\n", down.word()),
            });
        }
    }
    // Issue #522: the limits at GitHub are the real ones; the deny policy of `coor wrap` is not.
    if github {
        text.push_str(&crate::doctor_github::check(
            settings.channel.as_str(),
            env,
            diag,
        )?);
    }
    Ok(text)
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
