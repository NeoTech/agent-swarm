//! Tests of the usage note of NeoTech/agent-swarm#364 after the merge with #358: the note names
//! the tool that preflight resolved, and the snapshot sends each usage time in one canonical form.

use std::time::Duration;

use jiff::Timestamp;

use crate::host::{measure, snapshot, usage_path, usage_record, write_usage, Inputs, UsageRecord};
use crate::preflight::Outcome;
use crate::preflight_note::{endpoint_state, tool_usage_note_with};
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
    assert_eq!((note.tool, note.used), (Tool::Grok, Some(61.0)));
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

/// Issue #374: a tool whose usage check is skipped (codex with `skip`) is known, so its week shows `-`
/// (no reading) in the record, and the other windows stay `na` (absent). A tool that fails to resolve gives no note.
#[test]
fn a_skipped_tool_keeps_its_profile_windows_without_reading() {
    let now: Timestamp = "2026-12-06T20:00:00Z".parse().unwrap();
    let none = |_: &str| None;
    let given = Some(Given::Flag(Tool::Codex));
    let skipped: UsageTable = toml::from_str("[codex]\nskip = \"not wanted\"\n").unwrap();
    let (check, note) = tool_usage_note_with(&skipped, given, None, &none, now, &report);
    assert!(check.is_none());
    let note = note.unwrap();
    assert_eq!((note.tool, note.used), (Tool::Codex, None));
    assert_eq!(note.windows.len(), 1);
    assert_eq!(note.windows[0].window, "week");
    assert_eq!(note.windows[0].percent, None);
    let record = usage_record(
        &Outcome::Ready(crate::preflight::Level::Full),
        Some(&note),
        now,
    );
    assert_eq!(
        (record.tool.as_deref(), record.percent),
        (Some("codex"), None)
    );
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
        endpoint: None,
        windows: None,
    });
    let usage = &snapshot(&inputs)["usage"];
    assert_eq!(usage["resets_at"], "2026-12-08T00:00:00Z");
    assert_eq!(usage["measured_at"], "2026-12-06T19:59:30Z");
    inputs.usage.as_mut().unwrap().resets_at = None;
    assert!(snapshot(&inputs)["usage"]["resets_at"].is_null());
}

/// Review SHOULD-FIX of #369: the snapshot has the endpoint state of #355 in the words of #355
/// (`up`, `down`). Only the state word leaves; a damaged record gives `null`.
#[test]
fn the_endpoint_state_goes_out_as_the_state_word_only() {
    let local = |state: &str| {
        serde_json::json!({"class": "local", "id": "qwen3", "endpoint": "10.0.0.5:8000",
            "endpoint_state": state, "endpoint_reason": "port closed"})
    };
    assert_eq!(endpoint_state(Some(&local("up"))), Some("up"));
    assert_eq!(endpoint_state(Some(&local("down"))), Some("down"));
    for bad in ["ok", "UP", "10.0.0.5:8000", ""] {
        assert_eq!(endpoint_state(Some(&local(bad))), None, "{bad}");
    }
    // A hosted model and no model record have no endpoint.
    let hosted = serde_json::json!({"class": "hosted", "id": "claude"});
    assert_eq!(endpoint_state(Some(&hosted)), None);
    assert_eq!(endpoint_state(None), None);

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
        usage: Some(UsageRecord {
            capacity: "full".into(),
            tool: None,
            percent: None,
            resets_at: None,
            measured_at: "2026-12-06T20:00:00Z".into(),
            endpoint: Some("up".into()),
            windows: None,
        }),
        now: "2026-12-06T20:00:00Z".parse().unwrap(),
        reply_to: None,
    };
    assert_eq!(snapshot(&inputs)["endpoint"], "up");
    // A damaged local record (an address, the old word `ok`) gives null, not a refused snapshot.
    for bad in ["10.0.0.5:8000", "ok"] {
        inputs.usage.as_mut().unwrap().endpoint = Some(bad.into());
        assert!(snapshot(&inputs)["endpoint"].is_null(), "{bad}");
    }
    // A record from before this field parses, with no endpoint.
    let old: UsageRecord = serde_json::from_str(
        r#"{"capacity":"full","tool":null,"percent":null,"resets_at":null,"measured_at":"2026-12-06T20:00:00Z"}"#,
    )
    .unwrap();
    assert_eq!(old.endpoint, None);
}

/// Review SHOULD-FIX of #369 (privacy): the #355 model record holds the endpoint address and the
/// reason. A real measure after such a preflight sends only the state word.
#[test]
fn no_endpoint_address_or_reason_leaves_the_host() {
    let home = std::env::temp_dir().join(format!("coor-note-endpoint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("config.toml"), "[host]\nlabel = \"lab-7\"\n").unwrap();
    let channel = crate::channel::Channel::parse("acme/widgets").unwrap();
    let model = serde_json::json!({"class": "local", "id": "qwen3", "endpoint": "gpu-box.example.com:8000",
        "endpoint_state": "down", "endpoint_reason": "port closed"});
    let kept = UsageRecord {
        endpoint: endpoint_state(Some(&model)).map(str::to_owned),
        ..usage_record(
            &Outcome::wait("endpoint down", Some(60)),
            None,
            Timestamp::now(),
        )
    };
    write_usage(&usage_path(&home, &channel, "worker-one"), &kept).unwrap();
    let file = std::fs::read_to_string(usage_path(&home, &channel, "worker-one")).unwrap();
    let value = measure(&home, &channel, "worker-one", None).unwrap();
    assert_eq!(value["endpoint"], "down", "{value}");
    let sent = value.to_string();
    for secret in ["gpu-box", "example.com", ":8000", "port closed", "qwen3"] {
        assert!(!sent.contains(secret), "{secret} in {sent}");
        assert!(!file.contains(secret), "{secret} in {file}");
    }
    let _ = std::fs::remove_dir_all(&home);
}

/// Issue #579: a `path` of the user that does not exist can be a wrong one, so
/// it is no first run. The default folder is one, and an empty `path` folder too.
#[test]
fn a_path_that_does_not_exist_is_no_first_run() {
    let now: Timestamp = "2026-12-06T20:00:00Z".parse().unwrap();
    let dir = crate::preflight_tests::temp();
    std::fs::create_dir_all(&dir).unwrap();
    let home = dir.display().to_string();
    let env = |key: &str| (key == "CODEX_HOME").then(|| home.clone());
    let first_run = |config: &str| {
        let table: UsageTable = toml::from_str(config).unwrap();
        let given = Some(Given::Flag(Tool::Codex));
        let (check, _) = tool_usage_note_with(&table, given, None, &env, now, &report);
        check.unwrap().no_session_yet
    };
    let own = dir.join("own");
    let config = format!("[codex]\npath = '{}'\n", own.display());
    assert!(first_run(""), "the default folder");
    assert!(!first_run(&config), "a path that does not exist");
    std::fs::create_dir(&own).unwrap();
    assert!(first_run(&config), "an empty folder");
    std::fs::remove_dir_all(dir).unwrap();
}
