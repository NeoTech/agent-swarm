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
fn each_profile_field_is_overridable_and_codex_and_grok_read_files() {
    let (codex, grok) = (builtin(Tool::Codex), builtin(Tool::Grok));
    assert_eq!((codex.skip, codex.format), (None, Format::CodexSessions));
    assert_eq!((grok.skip, grok.format), (None, Format::UsageJson));
    // A file that coor cannot read is a WAIT by default (#506).
    assert_eq!(
        (codex.unknown_action, grok.unknown_action),
        (UnknownAction::Wait, UnknownAction::Wait)
    );
    assert_eq!((codex.max_age, grok.max_age), (604_800, 7200));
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
    // No label is required: the layout differs between logins (#435).
    assert!(builtin(Tool::Claude).required.is_empty());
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
    use crate::preflight_usage::judge;
    use crate::preflight_used_lines::read_used_lines;
    let now: jiff::Timestamp = "2026-12-03T20:00:00Z".parse().unwrap();
    let limits = ["Current session".to_string()];
    let text = "Current session: 94.6% used \u{b7} Resets 9pm (UTC)\n";
    let readings = read_used_lines(text, &limits, now).readings;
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
    // codex and grok read their own usage file (#506): no home folder here,
    // so usage unknown, never the claude WAIT.
    for tool in [Tool::Grok, Tool::Codex] {
        let check = tool_usage(&table, Some(Given::Flag(tool)), None, &none).unwrap();
        let reason = crate::preflight_tests::wait_reason(&check.outcome);
        assert_eq!(reason, "usage unknown: no home folder for the usage file");
    }
    let check = tool_usage(&table, Some(Given::Flag(Tool::Claude)), None, &none).unwrap();
    let reason = crate::preflight_tests::wait_reason(&check.outcome);
    assert_eq!(
        reason, "usage: claude via sh: Current week (all models) 97% used",
        "the WAIT names the tool and the program, not its arguments"
    );
}

/// #358 S1: the arguments of the usage command never go to the broker; the
/// limit stays in the reason after the length cut.
#[test]
fn the_usage_source_is_the_program_file_name_only() {
    use crate::preflight_usage::source;
    let mut profile = builtin(Tool::Claude);
    profile.command = vec![
        "/home/someone/bin/claude-usage".into(),
        "--api-key".into(),
        "sk-abc".into(),
        "x".repeat(300),
    ];
    assert_eq!(source(&profile), "claude-usage");
    profile.command = Vec::new();
    assert_eq!(source(&profile), "no command");
}

/// #358 N1: a mismatch names the agent.env origin, not a --tool the user did not give.
#[test]
fn a_mismatch_names_the_origin_of_the_tool() {
    let table = UsageTable::default();
    let claude_code = |key: &str| (key == "CLAUDECODE").then(|| "1".to_string());
    assert_eq!(
        resolve_given(Some(Given::AgentEnv(Tool::Agy)), &table, &claude_code),
        Err("tool mismatch: agent.env TOOL=agy, the environment shows claude".into())
    );
    assert_eq!(
        resolve_given(Some(Given::Flag(Tool::Agy)), &table, &claude_code),
        Err("tool mismatch: --tool agy, the environment shows claude".into())
    );
}

/// #358 B1: a bare `coor preflight` of a grok agent (agent.env `TOOL=grok`,
/// `COOR_HOME=<root>/coor`) on a host whose claude usage says 97% gets no
/// claude WAIT. Fails when `run` does not read the agent.env.
#[cfg(unix)]
#[test]
fn a_bare_preflight_of_a_grok_agent_does_not_wait_on_the_claude_usage() {
    use crate::preflight::{run, EXIT_READY_FULL, EXIT_WAIT};
    let root = crate::preflight_tests::temp();
    let home = root.join("coor");
    std::fs::create_dir_all(&home).unwrap();
    let config = [
        "[preflight]",
        "min_disk_gb = 0",
        "max_load = 1e9",
        "min_memory_mb = 0",
        "max_swap_percent = 100",
        "",
        "[preflight.usage.claude]",
        r#"command = ["sh", "-c", "echo 'Current week (all models): 97% used'"]"#,
        "",
        // No grok usage file in the test: let usage unknown continue (#506).
        "[preflight.usage.grok]",
        r#"unknown_action = "full""#,
        "",
    ];
    std::fs::write(home.join("config.toml"), config.join("\n")).unwrap();
    let home_text = home.display().to_string();
    let env = |key: &str| (key == "COOR_HOME").then(|| home_text.clone());
    let args = ["--no-report".to_string()];
    // No agent.env: the default claude reads the 97% and waits.
    assert_eq!(run(&args, &env).unwrap(), EXIT_WAIT);
    std::fs::write(root.join("agent.env"), "AGENT=g\nTOOL=grok\n").unwrap();
    assert_eq!(run(&args, &env).unwrap(), EXIT_READY_FULL);
    // An agent.env tool that the environment contradicts fails closed.
    std::fs::write(root.join("agent.env"), "AGENT=g\nTOOL=agy\n").unwrap();
    let claude_code = |key: &str| match key {
        "COOR_HOME" => Some(home_text.clone()),
        "CLAUDECODE" => Some("1".to_string()),
        _ => None,
    };
    assert_eq!(run(&args, &claude_code).unwrap(), EXIT_WAIT);
    std::fs::remove_dir_all(root).unwrap();
}
