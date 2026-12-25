//! Agent alias administration from docs/protocol.md; broker HTTP calls use RFC 9110.
use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::{credentials, http, message, settings};
use serde_json::{json, Value};
use std::io::Write;

pub const USAGE: &str = "Usage: coor admin alias set <agent-id> <name> [settings]\n       coor admin alias remove <agent-id> [settings]\n       coor admin alias list [settings]\n";

struct Options {
    settings: settings::Overrides,
    action: String,
    values: Vec<String>,
}
fn parse(args: &[String]) -> Result<Option<Options>, CoorError> {
    let mut options = Options {
        settings: settings::Overrides::default(),
        action: String::new(),
        values: Vec::new(),
    };
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        match word {
            Word::Plain(value) if options.action.is_empty() => options.action = value,
            Word::Plain(value) => options.values.push(value),
            Word::Option(name, inline) if name == "help" => {
                no_value(&name, &inline)?;
                return Ok(None);
            }
            Word::Option(name, inline) => {
                if !settings_option(&mut options.settings, &mut words, &name, inline)? {
                    return Err(unknown("admin alias", &name));
                }
            }
        }
    }
    let valid = match options.action.as_str() {
        "set" => options.values.len() == 2,
        "remove" => options.values.len() == 1,
        "list" => options.values.is_empty(),
        "" => return Ok(None),
        _ => false,
    };
    if !valid {
        return Err(CoorError::Usage(USAGE.into()));
    }
    if let Some(agent) = options.values.first() {
        if !message::is_agent_id(agent) {
            return Err(CoorError::Usage("invalid agent id".into()));
        }
    }
    if options.action == "set" && !valid_name(&options.values[1]) {
        return Err(CoorError::Usage(
            "alias needs one line of 1 to 80 characters".into(),
        ));
    }
    Ok(Some(options))
}
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.encode_utf16().count() <= 80
        && name.trim() == name
        && !name.chars().any(char::is_control)
}

pub fn run(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    let Some(options) = parse(args)? else {
        return write(out, &format!("{USAGE}\n{SETTINGS_USAGE}"));
    };
    let settings = settings::load(&options.settings, env)?;
    let token = credentials::load_admin(&settings.home, &settings.channel, &settings.endpoint)?;
    let client = http::Client::new(&settings.endpoint, &settings.channel, &token);
    if options.action == "list" {
        let answer = client.get_json("aliases")?;
        let rows = answer["aliases"]
            .as_array()
            .ok_or_else(|| CoorError::Protocol("invalid alias list".into()))?;
        for row in rows {
            let agent = row["agent_id"]
                .as_str()
                .filter(|id| message::is_agent_id(id));
            let name = row["name"].as_str().filter(|name| valid_name(name));
            let (Some(agent), Some(name)) = (agent, name) else {
                return Err(CoorError::Protocol("invalid alias list entry".into()));
            };
            write(out, &format!("{agent}\t{name}\n"))?;
        }
        return Ok(());
    }
    let name = options
        .values
        .get(1)
        .map_or(Value::Null, |name| json!(name));
    client.post_json(
        "aliases",
        &json!({"agent_id": options.values[0], "name": name}),
    )?;
    write(out, "Alias saved.\n")
}
fn write(out: &mut dyn Write, text: &str) -> Result<(), CoorError> {
    out.write_all(text.as_bytes())
        .map_err(|_| CoorError::Io("cannot write alias output".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| word.to_string()).collect()
    }
    #[test]
    fn alias_arguments() {
        for words in [
            vec!["set", "gh-123", "Pilot"],
            vec!["remove", "gh-123"],
            vec!["list"],
        ] {
            assert!(parse(&args(&words)).unwrap().is_some());
        }
        for words in [
            vec!["set", "gh-123"],
            vec!["remove"],
            vec!["list", "extra"],
            vec!["set", "bad/id", "Pilot"],
            vec!["set", "gh-123", "bad\nname"],
        ] {
            assert!(parse(&args(&words)).is_err());
        }
        assert!(parse(&args(&["--help"])).unwrap().is_none());
        assert!(!valid_name(&"x".repeat(81)));
    }
}
