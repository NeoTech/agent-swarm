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
        // A different agent_id is no conflict: join writes the id of the new
        // token, because the broker uses that id (#243).
        if value.get("worker_url").and_then(toml::Value::as_str) != Some(worker)
            || value.get("channel").and_then(toml::Value::as_str) != Some(channel)
            // A file without agent_id fails before sign-in.
            || old_agent(Some(old)).is_none()
        {
            return Err(conflict());
        }
    }
    Ok(())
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
    if previous.is_some() && !force && old_agent(previous).as_deref() == Some(agent) {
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
