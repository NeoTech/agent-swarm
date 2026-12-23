//! The `[wrap]` table of `config.toml` (NeoTech/agent-swarm#446, #464, #477, #480): the senders of direct messages, the nudge switch, the rule during a turn, the quiet limit, the delivery path and the tool profiles; the TOML form is from docs/agent.md.

use std::path::Path;
use std::time::Duration;

use crate::error::CoorError;
use crate::message;
use crate::settings::{self, CONFIG_FILE};

use super::deliver::QUIET_LIMIT;
use super::deny::{self, DenyConfig};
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
    /// The longest wait of a line for a quiet tool (#477). Zero (the
    /// default): no wait. `None`: no limit (the old rule).
    pub quiet_limit: Option<Duration>,
    /// How a line reaches the tool (#480): typed (the default) or a channel.
    pub deliver: Deliver,
    /// The longest wait for the channel server after the start (#480).
    pub channel_wait: Duration,
    /// True: run `coor preflight` before the start and before each task (#541).
    pub preflight: bool,
    /// The commands that the tool refuses (#522).
    pub deny: DenyConfig,
}

/// `deliver` of `[wrap]` and `--deliver` (#480).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Deliver {
    /// Type each line into the input field of the tool (the default).
    #[default]
    Type,
    /// Send each line as a Claude Code channel event (`coor channel`).
    Channel,
}

impl Deliver {
    /// The value of the key or the flag: `type` or `channel`.
    pub fn from_word(word: &str) -> Option<Deliver> {
        [Deliver::Type, Deliver::Channel]
            .into_iter()
            .find(|deliver| deliver.word() == word)
    }

    /// The word of the key and the flag.
    pub fn word(self) -> &'static str {
        match self {
            Deliver::Type => "type",
            Deliver::Channel => "channel",
        }
    }
}

/// The default of `channel_wait`: two minutes, time for the dialog of
/// Claude Code at the start (docs/wrap.md, "Channel delivery").
pub const CHANNEL_WAIT: Duration = Duration::from_secs(120);

/// The highest `channel_wait` in seconds: one hour.
pub const MAX_CHANNEL_WAIT_S: i64 = 3600;

/// The highest `quiet_limit` in seconds: one day.
pub const MAX_QUIET_LIMIT_S: i64 = 86_400;

/// `when_busy` of `[wrap]`: the rule for a direct line while the tool works
/// on a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WhenBusy {
    /// Type it when the field shows and is empty (the default). A tool
    /// profile with `input_when_busy = false` holds it.
    #[default]
    Type,
    /// Hold it until the tool is quiet, as a nudge.
    Hold,
}

impl Default for WrapConfig {
    fn default() -> WrapConfig {
        WrapConfig {
            direct_from: Vec::new(),
            nudge: true,
            tools: Vec::new(),
            when_busy: WhenBusy::Type,
            quiet_limit: Some(QUIET_LIMIT),
            deliver: Deliver::Type,
            channel_wait: CHANNEL_WAIT,
            preflight: true,
            deny: DenyConfig::default(),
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

pub(super) fn strings(value: &toml::Value, key: &str) -> Result<Vec<String>, String> {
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
            "when_busy" => {
                config.when_busy = match value.as_str() {
                    Some("type") => WhenBusy::Type,
                    Some("hold") => WhenBusy::Hold,
                    _ => return Err("'when_busy' must be \"type\" or \"hold\"".into()),
                };
            }
            "quiet_limit" => config.quiet_limit = quiet_limit(value)?,
            "deliver" => {
                config.deliver = value
                    .as_str()
                    .and_then(Deliver::from_word)
                    .ok_or("'deliver' must be \"type\" or \"channel\"")?;
            }
            "channel_wait" => {
                config.channel_wait = match value {
                    toml::Value::Integer(s) if (1..=MAX_CHANNEL_WAIT_S).contains(s) => {
                        Duration::from_secs(s.unsigned_abs())
                    }
                    _ => {
                        return Err(format!(
                            "'channel_wait' must be seconds from 1 to {MAX_CHANNEL_WAIT_S}"
                        ))
                    }
                };
            }
            "preflight" => {
                config.preflight = value.as_bool().ok_or("'preflight' must be true or false")?;
            }
            "deny" => config.deny = deny::parse(value)?,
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

/// `quiet_limit`: seconds from 0 to one day, or `false` for no limit (#477).
/// 0 (the default) types the nudge like a direct line; `false` keeps the old
/// rule: the nudge waits for a quiet tool.
fn quiet_limit(value: &toml::Value) -> Result<Option<Duration>, String> {
    let bad = || format!("'quiet_limit' must be seconds from 0 to {MAX_QUIET_LIMIT_S}, or false");
    match value {
        toml::Value::Boolean(false) => Ok(None),
        toml::Value::Integer(s) if (0..=MAX_QUIET_LIMIT_S).contains(s) => {
            Ok(Some(Duration::from_secs(s.unsigned_abs())))
        }
        _ => Err(bad()),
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
        dim_is_suggestion: false,
        bracketed_paste: false,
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
            "dim_is_suggestion" => {
                profile.dim_is_suggestion = value.as_bool().ok_or_else(|| {
                    format!("'tool.{name}.dim_is_suggestion' must be true or false")
                })?;
            }
            "bracketed_paste" => {
                profile.bracketed_paste = value.as_bool().ok_or_else(|| {
                    format!("'tool.{name}.bracketed_paste' must be true or false")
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
#[path = "config_tests.rs"]
mod tests;
