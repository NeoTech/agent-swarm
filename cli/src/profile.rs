//! Agent profile commands per docs/console.md and RFC 9110; profile metadata grants no broker role.
use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::{credentials, http, message, settings};
use serde_json::{json, Map, Value};
use std::io::Write;

pub const USAGE: &str = "Usage: coor admin profile set <agent> [--name <name>] [--owner <login>] [--contact <text>] [--purpose <text>] [--group <group>] [settings]\n       coor admin profile show <agent> [settings]\n       coor admin profile list [settings]\n       coor profile set <agent> [--contact <text>] [--purpose <text>] [settings]\nRepeated --group values replace the profile groups. Use --group= to clear them.\n";
struct Options {
    settings: settings::Overrides,
    action: String,
    agent: Option<String>,
    fields: Map<String, Value>,
}
pub fn valid_owner(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 39
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value.as_bytes()[value.len() - 1].is_ascii_alphanumeric()
}
fn valid_text(value: &str, max: usize) -> bool {
    value.encode_utf16().count() <= max
        && value.trim() == value
        && !value.chars().any(char::is_control)
}
fn parse(args: &[String], admin: bool) -> Result<Option<Options>, CoorError> {
    let mut options = Options {
        settings: settings::Overrides::default(),
        action: String::new(),
        agent: None,
        fields: Map::new(),
    };
    let mut groups = Vec::new();
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        match word {
            Word::Plain(value) if options.action.is_empty() => options.action = value,
            Word::Plain(value) if options.agent.is_none() => options.agent = Some(value),
            Word::Plain(_) => return Err(CoorError::Usage(USAGE.into())),
            Word::Option(name, inline) if name == "help" => {
                no_value(&name, &inline)?;
                return Ok(None);
            }
            Word::Option(name, inline) => {
                if ["name", "owner", "contact", "purpose", "group"].contains(&name.as_str()) {
                    if !admin && name != "contact" && name != "purpose" {
                        return Err(CoorError::Usage(
                            "an owner can change contact and purpose only".into(),
                        ));
                    }
                    let value = words.value(&name, inline)?;
                    let valid = match name.as_str() {
                        "owner" => valid_owner(&value),
                        "name" => !value.is_empty() && valid_text(&value, 80),
                        "group" => {
                            value.is_empty()
                                || (value.len() <= 32
                                    && value.as_bytes()[0].is_ascii_lowercase()
                                    && value.bytes().all(|b| {
                                        b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'
                                    }))
                        }
                        _ => valid_text(&value, 256),
                    };
                    if !valid {
                        return Err(CoorError::Usage("invalid profile field".into()));
                    }
                    if name == "group" {
                        if !value.is_empty() && !groups.contains(&value) {
                            groups.push(value);
                        }
                        options.fields.insert("groups".into(), json!(groups));
                    } else {
                        options.fields.insert(name, json!(value));
                    }
                } else if !settings_option(&mut options.settings, &mut words, &name, inline)? {
                    return Err(unknown("profile", &name));
                }
            }
        }
    }
    if options.action.is_empty() {
        return Ok(None);
    }
    if options
        .agent
        .as_deref()
        .is_some_and(|agent| !message::is_agent_id(agent))
        || groups.len() > 16
    {
        return Err(CoorError::Usage("invalid profile agent or groups".into()));
    }
    let valid = match options.action.as_str() {
        "set" => options.agent.is_some() && !options.fields.is_empty(),
        "show" => admin && options.agent.is_some() && options.fields.is_empty(),
        "list" => admin && options.agent.is_none() && options.fields.is_empty(),
        _ => false,
    };
    if !valid {
        return Err(CoorError::Usage(USAGE.into()));
    }
    Ok(Some(options))
}
pub fn run(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
    admin: bool,
) -> Result<(), CoorError> {
    let Some(mut options) = parse(args, admin)? else {
        return write(out, &format!("{USAGE}\n{SETTINGS_USAGE}"));
    };
    let settings = settings::load(&options.settings, env)?;
    let token = if admin {
        credentials::load_admin(&settings.home, &settings.channel)?
    } else {
        credentials::load_channel(&settings.home, &settings.channel)?
    };
    let client = http::Client::new(&settings.endpoint, &settings.channel, &token);
    if options.action == "set" {
        options
            .fields
            .insert("agent_id".into(), json!(options.agent));
        client.post_json(
            if admin { "profiles" } else { "profile" },
            &Value::Object(options.fields),
        )?;
        return write(out, "Profile saved.\n");
    }
    let path = options.agent.map_or_else(
        || "profiles".into(),
        |agent| format!("profiles?agent_id={agent}"),
    );
    let answer = client.get_json(&path)?;
    let profiles = answer["profiles"]
        .as_array()
        .ok_or_else(|| CoorError::Protocol("invalid profile list".into()))?;
    for profile in profiles {
        write(out, &format!("{profile}\n"))?;
    }
    Ok(())
}
fn write(out: &mut dyn Write, text: &str) -> Result<(), CoorError> {
    out.write_all(text.as_bytes())
        .map_err(|_| CoorError::Io("cannot write profile output".into()))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }
    #[test]
    fn profile_arguments_and_owner_limits() {
        for words in [
            vec![
                "set",
                "worker",
                "--owner",
                "ExampleUser",
                "--name",
                "Pilot",
                "--group",
                "build",
            ],
            vec!["show", "worker"],
            vec!["list"],
        ] {
            assert!(parse(&args(&words), true).unwrap().is_some());
        }
        for words in [
            vec!["set", "worker"],
            vec!["show"],
            vec!["list", "worker"],
            vec!["set", "bad/id", "--purpose", "Build"],
            vec!["set", "worker", "--contact", "bad\nline"],
            vec!["set", "worker", "--owner", "bad/login"],
        ] {
            assert!(parse(&args(&words), true).is_err());
        }
        assert!(parse(&args(&["set", "worker", "--owner", "Other"]), false).is_err());
        assert!(parse(&args(&["set", "worker", "--purpose", "Build"]), false).is_ok());
        assert_eq!(
            parse(&args(&["set", "worker", "--group="]), true)
                .unwrap()
                .unwrap()
                .fields["groups"],
            json!([])
        );
    }
}
