//! The usage check of the agent's own tool with its usage note for the host
//! snapshot (#364, #358); implements the tool resolution of docs/protocol.md section 29.

use std::path::Path;

use jiff::Timestamp;
use serde_json::Value;

use crate::host::{worst_reading, UsageNote};
use crate::preflight::Outcome;
use crate::preflight_checks::Check;
use crate::preflight_tool::{resolve_given, Given, Tool, UsageTable};
use crate::preflight_usage::{run_command_env, usage_check_readings, Runner};
use crate::usage_windows::{unread_windows, windows_of};

/// The endpoint states of a local model in the host snapshot: the words of the #355 record.
pub const ENDPOINT_STATES: [&str; 2] = ["up", "down"];

/// The endpoint state word of the #355 model record of a preflight, for the host snapshot.
/// Only the fixed word leaves: the `endpoint` (`host:port`) and `endpoint_reason` stay out.
pub fn endpoint_state(model: Option<&Value>) -> Option<&'static str> {
    let state = model?.get("endpoint_state")?.as_str()?;
    ENDPOINT_STATES.into_iter().find(|word| *word == state)
}

/// The usage check of the resolved tool and its usage note: the note is
/// `None` when the tool is unclear. When the tool is known, the note is `Some`;
/// `used` is `None` if the tool is not checked or its usage command failed.
/// The tool comes from `--tool` or the agent.env `TOOL` ([`Given`]), else from
/// the environment markers, the same as the check (#358).
pub fn tool_usage_note(
    table: &UsageTable,
    given: Option<Given>,
    model: Option<&str>,
    env: &dyn Fn(&str) -> Option<String>,
) -> (Option<Check>, Option<UsageNote>) {
    // The login folder of each tool comes from `env`, so that the command
    // reads the login that the caller chose (#378).
    let set_env: Vec<(String, String)> = Tool::ALL
        .iter()
        .filter_map(|tool| tool.config_folder().0)
        .filter_map(|name| Some((name.to_string(), env(name).filter(|v| !v.is_empty())?)))
        .collect();
    let run = |argv: &[String], limit: std::time::Duration| run_command_env(argv, limit, &set_env);
    tool_usage_note_with(table, given, model, env, Timestamp::now(), &run)
}

/// [`tool_usage_note`] with the clock and the usage-command runner given.
pub fn tool_usage_note_with(
    table: &UsageTable,
    given: Option<Given>,
    model: Option<&str>,
    env: &dyn Fn(&str) -> Option<String>,
    now: Timestamp,
    run: &Runner<'_>,
) -> (Option<Check>, Option<UsageNote>) {
    let tool = match resolve_given(given, table, env) {
        Ok(tool) => tool,
        Err(reason) => {
            let check = Check {
                name: "tool".into(),
                outcome: Outcome::wait(&reason, None),
                detail: reason,
                no_session_yet: false,
            };
            return (Some(check), None);
        }
    };
    let mut profile = table.profile(tool);
    let own_path = profile.path.is_some();
    if profile.format.reads_file() {
        // The file comes from `env`, the same as the login folder of a command (#378, #506).
        profile.path = crate::preflight_usage_file::resolve_path(&profile, env)
            .map(|path| path.display().to_string());
    }
    if let Some(why) = &profile.skip {
        eprintln!("preflight: usage: not checked ({why})");
        // The tool is known and its windows have no reading (`-`), not `na` (#374).
        let note = UsageNote {
            tool,
            used: None,
            reset: None,
            windows: unread_windows(tool, now),
        };
        return (None, Some(note));
    }
    let (mut check, readings) = usage_check_readings(&profile, model, now, run);
    // A `path` of the user that does not exist can be a wrong one: no first run (#579).
    let exists = |path: &String| Path::new(path).exists();
    if own_path && !profile.path.as_ref().is_some_and(exists) {
        check.no_session_yet = false;
    }
    // A failed command gives no reading, but the tool is known: each window shows `-` (#374).
    let note = UsageNote {
        tool,
        used: worst_reading(&readings).map(|worst| worst.used),
        reset: worst_reading(&readings).and_then(|worst| worst.reset),
        windows: windows_of(tool, &readings, now),
    };
    (Some(check), Some(note))
}
