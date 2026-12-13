//! The config.toml of an agent COOR_HOME (NeoTech/agent-swarm#329, #497): the broker keys, the agent id and the `[wrap]` table of `coor agent new`; TOML syntax of toml.io v1.0.0, `[wrap]` keys of docs/wrap.md.

use std::path::Path;

use crate::error::CoorError;
use crate::install::secret_file::{replace_private, write_new_private};
use crate::settings::CONFIG_FILE;

use super::broker::AgentConfig;

fn quote(text: &str) -> String {
    serde_json::json!(text).to_string()
}

/// The config.toml text: a new file, or the old text with a new agent_id.
/// The other keys and tables of the old file stay. No agent id (an access
/// request that waits, #497) writes no agent_id line.
pub(super) fn config_text(old: Option<&str>, config: &AgentConfig) -> String {
    let id_line = config
        .agent_id
        .as_deref()
        .map(|id| format!("agent_id = {}\n", quote(id)))
        .unwrap_or_default();
    let Some(old) = old else {
        return format!(
            "worker_url = {}\nchannel = {}\n{id_line}",
            quote(&config.worker_url),
            quote(config.channel.as_str())
        );
    };
    let (mut text, mut top) = (String::new(), true);
    for line in old.lines() {
        let start = line.trim_start();
        if top && start.starts_with('[') {
            text.push_str(&id_line);
            top = false;
        }
        let is_id = start
            .strip_prefix("agent_id")
            .is_some_and(|rest| rest.trim_start().starts_with('='));
        if !(top && is_id) {
            text.push_str(line);
            text.push('\n');
        }
    }
    if top {
        text.push_str(&id_line);
    }
    text
}

/// The text of config.toml, `None` when it does not exist.
pub(super) fn read_text(home: &Path) -> Result<Option<String>, CoorError> {
    let path = home.join(CONFIG_FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(CoorError::Config(format!(
            "cannot read {}: {err}",
            path.display()
        ))),
    }
}

/// Write `text` as config.toml (mode 600): a new file or a replacement.
pub(super) fn write_text(home: &Path, text: &str, existed: bool) -> Result<(), CoorError> {
    let path = home.join(CONFIG_FILE);
    if existed {
        replace_private(&path, text)
    } else {
        write_new_private(&path, text)
    }
}

pub(super) fn write_config(home: &Path, config: &AgentConfig) -> Result<(), CoorError> {
    let old = read_text(home)?;
    let text = config_text(old.as_deref(), config);
    if toml::from_str::<toml::Table>(&text).is_err() {
        return Err(CoorError::Config(format!(
            "cannot set agent_id in {}; edit the file",
            home.join(CONFIG_FILE).display()
        )));
    }
    write_text(home, &text, old.is_some())
}

/// The `[wrap]` keys that `coor agent new` sets. `None`: keep the value of
/// the file (a new table gets the default).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WrapWant {
    pub direct_from: Option<Vec<String>>,
    pub quiet_limit: Option<u64>,
}

fn list(ids: &[String]) -> String {
    let items: Vec<String> = ids.iter().map(|id| quote(id)).collect();
    format!("[{}]", items.join(", "))
}

/// The lines of the managed keys. `nudge` is not written: true is the
/// default of `coor wrap`.
fn lines(direct: Option<&[String]>, quiet: Option<u64>) -> String {
    let mut text = String::new();
    if let Some(ids) = direct {
        text.push_str(&format!("direct_from = {}\n", list(ids)));
    }
    if let Some(seconds) = quiet {
        text.push_str(&format!("quiet_limit = {seconds}\n"));
    }
    text
}

fn key_of(line: &str) -> Option<&str> {
    let (key, _) = line.split_once('=')?;
    Some(key.trim())
}

/// The config text with the `[wrap]` table of `want`, or `None` when the
/// text has it already. A new table always has `direct_from` (empty: nudges
/// only). A table that coor cannot edit line by line is an error.
pub(super) fn with_wrap(old: &str, want: &WrapWant) -> Result<Option<String>, CoorError> {
    let bad = || CoorError::Config(format!("{CONFIG_FILE} is not valid TOML; edit the file"));
    let table: toml::Table = toml::from_str(old).map_err(|_| bad())?;
    let Some(wrap) = table.get("wrap") else {
        let direct = want.direct_from.clone().unwrap_or_default();
        let mut text = old.to_string();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str("\n[wrap]\n");
        text.push_str(&lines(Some(&direct), want.quiet_limit));
        return checked(text, want).map(Some);
    };
    let ids = |value: Option<&toml::Value>| -> Option<Vec<String>> {
        value?
            .as_array()?
            .iter()
            .map(|v| v.as_str().map(str::to_string))
            .collect()
    };
    let direct = want
        .direct_from
        .as_ref()
        .filter(|want| ids(wrap.get("direct_from")).as_ref() != Some(*want));
    let quiet = want.quiet_limit.filter(|want| {
        wrap.get("quiet_limit").and_then(toml::Value::as_integer) != i64::try_from(*want).ok()
    });
    if direct.is_none() && quiet.is_none() {
        return Ok(None);
    }
    let cannot = || {
        CoorError::Config(format!(
            "cannot set [wrap] in {CONFIG_FILE}: write the table as [wrap] with one key on each line, or edit the file"
        ))
    };
    let all: Vec<&str> = old.lines().collect();
    let start = all
        .iter()
        .position(|line| line.trim() == "[wrap]")
        .ok_or_else(cannot)?;
    let mut text = String::new();
    for (index, line) in all.iter().enumerate() {
        let in_table = index > start
            && all[start + 1..=index]
                .iter()
                .all(|l| !l.trim_start().starts_with('['));
        let managed = match key_of(line) {
            Some("direct_from") => direct.is_some(),
            Some("quiet_limit") => quiet.is_some(),
            _ => false,
        };
        if !(in_table && managed) {
            text.push_str(line);
            text.push('\n');
        }
        if index == start {
            text.push_str(&lines(direct.map(Vec::as_slice), quiet));
        }
    }
    checked(text, want).map(Some)
}

/// The new text must hold the wanted values, and `coor wrap` must read it.
fn checked(text: String, want: &WrapWant) -> Result<String, CoorError> {
    let cannot = || {
        CoorError::Config(format!(
            "cannot set [wrap] in {CONFIG_FILE}: a key has more than one line; edit the file"
        ))
    };
    let table: toml::Table = toml::from_str(&text).map_err(|_| cannot())?;
    let wrap = table
        .get("wrap")
        .and_then(toml::Value::as_table)
        .ok_or_else(cannot)?;
    if let Some(ids) = &want.direct_from {
        let found: Option<Vec<&str>> = wrap
            .get("direct_from")
            .and_then(toml::Value::as_array)
            .map(|items| items.iter().filter_map(toml::Value::as_str).collect());
        if found != Some(ids.iter().map(String::as_str).collect()) {
            return Err(cannot());
        }
    }
    #[cfg(feature = "wrap")]
    crate::wrap::config::parse(wrap)
        .map_err(|why| CoorError::Config(format!("{CONFIG_FILE}: [wrap]: {why}")))?;
    Ok(text)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::channel::Channel;

    fn ids(items: &[&str]) -> Option<Vec<String>> {
        Some(items.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn a_new_agent_id_keeps_the_other_keys_and_tables() {
        let config = AgentConfig {
            worker_url: "https://b.test".into(),
            channel: Channel::parse("o/r").unwrap(),
            agent_id: Some("gh-1.bot".into()),
        };
        let fresh = config_text(None, &config);
        assert_eq!(
            fresh,
            "worker_url = \"https://b.test\"\nchannel = \"o/r\"\nagent_id = \"gh-1.bot\"\n"
        );
        let old = "worker_url = \"https://b.test\"\nagent_id = \"old\"\ngroups = [\"w\"]\n\n[preflight]\nagent_id = \"not-top\"\n";
        let text = config_text(Some(old), &config);
        let table: toml::Table = toml::from_str(&text).unwrap();
        assert_eq!(table["agent_id"].as_str(), Some("gh-1.bot"));
        assert_eq!(table["groups"][0].as_str(), Some("w"));
        assert_eq!(table["preflight"]["agent_id"].as_str(), Some("not-top"));
        assert_eq!(text.matches("agent_id = \"gh-1.bot\"").count(), 1);
        // An access request that waits: no agent_id line (#497).
        let waits = AgentConfig {
            agent_id: None,
            ..config
        };
        assert!(!config_text(None, &waits).contains("agent_id"));
    }

    #[test]
    fn a_new_wrap_table_has_direct_from_and_only_the_given_keys() {
        let base = "worker_url = \"https://b.test\"\nchannel = \"o/r\"\n";
        let want = WrapWant::default();
        let text = with_wrap(base, &want).unwrap().unwrap();
        assert!(text.ends_with("\n[wrap]\ndirect_from = []\n"), "{text}");
        assert!(!text.contains("nudge") && !text.contains("quiet_limit"));
        // The same values again: no change.
        assert_eq!(with_wrap(&text, &want).unwrap(), None);
        let want = WrapWant {
            direct_from: ids(&["boss", "web-console-ann"]),
            quiet_limit: Some(30),
        };
        let text = with_wrap(base, &want).unwrap().unwrap();
        assert!(text.contains("direct_from = [\"boss\", \"web-console-ann\"]\nquiet_limit = 30\n"));
        assert_eq!(with_wrap(&text, &want).unwrap(), None);
    }

    #[test]
    fn a_changed_key_is_set_and_the_other_keys_and_profiles_stay() {
        let old = "worker_url = \"u\"\n\n[wrap]\ndirect_from = [\"a\"]\nnudge = false\n\n[wrap.tool.codex]\nprompt = \"›\"\n";
        let want = WrapWant {
            direct_from: ids(&["b"]),
            quiet_limit: None,
        };
        let text = with_wrap(old, &want).unwrap().unwrap();
        let table: toml::Table = toml::from_str(&text).unwrap();
        assert_eq!(table["wrap"]["direct_from"][0].as_str(), Some("b"));
        assert_eq!(table["wrap"]["nudge"].as_bool(), Some(false));
        assert_eq!(table["wrap"]["tool"]["codex"]["prompt"].as_str(), Some("›"));
        // No flag: the values of the file stay.
        assert_eq!(with_wrap(old, &WrapWant::default()).unwrap(), None);
    }

    #[test]
    fn a_table_that_coor_cannot_edit_is_an_error() {
        let want = WrapWant {
            direct_from: ids(&["b"]),
            quiet_limit: None,
        };
        for old in [
            "wrap = { direct_from = [\"a\"] }\n",
            "[wrap]\ndirect_from = [\n\"a\"]\n",
            "not toml [",
        ] {
            assert!(with_wrap(old, &want).is_err(), "{old}");
        }
    }
}
