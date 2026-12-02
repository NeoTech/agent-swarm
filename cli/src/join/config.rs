//! Join settings persistence from issue #75; TOML fields follow docs/requirements.md and atomic files follow std::fs.

use std::path::Path;

use crate::error::CoorError;
use crate::install::secret_file::{replace_private, write_new_private};
use crate::settings::CONFIG_FILE;

fn conflict() -> CoorError {
    CoorError::Config("config.toml differs; use --force to replace it".into())
}

pub(super) fn read(home: &Path) -> Result<Option<String>, CoorError> {
    let path = home.join(CONFIG_FILE);
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if !meta.is_file() || meta.file_type().is_symlink() => {
            return Err(CoorError::Config(
                "config.toml must be a regular file, with no symbolic link".into(),
            ));
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(CoorError::Config("cannot inspect config.toml".into())),
        _ => {}
    }
    std::fs::read_to_string(path)
        .map(Some)
        .map_err(|_| CoorError::Config("cannot read config.toml".into()))
}

pub(super) fn check(
    old: Option<&str>,
    worker: &str,
    channel: &str,
    force: bool,
) -> Result<(), CoorError> {
    if force {
        return Ok(());
    }
    if let Some(old) = old {
        let value: toml::Value = toml::from_str(old).map_err(|_| conflict())?;
        // The agent_id is compared after sign-in, in save: only then is the
        // id of the new token known (#243).
        if value.get("worker_url").and_then(toml::Value::as_str) != Some(worker)
            || value.get("channel").and_then(toml::Value::as_str) != Some(channel)
            // A file without agent_id, or with an empty one, fails before sign-in.
            || old_agent(Some(old)).is_none_or(|agent| agent.is_empty())
        {
            return Err(conflict());
        }
    }
    Ok(())
}

/// True when the token id `new` can replace the agent_id `old` without
/// --force: the same id, or a short alias that the broker never issued (no
/// `gh-` prefix) whose token id is `gh-<n>.<old>` (#243). Each other
/// difference is a conflict: another agent can own the settings folder.
pub(super) fn same_agent(old: &str, new: &str) -> bool {
    if old == new {
        return true;
    }
    if old.starts_with("gh-") {
        return false;
    }
    new.strip_prefix("gh-")
        .and_then(|rest| rest.split_once('.'))
        .is_some_and(|(number, alias)| {
            !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) && alias == old
        })
}

/// The GitHub account number of an issued id `gh-<n>` or `gh-<n>.<alias>`.
fn account(id: &str) -> Option<&str> {
    let rest = id.strip_prefix("gh-")?;
    let number = rest.split_once('.').map_or(rest, |(number, _)| number);
    (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())).then_some(number)
}

/// True when the new token id and the id of the stored channel token have the
/// same GitHub account. An unknown stored id is never the same account: a
/// different account must not take over a short alias without --force (#243).
pub(super) fn same_account(new: &str, stored: Option<&str>) -> bool {
    match (account(new), stored.and_then(account)) {
        (Some(new), Some(stored)) => new == stored,
        _ => false,
    }
}

/// The refusal for an agent_id that the new token cannot take over.
pub(super) fn agent_conflict(old: &str, new: &str) -> CoorError {
    CoorError::Config(format!(
        "config.toml has agent_id {old}, but the new token is for {new}; use --force to replace it"
    ))
}

/// The agent_id of a config text, if it has one.
pub(super) fn old_agent(old: Option<&str>) -> Option<String> {
    let value: toml::Value = toml::from_str(old?).ok()?;
    value.get("agent_id")?.as_str().map(str::to_owned)
}

pub(super) fn save(
    home: &Path,
    previous: Option<&str>,
    worker: &str,
    channel: &str,
    agent: &str,
    force: bool,
) -> Result<(), CoorError> {
    // Recheck after OAuth. A competing writer must not be silently replaced.
    if read(home)?.as_deref() != previous {
        return Err(CoorError::Config(
            "config.toml changed during sign-in; run join again".into(),
        ));
    }
    check(previous, worker, channel, force)?;
    if previous.is_some() && !force {
        // check() makes sure that a previous file has an agent_id.
        let old = old_agent(previous).unwrap_or_default();
        if !same_agent(&old, agent) {
            return Err(agent_conflict(&old, agent));
        }
        if old == agent {
            return Ok(());
        }
    }
    let quote = |text: &str| serde_json::json!(text).to_string();
    let text = format!(
        "worker_url = {}\nchannel = {}\nagent_id = {}\n",
        quote(worker),
        quote(channel),
        quote(agent)
    );
    let path = home.join(CONFIG_FILE);
    if previous.is_some() {
        replace_private(&path, &text)
    } else {
        write_new_private(&path, &text)
    }
}
