//! The usage check of the agent's own tool with its usage note for the host
//! snapshot (#364, #358); implements the tool resolution of docs/protocol.md section 29.

use jiff::Timestamp;
use serde_json::Value;

use crate::host::{worst_reading, UsageNote};
use crate::preflight::Outcome;
use crate::preflight_checks::Check;
use crate::preflight_tool::{resolve_given, Given, UsageTable};
use crate::preflight_usage::{run_command, usage_check_readings, Runner};

/// The endpoint states of a local model in the host snapshot: the words of the #355 record.
pub const ENDPOINT_STATES: [&str; 2] = ["up", "down"];

/// The endpoint state word of the #355 model record of a preflight, for the host snapshot.
/// Only the fixed word leaves: the `endpoint` (`host:port`) and `endpoint_reason` stay out.
pub fn endpoint_state(model: Option<&Value>) -> Option<&'static str> {
    let state = model?.get("endpoint_state")?.as_str()?;
    ENDPOINT_STATES.into_iter().find(|word| *word == state)
}

/// The usage check of the resolved tool and its usage note: the note is
/// `None` when the tool is unclear, not checked, or its usage command failed.
/// The tool comes from `--tool` or the agent.env `TOOL` ([`Given`]), else from
/// the environment markers, the same as the check (#358).
pub fn tool_usage_note(
    table: &UsageTable,
    given: Option<Given>,
    model: Option<&str>,
    env: &dyn Fn(&str) -> Option<String>,
) -> (Option<Check>, Option<UsageNote>) {
    tool_usage_note_with(table, given, model, env, Timestamp::now(), &run_command)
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
            };
            return (Some(check), None);
        }
    };
    let profile = table.profile(tool);
    if let Some(why) = &profile.skip {
        eprintln!("preflight: usage: not checked ({why})");
        return (None, None);
    }
    let (check, readings) = usage_check_readings(&profile, model, now, run);
    let note = worst_reading(&readings).map(|worst| UsageNote {
        tool,
        used: worst.used,
        reset: worst.reset,
    });
    (Some(check), note)
}
