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
    agent: Option<&str>,
    force: bool,
) -> Result<(), CoorError> {
    if force {
        return Ok(());
    }
    if let Some(old) = old {
        let value: toml::Value = toml::from_str(old).map_err(|_| conflict())?;
        if value.get("worker_url").and_then(toml::Value::as_str) != Some(worker)
            || value.get("channel").and_then(toml::Value::as_str) != Some(channel)
            || value
                .get("agent_id")
                .and_then(toml::Value::as_str)
                // No agent yet: a file without agent_id fails before sign-in.
                .is_none_or(|old| agent.is_some_and(|agent| old != agent))
        {
            return Err(conflict());
        }
    }
    Ok(())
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
    check(previous, worker, channel, Some(agent), force)?;
    if previous.is_some() && !force {
        return Ok(());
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
