//! The pace settings of one agent (NeoTech/agent-swarm#531): `--pace-margin` and `--pace-action` of `coor agent init` and `coor agent new`, written to `[preflight.usage.<tool>]` of its config.toml; keys of docs/protocol.md (section 25), TOML syntax of toml.io v1.0.0.

use std::path::Path;

use crate::error::CoorError;
use crate::preflight_tool::{PaceAction, Tool, UsageTable};
use crate::settings::CONFIG_FILE;

use super::config_file;
use super::init::Report;

const MARGIN: &str = "pace_margin";
const ACTION: &str = "pace_action";

/// The pace flags. `None`: keep the value of the file.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PaceWant {
    pub margin: Option<f64>,
    pub action: Option<PaceAction>,
}

/// The value of `--pace-margin`: percent points, 0 to 100.
pub(super) fn margin(text: &str) -> Result<f64, CoorError> {
    text.parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && (0.0..=100.0).contains(n))
        // `-0` passes the range: write it as 0.
        .map(f64::abs)
        .ok_or_else(|| CoorError::Usage("--pace-margin must be a number from 0 to 100".into()))
}

/// The value of `--pace-action`.
pub(super) fn action(text: &str) -> Result<PaceAction, CoorError> {
    match text {
        "review-only" => Ok(PaceAction::ReviewOnly),
        "wait" => Ok(PaceAction::Wait),
        _ => Err(CoorError::Usage(
            "--pace-action must be review-only or wait".into(),
        )),
    }
}

fn action_word(action: PaceAction) -> &'static str {
    match action {
        PaceAction::ReviewOnly => "review-only",
        PaceAction::Wait => "wait",
    }
}

fn bad_toml() -> CoorError {
    CoorError::Config(format!("{CONFIG_FILE} is not valid TOML; edit the file"))
}

fn cannot(tool: Tool) -> CoorError {
    CoorError::Config(format!(
        "cannot set [preflight.usage.{0}] in {CONFIG_FILE}: write the table as [preflight.usage.{0}] with one key on each line, or edit the file",
        tool.name()
    ))
}

/// The `[preflight.usage.<tool>]` table of the parsed file.
fn usage_of(table: &toml::Table, tool: Tool) -> Option<&toml::Value> {
    table.get("preflight")?.get("usage")?.get(tool.name())
}

fn number(value: &toml::Value) -> Option<f64> {
    value
        .as_float()
        .or_else(|| value.as_integer().map(|n| n as f64))
}

/// The config text with the pace keys of `want` for `tool`, or `None` when the
/// text has them already. Each other line stays.
pub(super) fn with_pace(
    old: &str,
    tool: Tool,
    want: &PaceWant,
) -> Result<Option<String>, CoorError> {
    let before: toml::Table = toml::from_str(old).map_err(|_| bad_toml())?;
    let found = usage_of(&before, tool);
    let has = |key: &str| found.and_then(|t| t.get(key));
    let margin = want
        .margin
        .filter(|m| has(MARGIN).and_then(number) != Some(*m));
    let action = want
        .action
        .map(action_word)
        .filter(|word| has(ACTION).and_then(toml::Value::as_str) != Some(word));
    if margin.is_none() && action.is_none() {
        return Ok(None);
    }
    if want.margin.is_none() && has(MARGIN).is_none() {
        return Err(CoorError::Usage(
            "--pace-action needs --pace-margin: this agent has no pace_margin yet".into(),
        ));
    }
    let mut keys = String::new();
    if let Some(margin) = margin {
        keys.push_str(&format!("{MARGIN} = {margin}\n"));
    }
    if let Some(word) = action {
        keys.push_str(&format!("{ACTION} = \"{word}\"\n"));
    }
    let header = format!("[preflight.usage.{}]", tool.name());
    let mut text = String::new();
    if old.lines().any(|line| line.trim() == header) {
        let mut inside = false;
        for line in old.lines() {
            let start = line.trim();
            if start.starts_with('[') {
                inside = start == header;
            }
            let key = line.split_once('=').map(|(key, _)| key.trim());
            let replaced = (key == Some(MARGIN) && margin.is_some())
                || (key == Some(ACTION) && action.is_some());
            if !(inside && replaced) {
                text.push_str(line);
                text.push('\n');
            }
            if start == header {
                text.push_str(&keys);
            }
        }
    } else {
        text.push_str(old);
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!("\n{header}\n{keys}"));
    }
    check(&before, &text, tool, margin, action)?;
    Ok(Some(text))
}

/// The new text must be the old settings plus the wanted keys, and
/// `coor preflight` must accept it.
fn check(
    before: &toml::Table,
    text: &str,
    tool: Tool,
    margin: Option<f64>,
    action: Option<&str>,
) -> Result<(), CoorError> {
    let mut after: toml::Table = toml::from_str(text).map_err(|_| cannot(tool))?;
    let usage: UsageTable = after
        .get("preflight")
        .and_then(|p| p.get("usage"))
        .cloned()
        .ok_or_else(|| cannot(tool))?
        .try_into()
        .map_err(|err: toml::de::Error| {
            CoorError::Config(format!(
                "{CONFIG_FILE}: [preflight.usage]: {}",
                err.message()
            ))
        })?;
    usage
        .check()
        .map_err(|why| CoorError::Config(format!("{CONFIG_FILE}: [preflight.usage]: {why}")))?;
    let new = usage_of(&after, tool);
    let has = |key: &str| new.and_then(|t| t.get(key));
    if margin.is_some_and(|m| has(MARGIN).and_then(number) != Some(m))
        || action.is_some_and(|word| has(ACTION).and_then(toml::Value::as_str) != Some(word))
    {
        return Err(cannot(tool));
    }
    // Nothing else may change, for example a line of a text with more lines.
    let mut before = before.clone();
    for table in [&mut before, &mut after] {
        drop_keys(table, tool, margin.is_some(), action.is_some());
    }
    if before != after {
        return Err(cannot(tool));
    }
    Ok(())
}

/// Remove the set keys, and then each table that is empty, so that the two
/// files can be compared.
fn drop_keys(table: &mut toml::Table, tool: Tool, margin: bool, action: bool) {
    let Some(preflight) = table.get_mut("preflight").and_then(|v| v.as_table_mut()) else {
        return;
    };
    if let Some(usage) = preflight.get_mut("usage").and_then(|v| v.as_table_mut()) {
        if let Some(keys) = usage.get_mut(tool.name()).and_then(|v| v.as_table_mut()) {
            if margin {
                keys.remove(MARGIN);
            }
            if action {
                keys.remove(ACTION);
            }
            if keys.is_empty() {
                usage.remove(tool.name());
            }
        }
        if usage.is_empty() {
            preflight.remove("usage");
        }
    }
    if preflight.is_empty() {
        table.remove("preflight");
    }
}

/// Write the pace keys to the config.toml of the agent folder `home`.
pub(super) fn ensure(
    home: &Path,
    tool: Tool,
    want: &PaceWant,
    report: &mut Report,
) -> Result<(), CoorError> {
    if *want == PaceWant::default() {
        return Ok(());
    }
    let path = home.join(CONFIG_FILE);
    let old = config_file::read_text(home)?;
    // No file: only `--check` of a new folder. The text of a new file is empty.
    if let Some(text) = with_pace(old.as_deref().unwrap_or_default(), tool, want)? {
        let what = format!(
            "set the pace keys of [preflight.usage.{}] in {}",
            tool.name(),
            path.display()
        );
        if report.change(what)? {
            config_file::write_text(home, &text, old.is_some())?;
        }
    }
    Ok(())
}

/// Refuse flags that the file cannot take, before init writes anything.
pub(super) fn precheck(home: &Path, tool: Tool, want: &PaceWant) -> Result<(), CoorError> {
    if *want == PaceWant::default() {
        return Ok(());
    }
    let old = config_file::read_text(home)?.unwrap_or_default();
    with_pace(&old, tool, want).map(|_| ())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn want(margin: Option<f64>, action: Option<PaceAction>) -> PaceWant {
        PaceWant { margin, action }
    }

    #[test]
    fn the_flags_are_checked() {
        for (text, value) in [("10", 10.0), ("0", 0.0), ("2.5", 2.5), ("100", 100.0)] {
            assert_eq!(margin(text).unwrap(), value);
        }
        for bad in ["", "-1", "101", "nan", "inf", "ten", "10%"] {
            assert!(margin(bad).is_err(), "{bad}");
        }
        assert_eq!(action("wait").unwrap(), PaceAction::Wait);
        assert_eq!(action("review-only").unwrap(), PaceAction::ReviewOnly);
        assert!(action("stop").is_err());
    }

    #[test]
    fn a_new_table_is_added_and_the_same_flags_change_nothing() {
        let base = "worker_url = \"u\"\nchannel = \"o/r\"\n";
        let flags = want(Some(10.0), Some(PaceAction::Wait));
        let text = with_pace(base, Tool::Claude, &flags).unwrap().unwrap();
        assert_eq!(
            text,
            format!("{base}\n[preflight.usage.claude]\npace_margin = 10\npace_action = \"wait\"\n")
        );
        assert_eq!(with_pace(&text, Tool::Claude, &flags).unwrap(), None);
        assert_eq!(
            with_pace(&text, Tool::Claude, &PaceWant::default()).unwrap(),
            None
        );
        // Only the action: the margin of the file stays.
        let action = want(None, Some(PaceAction::ReviewOnly));
        let text = with_pace(&text, Tool::Claude, &action).unwrap().unwrap();
        assert!(text.contains("pace_margin = 10\n"), "{text}");
        assert!(text.contains("pace_action = \"review-only\"\n"), "{text}");
        assert_eq!(text.matches(ACTION).count(), 1);
    }

    #[test]
    fn other_keys_comments_and_tools_stay() {
        let old = "channel = \"o/r\"\n\n# my limits\n[preflight]\nmin_free_gb = 5\n\n[preflight.usage.claude]\nwait_percent = 90 # hard\npace_margin = 5\n\n[preflight.usage.codex]\npace_margin = 7\n\n[wrap]\nnudge = false\n";
        let text = with_pace(old, Tool::Claude, &want(Some(12.5), None))
            .unwrap()
            .unwrap();
        assert_eq!(
            text,
            old.replace(
                "[preflight.usage.claude]\nwait_percent = 90 # hard\npace_margin = 5\n",
                "[preflight.usage.claude]\npace_margin = 12.5\nwait_percent = 90 # hard\n"
            )
        );
    }

    #[test]
    fn what_coor_cannot_set_is_an_error() {
        let margin = want(Some(10.0), None);
        for old in [
            "not toml [",
            "preflight = { min_free_gb = 5 }\n",
            "[preflight]\nusage = { claude = { pace_margin = 5 } }\n",
            "[preflight.usage]\nclaude = { pace_margin = 5 }\n",
            // The line with the key is a part of a text.
            "[preflight.usage.claude]\nskip = \"\"\"\npace_margin = 3\n\"\"\"\n",
            // A profile that preflight refuses.
            "[preflight.usage.claude]\nwait_percent = 200\n",
        ] {
            assert!(with_pace(old, Tool::Claude, &margin).is_err(), "{old}");
        }
        // An action with no margin turns no check on.
        let action = want(None, Some(PaceAction::Wait));
        let err = with_pace("", Tool::Claude, &action).unwrap_err();
        assert!(err.to_string().contains("needs --pace-margin"), "{err}");
    }
}
