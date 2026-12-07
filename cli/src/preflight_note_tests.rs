//! Tests of the usage note of NeoTech/agent-swarm#364 after the merge with #358: the note names
//! the tool that preflight resolved, and the snapshot sends each usage time in one canonical form.

use std::time::Duration;

use jiff::Timestamp;

use crate::host::{snapshot, Inputs, UsageRecord};
use crate::preflight::Outcome;
use crate::preflight_note::tool_usage_note_with;
use crate::preflight_tool::{Given, Tool, UsageTable};

fn table() -> UsageTable {
    toml::from_str(
        "[grok]\nskip = \"\"\ncommand = [\"grok-usage\"]\nformat = \"used-lines\"\n\
         limits = [\"Current week (all models)\"]\nrequired = [\"Current week (all models)\"]\n",
    )
    .unwrap()
}

fn report(_: &[String], _: Duration) -> Result<String, String> {
    Ok("Current week (all models): 61% used\n".into())
}

#[test]
fn the_usage_note_names_the_tool_of_the_agent_env() {
    let now: Timestamp = "2026-12-06T20:00:00Z".parse().unwrap();
    let none = |_: &str| None;
    // TOOL=grok in agent.env (#358): the check and the note are of grok, not of claude.
    let given = Some(Given::AgentEnv(Tool::Grok));
    let (check, note) = tool_usage_note_with(&table(), given, None, &none, now, &report);
    assert!(matches!(check.unwrap().outcome, Outcome::Ready(_)));
    let note = note.unwrap();
    assert_eq!((note.tool, note.used), (Tool::Grok, 61.0));
    // The flag gives the same tool as the agent.env.
    let given = Some(Given::Flag(Tool::Grok));
    let (_, note) = tool_usage_note_with(&table(), given, None, &none, now, &report);
    assert_eq!(note.unwrap().tool, Tool::Grok);
    // No given tool: the environment marker decides, the same as the check.
    let claude = |key: &str| (key == "CLAUDECODE").then(|| "1".to_string());
    let (_, note) = tool_usage_note_with(&table(), None, None, &claude, now, &report);
    assert_eq!(note.unwrap().tool, Tool::Claude);
    // An agent.env tool that the environment contradicts: a tool WAIT and no note.
    let given = Some(Given::AgentEnv(Tool::Grok));
    let (check, note) = tool_usage_note_with(&table(), given, None, &claude, now, &report);
    assert_eq!(check.unwrap().name, "tool");
    assert!(note.is_none());
}

/// Review NIT of #369: jiff parses more forms than the broker RFC3339 pattern. The snapshot
/// sends the parsed time again in the seconds() form, so the broker does not refuse it.
#[test]
fn a_usage_time_goes_out_in_one_canonical_form() {
    let mut inputs = Inputs {
        label: "lab-7".into(),
        host: crate::preflight_checks::Host {
            disk_bytes: None,
            load: None,
            cpus: 1,
            memory_mb: None,
            swap_percent: None,
        },
        processes: None,
        config: Default::default(),
        usage: None,
        now: "2026-12-06T20:00:00Z".parse().unwrap(),
        reply_to: None,
    };
    inputs.usage = Some(UsageRecord {
        tool: Some("claude".into()),
        percent: Some(61.0),
        resets_at: Some("2026-12-08 00:00:00.250Z".into()),
        measured_at: "2026-12-06T19:59:30.5+00:00".into(),
        capacity: "full".into(),
    });
    let usage = &snapshot(&inputs)["usage"];
    assert_eq!(usage["resets_at"], "2026-12-08T00:00:00Z");
    assert_eq!(usage["measured_at"], "2026-12-06T19:59:30Z");
    inputs.usage.as_mut().unwrap().resets_at = None;
    assert!(snapshot(&inputs)["usage"]["resets_at"].is_null());
}
