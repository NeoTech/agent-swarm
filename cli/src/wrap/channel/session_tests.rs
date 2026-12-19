//! Tests of the start of the channel delivery of `coor wrap` (session.rs, NeoTech/agent-swarm#480): the refusal for an other tool, the MCP config and the added program arguments; the config form is from the Claude Code MCP documentation.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::mpsc;
use std::time::Duration;

use super::*;
use crate::wrap::channel::handoff::tests::temp;

#[test]
fn only_the_claude_profile_takes_the_channel_delivery() {
    assert!(check_tool(Profile::built_in("claude").as_ref(), "claude").is_ok());
    let err = check_tool(None, "codex").unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert!(err.to_string().contains("not 'codex'"), "{err}");
    // A start script with --tool claude has the claude profile.
    let mut other = Profile::built_in("claude").unwrap();
    other.name = "pi".into();
    assert!(check_tool(Some(&other), "pi").is_err());
}

#[test]
fn the_mcp_config_names_this_binary_by_its_absolute_path() {
    let (exe, home) = if cfg!(windows) {
        (Path::new("C:\\bin\\coor.exe"), Path::new("C:\\h"))
    } else {
        (Path::new("/usr/local/bin/coor"), Path::new("/h"))
    };
    let text = mcp_config(exe, home, "4242").unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let servers = value["mcpServers"].as_object().unwrap();
    assert_eq!(servers.len(), 1);
    assert_eq!(
        servers["coor"],
        json!({
            "type": "stdio",
            "command": exe.to_str().unwrap(),
            "args": ["channel", "--home", home.to_str().unwrap(), "--session", "4242"],
        })
    );
    // A relative path could name an other program: refused.
    assert!(mcp_config(Path::new("coor"), home, "1").is_err());
    assert!(mcp_config(exe, Path::new("h"), "1").is_err());
}

#[test]
fn the_two_options_go_after_the_words_of_the_program() {
    let program = vec![
        "claude".to_string(),
        "--model".to_string(),
        "opus".to_string(),
    ];
    let words = program_args(&program, Path::new("/h/wrap/channel-1/mcp.json"));
    assert_eq!(
        words,
        [
            "claude",
            "--model",
            "opus",
            "--mcp-config",
            "/h/wrap/channel-1/mcp.json",
            "--dangerously-load-development-channels",
            "server:coor",
        ]
    );
}

#[test]
fn the_start_makes_the_folder_and_the_end_removes_it() {
    let home = std::path::absolute(temp("session")).unwrap();
    let (_feed, rx) = mpsc::channel();
    let options = Options {
        nudge: None,
        wait: Duration::from_secs(60),
    };
    let started = start(
        &home,
        &["claude".into()],
        rx,
        Vec::new(),
        options,
        Box::new(|_| {}),
    )
    .unwrap();
    let dir = started.config.parent().unwrap().to_path_buf();
    let name = dir.file_name().unwrap().to_str().unwrap();
    let session = name.strip_prefix("channel-").unwrap();
    assert!(handoff::session_ok(session), "{session}");
    assert!(
        session.starts_with(&format!("{}-", std::process::id())),
        "the session is the process id and a random part: {session}"
    );
    assert_eq!(dir, handoff::folder(&home, session));
    let config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&started.config).unwrap()).unwrap();
    let command = config["mcpServers"]["coor"]["command"].as_str().unwrap();
    assert!(Path::new(command).is_absolute());
    assert_eq!(started.program[2], started.config.display().to_string());
    assert!(dir.join(handoff::EVENTS).is_file());
    let end = started.session.finish();
    assert_eq!(end, End::default());
    assert!(!dir.exists(), "the end removes the hand-off folder");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn the_end_line_counts_the_unread_events() {
    let none = End::default();
    assert_eq!(end_line(&none, "/l"), None);
    let some = End {
        unread: 2,
        ..End::default()
    };
    let line = end_line(&some, "/h/wrap/monitor.log").unwrap();
    assert!(line.starts_with("coor wrap: 2 channel event(s) were not read"));
    assert!(line.ends_with("/h/wrap/monitor.log"));
}
