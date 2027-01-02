//! Read and write agent.env of NeoTech/agent-swarm#329: `KEY=value` lines that a POSIX shell (`.`) and a systemd EnvironmentFile both read; syntax from POSIX sh quoting and systemd.exec(5).

use std::collections::BTreeMap;
use std::path::Path;

use crate::error::CoorError;

pub const AGENT: &str = "AGENT";
pub const TOOL: &str = "TOOL";
pub const TOOL_CONFIG_DIR: &str = "TOOL_CONFIG_DIR";
pub const COOR_HOME: &str = "COOR_HOME";
pub const REPO: &str = "REPO";
pub const FORK: &str = "FORK";
pub const GIT_BASE: &str = "GIT_BASE";
pub const CLONE: &str = "CLONE";
pub const HOST_LABEL: &str = "HOST_LABEL";
pub const SLEEP_S: &str = "SLEEP_S";
pub const IDLE_SLEEP_S: &str = "IDLE_SLEEP_S";
pub const SESSION_TIMEOUT_S: &str = "SESSION_TIMEOUT_S";
pub const MIN_FREE_DISK_GB: &str = "MIN_FREE_DISK_GB";

// Optional keys of `coor agent run` (#330). init does not write them; it keeps them.
/// The most sessions in one UTC day (grok: the daily cap of its plan).
pub const DAILY_MAX: &str = "DAILY_MAX";
/// The model of each session. Empty: the default of the tool.
pub const MODEL: &str = "MODEL";
/// `off` skips `coor preflight` before each round (a test host).
pub const PREFLIGHT: &str = "PREFLIGHT";
/// `1` permits a Claude or GPT model in agy.
pub const AGY_ALLOW_CLAUDE_GPT: &str = "AGY_ALLOW_CLAUDE_GPT";
/// Seconds between two sends of the `session` status while a session runs (#357).
pub const SESSION_BEAT_S: &str = "SESSION_BEAT_S";
/// A file of `KEY=value` lines for the environment of the tool only (#468); mode 600.
pub const TOOL_ENV_FILE: &str = "TOOL_ENV_FILE";
/// A file with the standing instructions of the owner for each round (#468).
pub const FOCUS_FILE: &str = "FOCUS_FILE";
/// The check for work before each session (#696): `builtin` or a command.
pub const WORK_CHECK: &str = "WORK_CHECK";
/// With `WORK_CHECK`, a session starts at least each this many hours.
pub const WORK_CHECK_MAX_H: &str = "WORK_CHECK_MAX_H";

/// The keys in the order of the file.
pub const KEYS: [&str; 13] = [
    AGENT,
    TOOL,
    TOOL_CONFIG_DIR,
    COOR_HOME,
    REPO,
    FORK,
    GIT_BASE,
    CLONE,
    HOST_LABEL,
    SLEEP_S,
    IDLE_SLEEP_S,
    SESSION_TIMEOUT_S,
    MIN_FREE_DISK_GB,
];

/// The limits and their defaults. `init` keeps a valid value of the user.
pub const LIMITS: [(&str, &str); 4] = [
    (SLEEP_S, "60"),
    (IDLE_SLEEP_S, "300"),
    (SESSION_TIMEOUT_S, "3600"),
    (MIN_FREE_DISK_GB, "5"),
];

/// The longest agent.env that coor reads.
const MAX_BYTES: u64 = 16 * 1024;

const HEADER: &str = "# The settings of one coor agent. `coor agent init` writes this file (NeoTech/agent-swarm#329).\n# init keeps your values of TOOL_CONFIG_DIR, HOST_LABEL and the limits; it sets the other keys.\n";

/// The values of agent.env. Unknown keys are kept, so that a newer file stays.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentEnv {
    pub values: BTreeMap<String, String>,
}

impl AgentEnv {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    pub fn set(&mut self, key: &str, value: &str) {
        self.values.insert(key.to_string(), value.to_string());
    }

    /// Parse the text of agent.env. A bad line is an error with its line number.
    pub fn parse(text: &str) -> Result<AgentEnv, String> {
        let mut env = AgentEnv::default();
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let bad = || format!("line {}: use KEY=value", index + 1);
            let (key, value) = line.split_once('=').ok_or_else(bad)?;
            if !is_key(key) {
                return Err(bad());
            }
            if expands(value) {
                return Err(format!(
                    "line {}: sh expands $ and ` in {key}, but coor reads the value as it is; \
                     put the value in single quotes or write the path in full",
                    index + 1
                ));
            }
            let value = unquote(value).ok_or_else(bad)?;
            if env.values.insert(key.to_string(), value).is_some() {
                return Err(format!("line {}: {key} is given twice", index + 1));
            }
        }
        Ok(env)
    }

    /// The text of the file: the known keys in order, then the unknown keys.
    pub fn render(&self) -> Result<String, CoorError> {
        self.render_with(HEADER, &KEYS)
    }

    /// The text of a file with a different header and key order (wrap.env, #497).
    pub fn render_with(&self, header: &str, order: &[&str]) -> Result<String, CoorError> {
        let mut text = String::from(header);
        let known = order.iter().filter_map(|k| self.values.get_key_value(*k));
        let other = self
            .values
            .iter()
            .filter(|(k, _)| !order.contains(&k.as_str()));
        for (key, value) in known.chain(other) {
            let value = quote(value).ok_or_else(|| {
                CoorError::Config(format!(
                    "the value of {key} has a quote, a backslash or a control character"
                ))
            })?;
            text.push_str(&format!("{key}={value}\n"));
        }
        Ok(text)
    }

    /// Read `path`. `Ok(None)` when the file does not exist.
    pub fn read(path: &Path) -> Result<Option<AgentEnv>, CoorError> {
        match std::fs::symlink_metadata(path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(CoorError::Io(format!(
                    "cannot read {}: {err}",
                    path.display()
                )))
            }
            Ok(meta) if !meta.is_file() => {
                return Err(CoorError::Config(format!(
                    "{} must be a regular file, not a link or a folder",
                    path.display()
                )))
            }
            Ok(meta) if meta.len() > MAX_BYTES => {
                return Err(CoorError::Config(format!(
                    "{} is larger than {MAX_BYTES} bytes",
                    path.display()
                )))
            }
            Ok(_) => {}
        }
        let text = std::fs::read_to_string(path)
            .map_err(|err| CoorError::Config(format!("cannot read {}: {err}", path.display())))?;
        AgentEnv::parse(&text)
            .map(Some)
            .map_err(|why| CoorError::Config(format!("{}: {why}", path.display())))
    }
}

/// True for a valid limit value: a whole number above 0.
pub fn valid_limit(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 9
        && value.bytes().all(|b| b.is_ascii_digit())
        && value.bytes().any(|b| b != b'0')
}

fn is_key(key: &str) -> bool {
    key.bytes().next().is_some_and(|b| b.is_ascii_uppercase())
        && key
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// A plain value, or a value in single quotes when it has other characters.
fn quote(value: &str) -> Option<String> {
    if value
        .chars()
        .any(|c| c.is_control() || matches!(c, '\'' | '"' | '\\'))
    {
        return None;
    }
    let plain = value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"_./:@+-,".contains(&b));
    Some(if plain {
        value.to_string()
    } else {
        format!("'{value}'")
    })
}

/// True when `. agent.env` in sh would expand the value: a `$` or a `` ` ``
/// that is not in single quotes. coor and a systemd EnvironmentFile do not
/// expand it the same way, so such a value is refused and the file has one
/// meaning for each reader. `render` writes `$` only in single quotes.
fn expands(value: &str) -> bool {
    let single = value.len() >= 2 && value.starts_with('\'') && value.ends_with('\'');
    !single && value.contains(['$', '`'])
}

fn unquote(value: &str) -> Option<String> {
    let inner = match value.as_bytes() {
        [b'\'', .., b'\''] | [b'"', .., b'"'] if value.len() >= 2 => &value[1..value.len() - 1],
        _ => value,
    };
    let bad = inner
        .chars()
        .any(|c| c.is_control() || matches!(c, '\'' | '"' | '\\'));
    let unquoted_space = inner.len() == value.len() && inner.contains(char::is_whitespace);
    (!bad && !unquoted_space).then(|| inner.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_round_trips_and_keeps_unknown_keys() {
        let mut env = AgentEnv::default();
        env.set(TOOL, "codex");
        env.set(CLONE, "/home/a b/agents/x/repo");
        env.set("EXTRA_KEY", "1");
        env.set(AGENT, "x");
        let text = env.render().unwrap();
        assert!(
            text.contains("AGENT=x\nTOOL=codex\nCLONE='/home/a b/agents/x/repo'\nEXTRA_KEY=1\n")
        );
        assert_eq!(AgentEnv::parse(&text).unwrap(), env);
    }

    #[test]
    fn bad_lines_and_values_are_refused() {
        assert!(AgentEnv::parse("lower=1").is_err());
        assert!(AgentEnv::parse("NOEQUALS").is_err());
        assert!(AgentEnv::parse("A=1\nA=2").unwrap_err().contains("twice"));
        assert!(AgentEnv::parse("A=two words").is_err());
        assert!(AgentEnv::parse("A='it's'").is_err());
        assert_eq!(
            AgentEnv::parse("# note\n\nA=\"x y\"").unwrap().get("A"),
            Some("x y")
        );
        let mut env = AgentEnv::default();
        env.set(TOOL, "a\nB=1");
        assert!(env.render().is_err());
    }

    #[test]
    fn a_value_that_sh_expands_is_refused_and_a_single_quoted_one_is_literal() {
        for bad in [
            "TOOL_CONFIG_DIR=\"$HOME/.x\"",
            "TOOL_CONFIG_DIR=$HOME/.x",
            "HOST_LABEL=\"`hostname`\"",
            "HOST_LABEL=a`b",
        ] {
            let err = AgentEnv::parse(bad).unwrap_err();
            assert!(err.contains("sh expands"), "{bad}: {err}");
        }
        let env = AgentEnv::parse("TOOL_CONFIG_DIR='$HOME/.x'").unwrap();
        assert_eq!(env.get(TOOL_CONFIG_DIR), Some("$HOME/.x"));
        // A value with `$` is written in single quotes, so sh reads it
        // literally too, and it reads back the same.
        let text = env.render().unwrap();
        assert!(text.contains("TOOL_CONFIG_DIR='$HOME/.x'\n"), "{text}");
        assert_eq!(AgentEnv::parse(&text).unwrap(), env);
    }

    #[test]
    fn limits_are_whole_numbers_above_zero() {
        assert!(valid_limit("60"));
        for bad in ["", "0", "00", "-1", "1.5", "abc", "9999999999"] {
            assert!(!valid_limit(bad), "{bad}");
        }
    }
}
