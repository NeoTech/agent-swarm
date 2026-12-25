//! `coor churn list` and `coor churn clear <key>` of NeoTech/agent-swarm#332: the items of the Churning box and the clear of one item, with the churn routes of docs/protocol.md (section 7, "Churn clear"); RFC 3339 times.
use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::http::Client;
use crate::install::clock::utc_text;
use crate::lease_key::LeaseKey;
use crate::{credentials, settings};
use serde_json::{json, Value};
use std::fmt::Write;

pub const USAGE: &str = "\
Usage: coor churn list [--json] [--jq <expression>] [settings]
       coor churn clear <key> [settings]
list: print the items of the Churning box: key, cycles, agents, last release time and reasons.
      --json prints the broker answer. --jq <expression> filters it (it implies --json).
clear: remove one item from the box after you act on it. The key shows again after a new
       short hold. <key> is an issue number, issue:<N>, review, file:<path> or coordinator:main.
       Only an admin token or a person in the console can clear.
";

/// One parsed `coor churn` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// GET the box; `true` prints the broker answer.
    List(bool),
    /// POST the clear of one key.
    Clear(String),
}

/// Parse the words after `coor churn`. `None` means: print the help.
pub fn parse(args: &[String]) -> Result<Option<(Action, settings::Overrides)>, CoorError> {
    Ok(parse_jq(args)?.map(|(action, overrides, _)| (action, overrides)))
}

/// One parsed `coor churn` command with the `--jq` expression of `list` (#393).
pub type Parsed = (Action, settings::Overrides, Option<String>);

/// Parse the words after `coor churn` with `--jq`. Only `list` takes it, and it implies `--json`.
pub fn parse_jq(args: &[String]) -> Result<Option<Parsed>, CoorError> {
    let mut overrides = settings::Overrides::default();
    let mut plain = Vec::new();
    let mut json = false;
    let mut jq = None;
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        match word {
            Word::Plain(value) => plain.push(value),
            Word::Option(name, inline) if name == "help" => {
                no_value(&name, &inline)?;
                return Ok(None);
            }
            Word::Option(name, inline) if name == "json" => {
                no_value(&name, &inline)?;
                json = true;
            }
            Word::Option(name, inline) if name == "jq" => {
                crate::jq::option(&mut jq, &mut words, inline)?;
            }
            Word::Option(name, inline) => {
                if !settings_option(&mut overrides, &mut words, &name, inline)? {
                    return Err(unknown("churn", &name));
                }
            }
        }
    }
    if jq.is_some() && !matches!(plain.as_slice(), [verb] if verb == "list") {
        return Err(crate::jq::only_for("coor churn list"));
    }
    let action = match plain.as_slice() {
        [] => return Ok(None),
        [verb] if verb == "list" => Action::List(json || jq.is_some()),
        [verb, key] if verb == "clear" && !json => Action::Clear(
            LeaseKey::parse(key)
                .map_err(CoorError::Usage)?
                .as_str()
                .into(),
        ),
        _ => return Err(CoorError::Usage(USAGE.into())),
    };
    Ok(Some((action, overrides, jq)))
}

/// Text from the broker without control characters: the terminal shows it as data.
fn safe(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).collect()
}

/// The text of a list answer: one line for each item, the newest last release first.
pub fn format_list(answer: &Value) -> Result<String, CoorError> {
    let bad = || CoorError::Protocol("the churn answer has invalid data".into());
    let items = answer["churn"].as_array().ok_or_else(bad)?;
    if items.is_empty() {
        return Ok("No lease churns.\n".into());
    }
    let mut text = String::new();
    for item in items {
        let key = item["key"].as_str().ok_or_else(bad)?;
        let cycles = item["cycles"].as_u64().ok_or_else(bad)?;
        let last = item["last_ms"].as_u64().ok_or_else(bad)?;
        let agents = item["agents"].as_array().ok_or_else(bad)?;
        let agents: Vec<String> = agents
            .iter()
            .map(|agent| agent.as_str().map(safe).ok_or_else(bad))
            .collect::<Result<_, _>>()?;
        let mut line = format!(
            "{} · {cycles} cycles · {} · last {}",
            safe(key),
            agents.join(", "),
            utc_text(last / 1000)
        );
        let reasons: Vec<String> = item["reasons"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|entry| {
                        Some(format!(
                            "{} ({})",
                            safe(entry["reason"].as_str()?),
                            entry["count"].as_u64()?
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !reasons.is_empty() {
            line.push_str(" · reasons: ");
            line.push_str(&reasons.join("; "));
        }
        writeln!(text, "{line}").map_err(|_| bad())?;
    }
    Ok(text)
}

/// The text of a clear answer. An answer without the boolean `cleared` is bad broker data.
pub fn format_clear(key: &str, answer: &Value) -> Result<String, CoorError> {
    match answer["cleared"].as_bool() {
        Some(true) => Ok(format!("Cleared {key} from the Churning box.\n")),
        Some(false) => Ok(format!(
            "{key} is not in the Churning box. Nothing changed.\n"
        )),
        None => Err(CoorError::Protocol(
            "the churn clear answer has no 'cleared' field".into(),
        )),
    }
}

/// Send one action to the broker.
pub fn apply(client: &Client, action: &Action) -> Result<String, CoorError> {
    match action {
        Action::List(true) => {
            let answer = client.get_json("churn")?;
            let text = serde_json::to_string(&answer)
                .map_err(|_| CoorError::Protocol("cannot print the churn answer".into()))?;
            Ok(format!("{text}\n"))
        }
        Action::List(false) => format_list(&client.get_json("churn")?),
        Action::Clear(key) => format_clear(
            key,
            &client.post_json("churn/clear", &json!({ "key": key }))?,
        ),
    }
}

/// Run `coor churn`.
pub fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let Some((action, overrides, jq)) = parse_jq(args)? else {
        return Ok(format!("{USAGE}\n{SETTINGS_USAGE}"));
    };
    let settings = settings::load(&overrides, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let text = apply(
        &Client::new(&settings.endpoint, &settings.channel, &token),
        &action,
    )?;
    crate::jq::filter_text(jq.as_deref(), text)
}

#[cfg(test)]
#[path = "churn_tests.rs"]
mod tests;
