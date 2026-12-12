//! `coor login` writes the agent id of its new token into config.toml (NeoTech/agent-swarm#424); TOML v1.0 root keys, atomic files as in join.

use std::path::Path;

use crate::error::CoorError;
use crate::install::secret_file::{replace_private, write_new_private};
use crate::settings::CONFIG_FILE;

/// What `record` did with config.toml.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Recorded {
    /// The file got the keys in the list (`agent_id`, and `worker_url` and
    /// `channel` when it had none).
    Written(Vec<&'static str>),
    /// The file already had this agent_id.
    Unchanged,
    /// The file has a different agent_id. It stays: another agent can own the
    /// settings folder. The caller warns.
    Kept(String),
}

/// Add `agent_id = "<agent>"` to config.toml in `home`. A file without
/// `worker_url` or `channel` also gets the values of this login, so that an
/// empty `--home` becomes a complete settings folder. Each other line of the
/// file stays as it is: the new keys go before the first line, which is the
/// root table in TOML.
pub(crate) fn record(
    home: &Path,
    worker: Option<&str>,
    channel: &str,
    agent: &str,
) -> Result<Recorded, CoorError> {
    let previous = crate::join::config::read(home)?;
    let text = previous.as_deref().unwrap_or_default();
    // A byte order mark (an editor on Windows) must stay first: drop it, as the new keys go first.
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let table: toml::Table = toml::from_str(text)
        .map_err(|_| CoorError::Config("config.toml is not valid TOML".into()))?;
    match table.get("agent_id") {
        Some(toml::Value::String(old)) if old == agent => return Ok(Recorded::Unchanged),
        Some(toml::Value::String(old)) => return Ok(Recorded::Kept(old.clone())),
        Some(_) => {
            return Err(CoorError::Config(
                "agent_id in config.toml is not text".into(),
            ))
        }
        None => {}
    }
    let quote = |value: &str| serde_json::json!(value).to_string();
    let mut keys = Vec::new();
    let mut head = String::new();
    if let Some(worker) = worker.filter(|_| !table.contains_key("worker_url")) {
        keys.push("worker_url");
        head.push_str(&format!("worker_url = {}\n", quote(worker)));
    }
    if !table.contains_key("channel") {
        keys.push("channel");
        head.push_str(&format!("channel = {}\n", quote(channel)));
    }
    keys.push("agent_id");
    head.push_str(&format!("agent_id = {}\n", quote(agent)));
    let new = format!("{head}{text}");
    // A check of the result: the file must stay valid, with the new id.
    let written: toml::Table = toml::from_str(&new)
        .map_err(|_| CoorError::Config("cannot add agent_id to config.toml".into()))?;
    if written.get("agent_id").and_then(toml::Value::as_str) != Some(agent) {
        return Err(CoorError::Config(
            "cannot add agent_id to config.toml".into(),
        ));
    }
    // Recheck before the write: a competing writer must not be silently replaced.
    if crate::join::config::read(home)? != previous {
        return Err(CoorError::Config(
            "config.toml changed during login; run coor login again".into(),
        ));
    }
    let path = home.join(CONFIG_FILE);
    if previous.is_some() {
        replace_private(&path, &new)?;
    } else {
        write_new_private(&path, &new)?;
    }
    Ok(Recorded::Written(keys))
}

/// The text of `coor login` for one result of `record`: a line for the
/// output, and a line for stderr. An error of `record` does not undo the
/// login (the credential is stored), so it is a stderr line too.
pub(crate) fn report(
    home: &Path,
    agent: &str,
    result: Result<Recorded, CoorError>,
) -> (String, Option<String>) {
    let path = home.join(CONFIG_FILE);
    match result {
        Ok(Recorded::Written(keys)) => (
            format!("Wrote {} to {}.\n", keys.join(", "), path.display()),
            None,
        ),
        Ok(Recorded::Unchanged) => (String::new(), None),
        Ok(Recorded::Kept(old)) => (
            String::new(),
            Some(format!(
                "coor login: config.toml has agent_id {old}, but the new token is for {agent}; agent_id stays {old}. The broker uses {agent}: set agent_id = \"{agent}\" in {} if this folder is for {agent}",
                path.display()
            )),
        ),
        Err(err) => (
            String::new(),
            Some(format!(
                "coor login: cannot write agent_id to config.toml: {err}; set agent_id = \"{agent}\" in {} by hand",
                path.display()
            )),
        ),
    }
}

/// The stderr line when config.toml has a different `worker_url` than the
/// broker of this login: the file keeps it (another broker can own the
/// folder), but each command without `--worker-url` uses the file value.
pub(crate) fn other_worker(home: &Path, worker: Option<&str>) -> Option<String> {
    let worker = worker?;
    let text = crate::join::config::read(home).ok()??;
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    let table: toml::Table = toml::from_str(text).ok()?;
    let file = table.get("worker_url")?.as_str()?;
    (file != worker).then(|| format!(
        "coor login: config.toml has worker_url {file}, but this login used {worker}; commands without --worker-url use {file}. Set worker_url = \"{worker}\" in {} if this folder is for that broker",
        home.join(CONFIG_FILE).display()
    ))
}

#[cfg(test)]
#[path = "login_config_tests.rs"]
mod tests;
