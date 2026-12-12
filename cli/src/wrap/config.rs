//! The `[wrap]` table of `config.toml` (NeoTech/agent-swarm#446, #464, #477): the senders of direct messages, the nudge switch, the rules during a turn and the tool profiles; the TOML form is from docs/agent.md.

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
    /// What a direct line does while the tool works on a turn (#464).
    pub when_busy: WhenBusy,
    /// What a nudge and the line of an ended monitor do while the tool works
    /// on a turn (#477).
    pub nudge_when_busy: WhenBusy,
}

/// `when_busy` and `nudge_when_busy` of `[wrap]`: the rule for a direct line,
/// or for a nudge and the line of an ended monitor, while the tool works on
/// a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WhenBusy {
    /// Type it when the field shows and is empty (the default). A tool
    /// profile with `input_when_busy = false` holds it.
    #[default]
    Type,
    /// Hold it until the tool wrote nothing for 1.5 seconds.
    Hold,
}

impl Default for WrapConfig {
    fn default() -> WrapConfig {
        WrapConfig {
            direct_from: Vec::new(),
            nudge: true,
            tools: Vec::new(),
            when_busy: WhenBusy::Type,
            nudge_when_busy: WhenBusy::Type,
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

    /// True when a direct line is typed while this tool works on a turn.
    pub fn type_when_busy(&self, profile: Option<&Profile>) -> bool {
        self.when_busy == WhenBusy::Type && profile.is_some_and(|p| p.input_when_busy)
    }

    /// True when a nudge and the line of an ended monitor are typed while
    /// this tool works on a turn (#477).
    pub fn nudge_when_busy(&self, profile: Option<&Profile>) -> bool {
        self.nudge_when_busy == WhenBusy::Type && profile.is_some_and(|p| p.input_when_busy)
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
            "when_busy" => config.when_busy = when_busy(value, key)?,
            "nudge_when_busy" => config.nudge_when_busy = when_busy(value, key)?,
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

fn when_busy(value: &toml::Value, key: &str) -> Result<WhenBusy, String> {
    match value.as_str() {
        Some("type") => Ok(WhenBusy::Type),
        Some("hold") => Ok(WhenBusy::Hold),
        _ => Err(format!("'{key}' must be \"type\" or \"hold\"")),
    }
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
        input_when_busy: true,
        hint: Vec::new(),
        paste_mark: None,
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
            "hint" => {
                profile.hint = strings(value, "hint")?;
                // A hint of only `*` and spaces matches each dim text: then
                // dim text of the user counts as empty again (#451).
                let bad = |h: &String| {
                    h.chars().any(char::is_control)
                        || !h.chars().any(|c| c != '*' && !c.is_whitespace())
                };
                if profile.hint.iter().any(bad) {
                    return Err(format!(
                        "each 'tool.{name}.hint' must have visible text other than '*'"
                    ));
                }
            }
            "input_when_busy" => {
                profile.input_when_busy = value.as_bool().ok_or_else(|| {
                    format!("'tool.{name}.input_when_busy' must be true or false")
                })?;
            }
            "paste_mark" => {
                let mark = value
                    .as_str()
                    .filter(|mark| !mark.trim().is_empty() && !mark.chars().any(char::is_control))
                    .ok_or_else(|| format!("'tool.{name}.paste_mark' must be visible text"))?;
                profile.paste_mark = Some(mark.to_string());
            }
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
        assert_eq!(config.when_busy, WhenBusy::Type);
        assert_eq!(config.nudge_when_busy, WhenBusy::Type);
        assert!(config.nudge_when_busy(config.profile("claude").as_ref()));
        assert!(!config.nudge_when_busy(None));
        assert!(config.profile("claude").unwrap().input_when_busy);
        assert!(config.type_when_busy(config.profile("claude").as_ref()));
        assert!(!config.type_when_busy(None));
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
        assert_eq!(config.profile("claude").unwrap().paste_mark, None);
        let mark = read("[tool.codex]\nprompt = \"›\"\npaste_mark = \"[Pasted \"\n").unwrap();
        let mark = mark.profile("codex").unwrap().paste_mark;
        assert_eq!(mark.as_deref(), Some("[Pasted "));
    }

    #[test]
    fn when_busy_and_a_profile_that_refuses_input_during_a_turn() {
        let hold = read("when_busy = \"hold\"").unwrap();
        assert_eq!(hold.when_busy, WhenBusy::Hold);
        assert!(!hold.type_when_busy(hold.profile("claude").as_ref()));
        let typed = read("when_busy = \"type\"\n[tool.codex]\nprompt = \"›\"\n").unwrap();
        assert!(typed.type_when_busy(typed.profile("codex").as_ref()));
        let refuses = read("[tool.codex]\nprompt = \"›\"\ninput_when_busy = false\n").unwrap();
        let codex = refuses.profile("codex");
        assert!(!codex.as_ref().unwrap().input_when_busy);
        assert!(!refuses.type_when_busy(codex.as_ref()));
    }

    #[test]
    fn nudge_when_busy_is_its_own_key() {
        let hold = read("nudge_when_busy = \"hold\"").unwrap();
        assert_eq!(hold.nudge_when_busy, WhenBusy::Hold);
        assert!(!hold.nudge_when_busy(hold.profile("claude").as_ref()));
        // The direct lines keep their own rule.
        assert!(hold.type_when_busy(hold.profile("claude").as_ref()));
        let direct_held = read("when_busy = \"hold\"\nnudge_when_busy = \"type\"").unwrap();
        assert!(direct_held.nudge_when_busy(direct_held.profile("claude").as_ref()));
        let refuses = read("[tool.codex]\nprompt = \"›\"\ninput_when_busy = false\n").unwrap();
        assert!(!refuses.nudge_when_busy(refuses.profile("codex").as_ref()));
        let err = read("nudge_when_busy = \"later\"").unwrap_err();
        assert!(err.contains("'nudge_when_busy' must be"), "{err}");
    }

    #[test]
    fn the_hint_texts_of_a_profile() {
        // The built-in profile knows the hints of the recorded screens.
        let config = read("").unwrap();
        assert_eq!(config.profile("claude").unwrap().hint.len(), 2);
        let config = read("[tool.codex]\nprompt = \"›\"\nhint = [\"Ask *\"]\n").unwrap();
        assert_eq!(config.profile("codex").unwrap().hint, ["Ask *"]);
        // No `hint`: each dim text is text.
        let config = read("[tool.codex]\nprompt = \"›\"\n").unwrap();
        assert!(config.profile("codex").unwrap().hint.is_empty());
        // A hint that matches each dim text is refused (#451).
        for bad in ["\"*\"", "\" * \"", "\"\"", "\"a\\tb\"", "1"] {
            let text = format!("[tool.x]\nprompt = \"a\"\nhint = [{bad}]\n");
            assert!(read(&text).is_err(), "{text}");
        }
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
            "when_busy = \"wait\"",
            "when_busy = true",
            "nudge_when_busy = \"wait\"",
            "nudge_when_busy = false",
            "nudge_busy = \"type\"",
            "[tool.x]\nprompt = \"a\"\ninput_when_busy = \"no\"",
            "[tool.x]\nprompt = \"a\"\npaste_mark = \" \"",
            "[tool.x]\nprompt = \"a\"\npaste_mark = 1",
            "[tool.x]\nframed = true",
            "[tool.x]\nprompt = \" \"",
            "[tool.x]\nprompt = \"a\"\nkeys = 1",
        ] {
            assert!(read(text).is_err(), "{text}");
        }
    }
}
