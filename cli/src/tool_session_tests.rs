// Unit tests: AGENTS.md permits unwrap, expect and panic in tests.
use std::path::Path;

use super::*;

fn input<'a>(
    tool: Tool,
    model: Option<&'a str>,
    env: &'a dyn Fn(&str) -> Option<String>,
) -> Input<'a> {
    Input {
        tool,
        prompt: "do one unit",
        clone: Path::new("/a/bot/repo"),
        root: Path::new("/a/bot"),
        result: Path::new("/a/bot/runs/1.result.md"),
        config_dir: "/h/.cfg",
        model,
        allow_claude_gpt: false,
        timeout_s: 3600,
        env,
    }
}

fn home(key: &str) -> Option<String> {
    (key == "HOME").then(|| "/h".to_string())
}

// Unix path text; `coor agent run` refuses on Windows.
#[cfg(unix)]
#[test]
fn each_tool_runs_headless_with_its_profile() {
    let claude = plan(&input(Tool::Claude, Some("opus"), &home)).unwrap();
    assert_eq!(claude.program, "claude");
    assert_eq!(&claude.args[..2], ["-p", "do one unit"]);
    assert!(claude.args.windows(2).any(|w| w == ["--model", "opus"]));
    assert!(claude
        .args
        .iter()
        .any(|a| a.contains("Bash(gh pr merge:*)") && a.contains("WebSearch")));
    assert_eq!(
        claude.set_env,
        vec![("CLAUDE_CONFIG_DIR".to_string(), "/h/.cfg".to_string())]
    );
    assert_eq!(claude.capture, Capture::Stdout);

    let codex = plan(&input(Tool::Codex, None, &home)).unwrap();
    assert_eq!(&codex.args[..3], ["exec", "-C", "/a/bot/repo"]);
    assert!(codex
        .args
        .windows(2)
        .any(|w| w == ["-o", "/a/bot/runs/1.result.md"]));
    assert!(codex
        .args
        .windows(2)
        .any(|w| w == ["-s", "workspace-write"]));
    assert!(codex.args.iter().any(|a| a == "approval_policy=\"never\""));
    let roots = codex
        .args
        .iter()
        .find(|a| a.contains("writable_roots"))
        .unwrap();
    for part in [
        "\"/h/.cargo\"",
        "\"/a/bot/repo/.git\"",
        "\"/a/bot\"",
        "sccache",
    ] {
        assert!(roots.contains(part), "{part} not in {roots}");
    }
    assert_eq!(codex.args.last().unwrap(), "do one unit");
    assert_eq!(codex.capture, Capture::ResultFlag);
    assert_eq!(codex.set_env[0].0, "CODEX_HOME");

    let grok = plan(&input(Tool::Grok, Some("grok-4.7"), &home)).unwrap();
    assert!(grok.args.iter().any(|a| a == "--disable-web-search"));
    assert!(grok.args.iter().any(|a| a == "--always-approve"));
    assert_eq!(
        grok.args.iter().filter(|a| *a == "--deny").count(),
        DENY.len()
    );
    assert!(grok.remove_env.iter().any(|k| k == "XAI_API_KEY"));

    let agy = plan(&input(Tool::Agy, None, &home)).unwrap();
    assert!(agy
        .args
        .windows(2)
        .any(|w| w == ["--output-format", "json"]));
    assert!(agy
        .args
        .windows(2)
        .any(|w| w == ["--print-timeout", "3600s"]));
    assert_eq!(agy.capture, Capture::AgyJson);
    let resume = agy_resume(&agy, "c-1");
    assert_eq!(resume[1], AGY_CONTINUE);
    assert!(resume.ends_with(&["--conversation".to_string(), "c-1".to_string()]));
}

#[test]
fn a_model_outside_the_rules_of_the_tool_is_dropped_with_a_note() {
    let grok = plan(&input(Tool::Grok, Some("gpt-5"), &home)).unwrap();
    assert!(!grok.args.iter().any(|a| a == "gpt-5"));
    assert!(grok.notes[0].contains("not a Grok model"));
    let agy = plan(&input(Tool::Agy, Some("claude-opus"), &home)).unwrap();
    assert!(!agy.args.iter().any(|a| a == "claude-opus"));
    assert!(agy.notes[0].contains("AGY_ALLOW_CLAUDE_GPT"));
    let mut allowed = input(Tool::Agy, Some("claude-opus"), &home);
    allowed.allow_claude_gpt = true;
    assert!(plan(&allowed)
        .unwrap()
        .args
        .iter()
        .any(|a| a == "claude-opus"));
    let flag = plan(&input(Tool::Claude, Some("--dangerously"), &home)).unwrap();
    assert!(!flag.args.iter().any(|a| a == "--dangerously"));
}

#[test]
fn agy_answers_and_result_lines_are_read() {
    let (id, answer) = agy_answer(r#"{"conversation_id":"c-9","response":"half done"}"#);
    assert_eq!(id.as_deref(), Some("c-9"));
    assert_eq!(answer, "half done");
    assert_eq!(agy_answer("not json"), (None, String::new()));
    assert_eq!(result_line("half done"), None);
    assert_eq!(
        result_line("a\n**RESULT: DONE x**\nRESULT: IDLE no work\n").as_deref(),
        Some("RESULT: IDLE no work")
    );
    assert_eq!(
        result_line("**RESULT: DONE #5**").as_deref(),
        Some("RESULT: DONE #5")
    );
}

#[cfg(unix)]
#[test]
fn a_missing_program_or_login_is_a_clear_refusal() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("coor-tool-{}", std::process::id()));
    let bin = dir.join("bin");
    let login = dir.join("codex-home");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&login).unwrap();
    let path = bin.display().to_string();
    let login_text = login.display().to_string();
    let why = check_tool(Tool::Codex, &login_text, Some(&path)).unwrap_err();
    assert!(why.contains("not on PATH"), "{why}");
    std::fs::write(bin.join("codex"), "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(bin.join("codex"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let why = check_tool(Tool::Codex, &login_text, Some(&path)).unwrap_err();
    assert!(why.contains("codex login"), "{why}");
    std::fs::write(login.join("auth.json"), "{}").unwrap();
    assert_eq!(check_tool(Tool::Codex, &login_text, Some(&path)), Ok(()));
    let why = check_tool(Tool::Codex, "/no/such/folder", Some(&path)).unwrap_err();
    assert!(why.contains("does not exist"), "{why}");
    std::fs::remove_dir_all(dir).unwrap();
}
