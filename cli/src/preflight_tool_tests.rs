//! Tests of the tool choice and the usage profiles of `coor preflight --tool` (NeoTech/agent-swarm#286).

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
        "[claude]\ncommand = [\"/opt/claude\", \"-p\", \"/usage\"]\ntimeout = 5\nreview_percent = 70\nwait_percent = 90\nretry = 120\nlimits = [\"Current session\"]\n\n\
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
    let grok = table.profile(Tool::Grok);
    assert_eq!((grok.skip, grok.format), (None, Format::RemainingTabs));
    assert!(toml::from_str::<UsageTable>("[claude]\ncomand = []\n").is_err());
    assert!(toml::from_str::<UsageTable>("[gemini]\ntimeout = 1\n").is_err());
}
