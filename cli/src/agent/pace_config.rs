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

/// True when `line` is the table header `header`, with or without a comment.
fn is_header(line: &str, header: &str) -> bool {
    line.trim().strip_prefix(header).is_some_and(|rest| {
        let rest = rest.trim_start();
        rest.is_empty() || rest.starts_with('#')
    })
}

/// The comment at the end of a key line, from its `#`; a `#` in a quoted
/// text is not a comment.
fn comment_of(line: &str) -> Option<&str> {
    let mut quote = None;
    let mut escaped = false;
    for (at, c) in line.char_indices() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '#' => return Some(&line[at..]),
            None => {}
        }
    }
    None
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
    // Before the unchanged-value return: an action that is in the file
    // already still turns no check on without a margin.
    if want.action.is_some() && want.margin.is_none() && has(MARGIN).is_none() {
        return Err(CoorError::Usage(
            "--pace-action needs --pace-margin: this agent has no pace_margin yet".into(),
        ));
    }
    if margin.is_none() && action.is_none() {
        // The flags match the file: the file must still pass `coor preflight`
        // (a `pace_margin = 101` is not "no change").
        if before
            .get("preflight")
            .and_then(|p| p.get("usage"))
            .is_some()
        {
            check_usage(&before, tool)?;
        }
        return Ok(None);
    }
    let margin_line = margin.map(|m| format!("{MARGIN} = {m}"));
    let action_line = action.map(|word| format!("{ACTION} = \"{word}\""));
    let header = format!("[preflight.usage.{}]", tool.name());
    let mut text = String::new();
    if old.lines().any(|line| is_header(line, &header)) {
        // A key that the table has is replaced on its line; a new key goes
        // below the header.
        let mut keys = String::new();
        for (key, line) in [(MARGIN, &margin_line), (ACTION, &action_line)] {
            if let Some(line) = line.as_ref().filter(|_| has(key).is_none()) {
                keys.push_str(line);
                keys.push('\n');
            }
        }
        let mut inside = false;
        for line in old.lines() {
            let start = line.trim();
            if start.starts_with('[') {
                inside = is_header(line, &header);
            }
            let key = line.split_once('=').map(|(key, _)| key.trim());
            let new = match key {
                Some(MARGIN) => margin_line.as_ref(),
                Some(ACTION) => action_line.as_ref(),
                _ => None,
            };
            match new.filter(|_| inside) {
                Some(new) => {
                    let indent = &line[..line.len() - line.trim_start().len()];
                    text.push_str(indent);
                    text.push_str(new);
                    if let Some(comment) = comment_of(line) {
                        text.push(' ');
                        text.push_str(comment);
                    }
                }
                None => text.push_str(line),
            }
            text.push('\n');
            if start.starts_with('[') && inside {
                text.push_str(&keys);
            }
        }
    } else {
        let mut keys = String::new();
        for line in [&margin_line, &action_line].into_iter().flatten() {
            keys.push_str(line);
            keys.push('\n');
        }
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
    check_usage(&after, tool)?;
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

/// `coor preflight` must accept the `[preflight.usage]` table of `table`.
fn check_usage(table: &toml::Table, tool: Tool) -> Result<(), CoorError> {
    let usage: UsageTable = table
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
        .map_err(|why| CoorError::Config(format!("{CONFIG_FILE}: [preflight.usage]: {why}")))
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
#[path = "pace_config_tests.rs"]
mod tests;
