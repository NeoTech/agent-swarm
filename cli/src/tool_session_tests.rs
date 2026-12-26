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
        "\"/h/.cargo/coor-sessions\"",
        "\"/a/bot/repo/.git\"",
        "\"/a/bot/coor/outbox\"",
        "\"/a/bot/coor/state\"",
        "sccache",
    ] {
        assert!(roots.contains(part), "{part} not in {roots}");
    }
    for part in ["\"/h/.cargo\"", "\"/a/bot\"", "\"/a/bot/coor\""] {
        assert!(!roots.contains(part), "{part} in {roots}");
    }
    assert_eq!(codex.args.last().unwrap(), "do one unit");
    assert_eq!(codex.capture, Capture::ResultFlag);
    assert_eq!(codex.set_env[0].0, "CODEX_HOME");
    let cargo = ("CARGO_HOME".into(), "/h/.cargo/coor-sessions".into());
    assert_eq!(codex.set_env[1], cargo);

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
    // #468: the plan records the model that runs, not the dropped value.
    assert_eq!(grok.model, None);
    assert_eq!(flag.model, None);
}

/// #468: MODEL reaches each of the four tools with its own flag, and the
/// plan records it for the log and runs/sessions.tsv.
#[cfg(unix)]
#[test]
fn the_model_reaches_each_tool_and_the_plan_records_it() {
    for (tool, model, flag) in [
        (Tool::Claude, "qwen4", "--model"),
        (Tool::Codex, "gpt-5.5", "-m"),
        (Tool::Grok, "grok-4.7", "-m"),
        (Tool::Agy, "gemini-3-pro", "--model"),
    ] {
        let made = plan(&input(tool, Some(model), &home)).unwrap();
        assert!(
            made.args.windows(2).any(|w| w == [flag, model]),
            "{tool:?}: {:?}",
            made.args
        );
        assert_eq!(made.model.as_deref(), Some(model));
        assert!(made.notes.is_empty());
        let default = plan(&input(tool, None, &home)).unwrap();
        assert_eq!(default.model, None);
    }
    assert_eq!(checked_model(Tool::Claude, Some(""), false), Ok(None));
    assert!(checked_model(Tool::Grok, Some("qwen4"), false).is_err());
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

/// The rules of a claude tool list: split at a space outside parentheses,
/// as claude reads `--allowedTools` (`Bash(git push --force:*)` is one rule).
fn split_rules(text: &str) -> Vec<String> {
    let (mut rules, mut rule, mut depth) = (Vec::new(), String::new(), 0u32);
    for c in text.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if c.is_whitespace() && depth == 0 {
            if !rule.is_empty() {
                rules.push(std::mem::take(&mut rule));
            }
        } else {
            rule.push(c);
        }
    }
    if !rule.is_empty() {
        rules.push(rule);
    }
    rules
}

#[test]
fn a_rule_with_a_space_stays_one_rule() {
    assert_eq!(
        split_rules("Read  Bash(git push --force:*) Bash(pwd)"),
        ["Read", "Bash(git push --force:*)", "Bash(pwd)"]
    );
    let all = split_rules(CLAUDE_ALLOWED);
    assert!(all
        .iter()
        .all(|r| !r.contains(' ') || r.starts_with("Bash(")));
    assert!(all.contains(&"Bash(coor skill show:*)".to_string()));
}

/// The coor rules of a claude session (`Bash(coor ...)`), without the
/// `Bash(` and `:*)` parts.
fn coor_rules(rules: &[String]) -> Vec<String> {
    rules
        .iter()
        .filter_map(|r| r.strip_prefix("Bash(coor "))
        .map(|r| r.trim_end_matches(')').trim_end_matches(":*").to_string())
        .collect()
}

/// #399: no `Bash(coor:*)`. The allow list has the round set of the session
/// guard, and the deny list has each other subcommand.
#[test]
fn the_coor_rules_follow_the_round_set_of_the_session_guard() {
    use crate::command::Subcommand;
    use crate::session_guard::{ROUND, SKILL_READ};
    assert!(!CLAUDE_ALLOWED.contains("Bash(coor:*)"));
    let mut want: Vec<String> = ROUND.iter().map(|s| s.word().to_string()).collect();
    want.extend([
        format!("skill {SKILL_READ}"),
        "help".into(),
        "version".into(),
    ]);
    assert_eq!(coor_rules(&split_rules(CLAUDE_ALLOWED)), want);
    let deny: Vec<String> = DENY.iter().map(|r| r.to_string()).collect();
    let denied = coor_rules(&deny);
    for sub in Subcommand::ALL {
        let word = sub.word();
        let rule = if sub == Subcommand::Skill {
            "skill install".to_string()
        } else {
            word.to_string()
        };
        assert_eq!(
            denied.contains(&rule),
            !ROUND.contains(&sub),
            "coor {word}: in the deny list exactly when it is outside the round set"
        );
    }
    // Each claude and grok session gets the coor rules.
    let env = |key: &str| (key == "HOME").then(|| "/h".to_string());
    let claude = plan(&input(Tool::Claude, None, &env)).unwrap();
    let deny = &claude.args[claude
        .args
        .iter()
        .position(|a| a == "--disallowedTools")
        .unwrap()
        + 1];
    assert!(deny.contains("Bash(coor token:*)") && deny.contains("Bash(coor admin:*)"));
    let grok = plan(&input(Tool::Grok, None, &env)).unwrap();
    assert!(grok.args.iter().any(|a| a == "Bash(coor update-order:*)"));
}

/// The lines of the fenced block after `<!-- name -->` in docs/agent.md.
fn doc_block(doc: &str, name: &str) -> Vec<String> {
    let mark = format!("<!-- {name} -->");
    let start = doc
        .find(&mark)
        .unwrap_or_else(|| panic!("docs/agent.md has no {mark}"));
    let rest = &doc[start + mark.len()..];
    let open = rest.find("```text\n").unwrap() + "```text\n".len();
    let close = rest[open..].find("```").unwrap();
    rest[open..open + close]
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// #399: docs/agent.md lists the tools of each session, and the lists agree
/// with the constants. Runs on each host.
#[test]
fn docs_agent_md_lists_the_tools_of_each_session() {
    let doc = include_str!("../../docs/agent.md").replace("\r\n", "\n");
    assert_eq!(
        doc_block(&doc, "claude-allowed"),
        split_rules(CLAUDE_ALLOWED)
    );
    let deny: Vec<String> = DENY.iter().map(|r| r.to_string()).collect();
    assert_eq!(doc_block(&doc, "deny"), deny);
    let keys: Vec<String> = API_KEYS.iter().map(|k| k.to_string()).collect();
    assert_eq!(doc_block(&doc, "api-keys"), keys);
}

/// #399: docs/agent.md names each limit flag of the codex, grok and agy
/// sessions, and the session plans have it. Unix path text, as above.
#[cfg(unix)]
#[test]
fn docs_agent_md_names_the_limit_flags_of_each_tool() {
    let doc = include_str!("../../docs/agent.md").replace("\r\n", "\n");
    let env = |key: &str| (key == "HOME").then(|| "/h".to_string());
    for (tool, parts) in [
        (
            Tool::Claude,
            &[
                "--permission-mode acceptEdits",
                "--allowedTools",
                "--disallowedTools",
                "WebFetch WebSearch",
            ][..],
        ),
        (
            Tool::Codex,
            &[
                "-s workspace-write",
                "approval_policy=\"never\"",
                "sandbox_workspace_write.writable_roots",
                "sandbox_workspace_write.network_access=true",
            ][..],
        ),
        (
            Tool::Grok,
            &[
                "--always-approve",
                "--disable-web-search",
                "--max-turns 400",
                "--deny",
            ][..],
        ),
        (Tool::Agy, &["--output-format json", "--print-timeout"][..]),
    ] {
        let args = plan(&input(tool, None, &env)).unwrap().args.join(" ");
        for part in parts {
            assert!(
                args.contains(part),
                "{}: no {part} in the plan",
                tool.name()
            );
            assert!(
                doc.contains(&format!("`{part}`")),
                "docs/agent.md does not name `{part}` ({})",
                tool.name()
            );
        }
    }
    assert!(doc.contains(&format!("up to {AGY_RESUMES} times")));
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

/// #676: npm gives Windows a batch file, which cannot take a prompt of more
/// than one line.
#[cfg(windows)]
#[test]
fn a_tool_that_is_only_a_batch_file_is_a_clear_refusal() {
    let dir = std::env::temp_dir().join(format!("coor-tool-cmd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.display().to_string();
    let why = check_tool(Tool::Claude, &path, Some(&path)).unwrap_err();
    assert!(why.contains("not on PATH"), "{why}");
    std::fs::write(dir.join("claude.cmd"), "@echo off\r\n").unwrap();
    let why = check_tool(Tool::Claude, &path, Some(&path)).unwrap_err();
    assert!(why.contains("batch file"), "{why}");
    std::fs::write(dir.join("claude.exe"), "").unwrap();
    assert_eq!(check_tool(Tool::Claude, &path, Some(&path)), Ok(()));
    std::fs::remove_dir_all(dir).unwrap();
}

/// #579: a relative login folder is the one in the clone, where the session runs.
#[test]
fn a_relative_login_folder_starts_in_the_clone() {
    let clone = Path::new("w").join("clone");
    let expected = clone.join("login").display().to_string();
    assert_eq!(login_folder(&clone, "login"), expected);
    assert_eq!(login_folder(&clone, ""), "");
    #[cfg(unix)]
    assert_eq!(login_folder(&clone, "/abs/.codex"), "/abs/.codex");
}
