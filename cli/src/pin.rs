//! The version pin of one agent (NeoTech/agent-swarm#532): `pinned_version` in config.toml is the newest release that `coor self-update` and the UPDATE order install; SemVer 2.0.0 precedence from crate::install::version.

use std::path::Path;

use crate::error::CoorError;
use crate::install::version;
use crate::release::check_tag;
use crate::settings;
use crate::update_order::Plan;

/// The key in config.toml.
pub const KEY: &str = "pinned_version";
/// The request header of the stream that names the pin. Display only: an
/// older broker ignores it.
pub const HEADER: &str = "X-Coor-Pinned-Version";

/// Read the pin as a release tag (`vX.Y.Z`). No file or no key: no pin. A
/// bad value or a misplaced key is an error, so that a pin is never ignored
/// in silence.
pub fn read(home: &Path) -> Result<Option<String>, CoorError> {
    let path = home.join(settings::CONFIG_FILE);
    let bad = |why: String| CoorError::Config(format!("{}: {why}", path.display()));
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            // A broken link is not a missing file: its target can hold a pin.
            return match [home, &path].into_iter().find(|link| broken_link(link)) {
                Some(link) => Err(bad(format!("{} is a broken link", link.display()))),
                None => Ok(None),
            };
        }
        Err(err) => return Err(bad(format!("cannot read it: {err}"))),
    };
    let file: toml::Table =
        toml::from_str(&text).map_err(|err| bad(format!("not valid: {}", err.message())))?;
    // A line below a `[table]` line is part of that table (as with `remote_update`, #287),
    // at each depth: `[a.b.c]` and `[[a]]` too.
    if let Some(table) = file.iter().find_map(|(name, value)| nested(name, value)) {
        return Err(bad(format!(
            "{KEY} is in the [{table}] table; move it above the first [table] line"
        )));
    }
    let Some(value) = file.get(KEY) else {
        return Ok(None);
    };
    let tag = value
        .as_str()
        .map(|text| format!("v{}", text.strip_prefix('v').unwrap_or(text)))
        .filter(|tag| check_tag(tag).is_ok())
        .ok_or_else(|| bad(format!("{KEY} must be a release, for example \"0.1.18\"")))?;
    Ok(Some(tag))
}

/// True for a symbolic link whose target does not exist.
fn broken_link(path: &Path) -> bool {
    // `link/` asks for the target, not the link: drop the trailing slash.
    let path: std::path::PathBuf = path.components().collect();
    path.symlink_metadata().is_ok() && matches!(path.try_exists(), Ok(false))
}

/// The dotted name of the first table at or below `value` that has [`KEY`].
fn nested(name: &str, value: &toml::Value) -> Option<String> {
    match value {
        toml::Value::Table(table) if table.contains_key(KEY) => Some(name.to_string()),
        toml::Value::Table(table) => table
            .iter()
            .find_map(|(key, value)| nested(&format!("{name}.{key}"), value)),
        toml::Value::Array(items) => items.iter().find_map(|item| nested(name, item)),
        _ => None,
    }
}

/// The pin of the default settings folder, for `coor self-update`. No home
/// folder at all means no pin.
pub fn of_env(env: &dyn Fn(&str) -> Option<String>) -> Result<Option<String>, CoorError> {
    match settings::home_dir(&settings::Overrides::default(), env) {
        Ok(home) => read(&home),
        Err(_) if env(settings::ENV_HOME).is_none_or(|dir| dir.is_empty()) => Ok(None),
        Err(err) => Err(err),
    }
}

/// The value of [`HEADER`]: the version with no `v`. A pin that cannot be
/// read sends no header: the commands that use the pin report the error.
pub fn header(home: &Path) -> Option<String> {
    read(home).ok().flatten().map(|tag| tag[1..].to_string())
}

/// True when the release tag `a` is newer than the release tag `b`.
fn newer(a: &str, b: &str) -> bool {
    version::is_newer(a.trim_start_matches('v'), b.trim_start_matches('v')) == Some(true)
}

/// Apply the pin to the plan of an UPDATE order: only a plan with a broker
/// release above the pin changes. The text goes after the tag in the answer.
///
/// Below the pin: install the pin. At the pin: no change, answered `done`,
/// so that a retry of an order that installed the pin gives the same answer.
/// Above the pin (one executable that agents with other pins share): refuse,
/// and name the version of this executable, also when the broker runs the same
/// release (`Plan::Current`, #549).
pub fn limit(current: &str, plan: Plan, pin: Option<&str>) -> (Plan, String) {
    match (plan, pin) {
        (Plan::Install(tag) | Plan::Current(tag), Some(pin)) if newer(&tag, pin) => {
            let why = format!("; the broker runs {tag}");
            if newer(pin, current) {
                (Plan::Install(pin.into()), format!(" (pinned{why})"))
            } else if newer(&format!("v{current}"), pin) {
                let reason = format!("pinned at {pin}, but this executable runs v{current}{why}");
                (Plan::Refuse(reason), String::new())
            } else {
                (Plan::Current(pin.into()), format!(" (pinned{why})"))
            }
        }
        (plan, _) => (plan, String::new()),
    }
}

/// A warning when this executable runs a release above the pin. This occurs
/// when agents with different pins share one executable: an update of one
/// agent replaces the release of all of them.
pub fn above(current: &str, pin: Option<&str>) -> Option<String> {
    let pin = pin.filter(|pin| newer(&format!("v{current}"), pin))?;
    Some(format!(
        "this executable runs v{current}, above {KEY} {pin}. An agent that shares \
         this executable updated it; give each pinned agent its own executable"
    ))
}

/// What `coor self-update` installs with a pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// This tag, and a note when the pin changed the target.
    Install { tag: String, note: Option<String> },
    /// Nothing: the pin holds this client.
    Hold(String),
}

/// Apply the pin to the target of `coor self-update`. `asked` is true for
/// `--to`: a tag above the pin is then an error, unless `force` is set.
pub fn choose(
    current: &str,
    tag: String,
    asked: bool,
    force: bool,
    pin: Option<&str>,
) -> Result<Choice, CoorError> {
    let Some(pin) = pin.filter(|pin| newer(&tag, pin)) else {
        return Ok(Choice::Install { tag, note: None });
    };
    if asked {
        if !force {
            return Err(CoorError::Usage(format!(
                "{tag} is above {KEY} {pin} in {}; raise the pin, or use --force",
                settings::CONFIG_FILE
            )));
        }
        let note = format!("{tag} is above {KEY} {pin}; --force installs it");
        return Ok(Choice::Install {
            tag,
            note: Some(note),
        });
    }
    // With no --to, the pin is never a downgrade; --force only installs the pin again.
    if let Some(warning) = above(current, Some(pin)) {
        return Ok(Choice::Hold(format!(
            "pinned at {pin}; {tag} is not installed. Warning: {warning}"
        )));
    }
    if !force && !newer(pin, current) {
        return Ok(Choice::Hold(format!(
            "pinned at {pin}; {tag} is not installed. Raise {KEY} in {} to update",
            settings::CONFIG_FILE
        )));
    }
    Ok(Choice::Install {
        note: Some(format!("pinned at {pin}; {tag} is not installed")),
        tag: pin.to_string(),
    })
}

/// The line that `coor status` adds for an agent with a pin.
pub fn status_line(home: &Path) -> String {
    match read(home) {
        Ok(None) => String::new(),
        Ok(Some(pin)) => {
            let line = format!(
                "Version: v{}, pinned at {pin} ({KEY} in {})\n",
                crate::VERSION,
                settings::CONFIG_FILE
            );
            match above(crate::VERSION, Some(&pin)) {
                Some(warning) => format!("{line}Warning: {warning}\n"),
                None => line,
            }
        }
        Err(err) => format!("Version: v{}, bad pin: {err}\n", crate::VERSION),
    }
}

#[cfg(test)]
#[path = "pin_tests.rs"]
mod tests;
