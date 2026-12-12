//! The `[wrap]` table of `config.toml` (NeoTech/agent-swarm#446): the senders of direct messages, the nudge switch and the tool profiles; the TOML form is from docs/agent.md.

use std::path::Path;

use crate::error::CoorError;
use crate::message;
use crate::settings::{self, CONFIG_FILE};

use super::screen::Profile;

/// The settings of `coor wrap`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrapConfig {
    /// The senders whose `DIRECT` messages are typed. Empty: none.
    pub direct_from: Vec<String>,
    /// False: no nudge line is typed.
    pub nudge: bool,
    /// The profiles of `[wrap.tool.<name>]`.
    pub tools: Vec<Profile>,
}

impl Default for WrapConfig {
    fn default() -> WrapConfig {
        WrapConfig {
            direct_from: Vec::new(),
            nudge: true,
            tools: Vec::new(),
        }
    }
}

impl WrapConfig {
    /// The profile of a tool: the one of the file, then the built-in one.
    pub fn profile(&self, tool: &str) -> Option<Profile> {
        self.tools
            .iter()
            .find(|profile| profile.name == tool)
            .cloned()
            .or_else(|| Profile::built_in(tool))
    }
}

/// Read the `[wrap]` table of the settings folder. No table gives the defaults.
pub fn load(home: &Path) -> Result<WrapConfig, CoorError> {
    let path = home.join(CONFIG_FILE);
    match settings::read_config(&path)?.wrap {
        Some(table) => parse(&table)
            .map_err(|why| CoorError::Config(format!("{}: [wrap]: {why}", path.display()))),
        None => Ok(WrapConfig::default()),
    }
}

fn strings(value: &toml::Value, key: &str) -> Result<Vec<String>, String> {
    let bad = || format!("'{key}' must be a list of strings");
    value
        .as_array()
        .ok_or_else(bad)?
        .iter()
        .map(|item| item.as_str().map(str::to_string).ok_or_else(bad))
        .collect()
}

/// Check the table. An unknown key is an error: a wrong key name must not
/// turn a safety setting off without a message.
pub fn parse(table: &toml::Table) -> Result<WrapConfig, String> {
    let mut config = WrapConfig::default();
    for (key, value) in table {
        match key.as_str() {
            "direct_from" => {
                let ids = strings(value, key)?;
                if let Some(bad) = ids.iter().find(|id| !sender(id)) {
                    return Err(format!("'{bad}' in direct_from is not an agent id"));
                }
                config.direct_from = ids.iter().map(|id| console_sender(id)).collect();
            }
            "nudge" => {
                config.nudge = value.as_bool().ok_or("'nudge' must be true or false")?;
            }
            "tool" => {
                let tools = value.as_table().ok_or("'tool' must be a table")?;
                for (name, profile) in tools {
                    config.tools.push(tool(name, profile)?);
                }
            }
            _ => return Err(format!("unknown key '{key}'")),
        }
    }
    Ok(config)
}

/// An agent id or a console sender (`web-console-<user>`, or the old
/// spelling `web-console:<user>`).
fn sender(id: &str) -> bool {
    message::is_agent_id(&console_sender(id))
}

/// The broker sets `from` of a web console message to `web-console-<user>`
/// (worker/src/gate.ts); `web-console:<user>` is only its audit name. The
/// old spelling of a config file becomes the sender form, so that it still
/// matches (#459).
fn console_sender(id: &str) -> String {
    match id.strip_prefix("web-console:") {
        Some(user) => format!("web-console-{user}"),
        None => id.to_string(),
    }
}

fn tool(name: &str, value: &toml::Value) -> Result<Profile, String> {
    let table = value
        .as_table()
        .ok_or_else(|| format!("'tool.{name}' must be a table"))?;
    let mut profile = Profile {
        name: name.to_string(),
        prompt: String::new(),
        framed: false,
        dialog: Vec::new(),
    };
    for (key, value) in table {
        match key.as_str() {
            "prompt" => {
                profile.prompt = value
                    .as_str()
                    .ok_or_else(|| format!("'tool.{name}.prompt' must be a string"))?
                    .to_string();
            }
            "framed" => {
                profile.framed = value
                    .as_bool()
                    .ok_or_else(|| format!("'tool.{name}.framed' must be true or false"))?;
            }
            "dialog" => profile.dialog = strings(value, "dialog")?,
            _ => return Err(format!("unknown key 'tool.{name}.{key}'")),
        }
    }
    if profile.prompt.trim().is_empty() || profile.prompt.chars().any(char::is_control) {
        return Err(format!("'tool.{name}.prompt' must be visible text"));
    }
    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<WrapConfig, String> {
        parse(&toml::from_str::<toml::Table>(text).unwrap())
    }

    #[test]
    fn the_defaults_type_no_direct_message() {
        let config = read("").unwrap();
        assert!(config.direct_from.is_empty() && config.nudge);
        assert_eq!(config.profile("claude").unwrap().prompt, "❯");
        assert!(config.profile("codex").is_none());
    }

    #[test]
    fn the_keys_of_the_table() {
        let config = read(
            "direct_from = [\"boss\", \"web-console:ann\"]\nnudge = false\n[tool.codex]\nprompt = \"›\"\ndialog = [\"Allow\"]\n[tool.claude]\nprompt = \">\"\nframed = true\n",
        )
        .unwrap();
        assert_eq!(config.direct_from, ["boss", "web-console-ann"]);
        assert!(!config.nudge);
        assert_eq!(config.profile("codex").unwrap().dialog, ["Allow"]);
        // A profile of the file replaces the built-in one.
        assert_eq!(config.profile("claude").unwrap().prompt, ">");
    }

    #[test]
    fn both_console_spellings_give_the_sender_of_the_broker() {
        let config = read("direct_from = [\"web-console-ann\", \"web-console:bob\"]").unwrap();
        assert_eq!(config.direct_from, ["web-console-ann", "web-console-bob"]);
        assert!(read("direct_from = [\"web-console:Bad\"]").is_err());
    }

    #[test]
    fn bad_values_are_refused() {
        for text in [
            "direct_form = [\"boss\"]",
            "direct_from = \"boss\"",
            "direct_from = [\"all\"]",
            "direct_from = [\"Group:x\"]",
            "nudge = 1",
            "[tool.x]\nframed = true",
            "[tool.x]\nprompt = \" \"",
            "[tool.x]\nprompt = \"a\"\nkeys = 1",
        ] {
            assert!(read(text).is_err(), "{text}");
        }
    }
}
