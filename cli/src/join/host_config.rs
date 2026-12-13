//! `coor join --host-label` (NeoTech/agent-swarm#496): set `label` of the `[host]` table in config.toml line by line; TOML v1.0 tables, the label rule of docs/protocol.md (section 29).

use std::path::Path;

use crate::error::CoorError;
use crate::install::secret_file::replace_private;
use crate::settings::CONFIG_FILE;

fn cannot() -> CoorError {
    CoorError::Config(format!(
        "cannot set [host] label in {CONFIG_FILE}: write the table as [host] with one key on each line, or edit the file"
    ))
}

/// The config text with `label` in its `[host]` table, or `None` when the
/// text has this label already. The other lines stay as they are.
pub(crate) fn with_label(old: &str, label: &str) -> Result<Option<String>, CoorError> {
    let table: toml::Table = toml::from_str(old).map_err(|_| {
        CoorError::Config(format!("{CONFIG_FILE} is not valid TOML; edit the file"))
    })?;
    let quoted = serde_json::json!(label).to_string();
    let host = table.get("host");
    if host
        .and_then(|h| h.get("label"))
        .and_then(toml::Value::as_str)
        == Some(label)
    {
        return Ok(None);
    }
    let mut text = String::new();
    if host.is_none() {
        text.push_str(old);
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!("\n[host]\nlabel = {quoted}\n"));
    } else {
        let all: Vec<&str> = old.lines().collect();
        let start = all
            .iter()
            .position(|line| line.trim() == "[host]")
            .ok_or_else(cannot)?;
        for (index, line) in all.iter().enumerate() {
            let in_table = index > start
                && all[start + 1..=index]
                    .iter()
                    .all(|l| !l.trim_start().starts_with('['));
            let is_label = line
                .split_once('=')
                .is_some_and(|(key, _)| key.trim() == "label");
            if !(in_table && is_label) {
                text.push_str(line);
                text.push('\n');
            }
            if index == start {
                text.push_str(&format!("label = {quoted}\n"));
            }
        }
    }
    let new: toml::Table = toml::from_str(&text).map_err(|_| cannot())?;
    if new
        .get("host")
        .and_then(|h| h.get("label"))
        .and_then(toml::Value::as_str)
        != Some(label)
    {
        return Err(cannot());
    }
    Ok(Some(text))
}

/// Set `[host] label` in the config.toml of `home`, which `coor join` wrote.
/// The answer says what changed.
pub(crate) fn set_label(home: &Path, label: &str) -> Result<String, CoorError> {
    if !crate::host::is_label(label) {
        return Err(CoorError::Usage(
            "the host label must be 1 to 32 of a-z, 0-9 and - (not a host name)".into(),
        ));
    }
    let old = super::config::read(home)?
        .ok_or_else(|| CoorError::Config(format!("no {CONFIG_FILE} in {}", home.display())))?;
    match with_label(&old, label)? {
        None => Ok(format!("host label: {label} is set already")),
        Some(text) => {
            replace_private(&home.join(CONFIG_FILE), &text)?;
            crate::host::load_config(home)?;
            Ok(format!(
                "host label: set {label} in [host] of {CONFIG_FILE}"
            ))
        }
    }
}

/// Check before the sign-in that `set_label` can write `label` into the
/// config.toml of `home`. No file: join writes a new one. `--force`: join
/// replaces the file, so its `[host]` table does not count.
pub(crate) fn can_set(home: &Path, label: &str, force: bool) -> Result<(), CoorError> {
    if let (Some(old), false) = (super::config::read(home)?, force) {
        with_label(&old, label)
            .map_err(|err| CoorError::Config(format!("--host-label: {err}; nothing changed")))?;
    }
    Ok(())
}

/// The line of `--host-label` after the join. A failure here is a line, not
/// an exit code: the join is done.
pub(crate) fn label_line(home: &Path, label: &str) -> String {
    set_label(home, label).unwrap_or_else(|err| format!("host label: not set: {err}"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_new_table_is_added_and_the_other_lines_stay() {
        let old = "worker_url = \"https://b.example\"\nchannel = \"o/r\"\nagent_id = \"gh-1\"";
        let text = with_label(old, "lab-1").unwrap().unwrap();
        assert!(text.starts_with(old));
        assert!(text.ends_with("\n[host]\nlabel = \"lab-1\"\n"), "{text}");
        assert_eq!(with_label(&text, "lab-1").unwrap(), None);
    }

    #[test]
    fn a_label_in_a_table_is_replaced_and_the_other_keys_stay() {
        let old = "agent_id = \"gh-1\"\n[host]\nbuild_limit = 2\nlabel = \"old\"\n[preflight]\nlabel_x = 1\n";
        let text = with_label(old, "new-1").unwrap().unwrap();
        assert_eq!(
            text,
            "agent_id = \"gh-1\"\n[host]\nlabel = \"new-1\"\nbuild_limit = 2\n[preflight]\nlabel_x = 1\n"
        );
    }

    #[test]
    fn a_table_that_coor_cannot_edit_is_an_error() {
        for old in [
            "host = { label = \"a\" }\n",
            "host.label = \"a\"\n",
            "[host\n",
        ] {
            assert!(with_label(old, "b").is_err(), "{old}");
        }
    }

    #[test]
    fn a_bad_label_is_refused_before_a_read() {
        let home = std::path::Path::new("/nonexistent-coor-496");
        for bad in ["Host.Example", "", "-a", &"a".repeat(33)] {
            assert_eq!(set_label(home, bad).unwrap_err().exit_code(), 2, "{bad}");
        }
    }
}
