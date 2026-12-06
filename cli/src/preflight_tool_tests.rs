//! Tests of the tool choice, the usage profiles and their checks of `coor preflight --tool` (NeoTech/agent-swarm#286).

use crate::preflight_tool::*;

#[test]
fn the_tool_comes_from_the_flag_the_markers_or_the_default() {
    let table = UsageTable::default();
    let none = |_: &str| None;
    let claude_code = |key: &str| (key == "CLAUDECODE").then(|| "1".to_string());
    let empty = |key: &str| (key == "CLAUDECODE").then(String::new);
    let both = |key: &str| matches!(key, "CLAUDECODE" | "CODEX_SANDBOX").then(|| "1".to_string());
    assert_eq!(resolve(None, &table, &none), Ok(Tool::Claude));
    assert_eq!(resolve(None, &table, &empty), Ok(Tool::Claude));
    assert_eq!(resolve(Some(Tool::Agy), &table, &none), Ok(Tool::Agy));
    assert_eq!(
        resolve(Some(Tool::Claude), &table, &claude_code),
        Ok(Tool::Claude)
    );
    assert_eq!(
        resolve(Some(Tool::Agy), &table, &claude_code),
        Err("tool mismatch: --tool agy, the environment shows claude".into())
    );
    assert_eq!(resolve(Some(Tool::Codex), &table, &both), Ok(Tool::Codex));
    assert_eq!(
        resolve(None, &table, &both),
        Err("tool unclear: the environment shows claude and codex; give --tool".into())
    );
    // A marker never falls back to claude.
    let codex = |key: &str| (key == "CODEX_THREAD_ID").then(|| "t1".to_string());
    assert_eq!(resolve(None, &table, &codex), Ok(Tool::Codex));
    // The markers come from config.toml too.
    let agy_env = |key: &str| (key == "AGY_SESSION").then(|| "1".to_string());
    let table: UsageTable = toml::from_str("[agy]\nmarkers = [\"AGY_SESSION\"]\n").unwrap();
    assert_eq!(resolve(None, &table, &agy_env), Ok(Tool::Agy));
    assert_eq!(Tool::parse("gemini"), None);
}

#[test]
fn each_profile_field_is_overridable_and_codex_and_grok_are_skipped() {
    assert_eq!(
        builtin(Tool::Codex).skip.as_deref(),
        Some("codex has no usage command")
    );
    assert_eq!(
        builtin(Tool::Grok).skip.as_deref(),
        Some("grok usage is not headless yet")
    );
    assert_eq!(builtin(Tool::Claude).skip, None);
    assert_eq!(builtin(Tool::Agy).command, ["agy", "usage"]);
    let table: UsageTable = toml::from_str(
        "[claude]\ncommand = [\"/opt/claude\", \"-p\", \"/usage\"]\ntimeout = 5\nreview_percent = 70\nwait_percent = 90\nretry = 120\nlimits = [\"Current session\"]\nrequired = [\"Current session\"]\n\n\
         [agy]\ndefault_pool = \"\"\n\n\
         [grok]\nskip = \"\"\ncommand = [\"grok-usage\"]\nformat = \"remaining-tabs\"\nlimits = [\"Weekly\"]\npools = { Grok = [\"grok\"] }\n",
    )
    .unwrap();
    let claude = table.profile(Tool::Claude);
    assert_eq!(
        (
            claude.command[0].as_str(),
            claude.timeout,
            claude.review_percent,
            claude.wait_percent,
            claude.retry,
            claude.limits.len()
        ),
        ("/opt/claude", 5, 70.0, 90.0, 120, 1)
    );
    assert_eq!(claude.markers, ["CLAUDECODE"]);
    assert_eq!(claude.required, ["Current session"]);
    assert_eq!(
        builtin(Tool::Claude).required,
        ["Current week (all models)"]
    );
    // An empty default pool: each agy pool counts without --model.
    assert_eq!(
        builtin(Tool::Agy).default_pool.as_deref(),
        Some("Gemini Models")
    );
    assert_eq!(table.profile(Tool::Agy).default_pool, None);
    let grok = table.profile(Tool::Grok);
    assert_eq!((grok.skip, grok.format), (None, Format::RemainingTabs));
    assert!(toml::from_str::<UsageTable>("[claude]\ncomand = []\n").is_err());
    assert!(toml::from_str::<UsageTable>("[gemini]\ntimeout = 1\n").is_err());
}

#[test]
fn a_profile_that_could_turn_the_gate_off_is_refused() {
    let table = |text: &str| toml::from_str::<UsageTable>(text).unwrap();
    assert_eq!(UsageTable::default().check(), Ok(()));
    for bad in [
        "[claude]\nwait_percent = nan\n",
        "[claude]\nreview_percent = inf\n",
        "[agy]\nwait_percent = 101\n",
        "[agy]\nreview_percent = -1\n",
        "[claude]\nreview_percent = 96\n",
        "[codex]\ntimeout = 0\n",
        "[claude]\ntimeout = 18446744073709551615\n",
    ] {
        assert!(table(bad).check().is_err(), "{bad}");
    }
    assert_eq!(
        table("[claude]\nreview_percent = 50\nwait_percent = 50\ntimeout = 3600\n").check(),
        Ok(())
    );
    // load_config refuses it too: a clean error, no panic.
    let home = crate::preflight_tests::temp();
    std::fs::write(
        home.join("config.toml"),
        "[preflight.usage.claude]\nwait_percent = nan\n",
    )
    .unwrap();
    assert!(matches!(
        crate::preflight::load_config(&home),
        Err(crate::error::CoorError::Config(_))
    ));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_capital_resets_and_a_fraction_are_read_as_given() {
    use crate::preflight_usage::{judge, parse_used_lines};
    let now: jiff::Timestamp = "2026-12-03T20:00:00Z".parse().unwrap();
    let limits = ["Current session".to_string()];
    let text = "Current session: 94.6% used \u{b7} Resets 9pm (UTC)\n";
    let readings = parse_used_lines(text, &limits, &[], now).unwrap();
    assert_eq!(
        readings[0].reset,
        Some("2026-12-03T21:00:00Z".parse().unwrap())
    );
    let check = judge(&readings, &builtin(Tool::Claude), now);
    assert_eq!(check.outcome.exit_code(), 10);
    assert_eq!(check.detail, "Current session 94.6% used");
}

#[test]
fn the_agent_env_names_the_tool_of_a_bare_preflight() {
    // #358: a grok agent that runs `coor preflight` without --tool is grok, not claude.
    let root = crate::preflight_tests::temp();
    let home = root.join("coor");
    std::fs::create_dir_all(&home).unwrap();
    assert_eq!(agent_env_tool(&home), Ok(None));
    std::fs::write(root.join("agent.env"), "AGENT=a\nTOOL=grok\n").unwrap();
    assert_eq!(agent_env_tool(&home), Ok(Some(Tool::Grok)));
    // Another home folder name is not an agent folder.
    assert_eq!(agent_env_tool(&root), Ok(None));
    std::fs::write(root.join("agent.env"), "TOOL=vim\n").unwrap();
    assert!(agent_env_tool(&home).is_err());
}

/// A host whose claude usage report says 97% (#358): only claude reads it.
#[cfg(unix)]
#[test]
fn a_grok_agent_does_not_get_the_claude_usage_wait() {
    use crate::preflight_usage::tool_usage;
    let mut table = UsageTable::default();
    table.claude.command = Some(vec![
        "sh".into(),
        "-c".into(),
        "echo 'Current week (all models): 97% used'".into(),
    ]);
    let none = |_: &str| None;
    for tool in [Tool::Grok, Tool::Codex] {
        assert!(tool_usage(&table, Some(tool), None, &none).is_none());
    }
    let check = tool_usage(&table, Some(Tool::Claude), None, &none).unwrap();
    let reason = crate::preflight_tests::wait_reason(&check.outcome);
    assert!(
        reason.starts_with("usage: claude via sh -c "),
        "the WAIT names the tool and the source: {reason}"
    );
}
