// Unit tests of the `coor agent soak` command: files, folders, dispatch (#328). AGENTS.md permits unwrap, expect and panic in tests.
use super::tests::{log, session, started_before, FROM, H, NOW};
use super::*;
use crate::agent::soak_args::parse_soak;

struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder(tag: &str) -> Folder {
    let dir = std::env::temp_dir().join(format!("coor-soak-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bot").join("runs")).unwrap();
    Folder(dir)
}

fn soak_words(dir: &Path) -> Vec<String> {
    vec![
        "bot".into(),
        "--agents-dir".into(),
        dir.display().to_string(),
    ]
}

#[test]
fn the_command_reads_both_logs_and_the_session_table() {
    let dir = folder("run");
    let root = dir.0.join("bot");
    let args = parse_soak(&soak_words(&dir.0)).unwrap();
    let env = |_: &str| None;
    let mut out = Vec::new();
    assert!(run_at(&args, &env, &mut out, NOW).is_err(), "no agent.env");

    std::fs::write(root.join("agent.env"), "AGENT=bot\n").unwrap();
    // The start is only in the moved log.
    std::fs::write(root.join(OLD_LOG_FILE), log(&started_before())).unwrap();
    std::fs::write(root.join(LOG_FILE), log(&[(FROM + H, "session start x")])).unwrap();
    std::fs::write(
        root.join("runs").join(SESSIONS_FILE),
        session(FROM + H, "claude", "RESULT: DONE"),
    )
    .unwrap();
    let mut out = Vec::new();
    assert_eq!(run_at(&args, &env, &mut out, NOW).unwrap(), 0);
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.starts_with("agent bot: soak check of 24 h, "),
        "{text}"
    );
    assert!(
        text.ends_with("PASS: agent bot ran 24 h with no manual step\n"),
        "{text}"
    );

    std::fs::write(root.join("STOP"), "x").unwrap();
    let mut out = Vec::new();
    assert_eq!(run_at(&args, &env, &mut out, NOW).unwrap(), 1);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("problem: the STOP file"), "{text}");

    // A 1-hour window that starts before the first record fails.
    let mut short = args.clone();
    short.hours = 1;
    std::fs::remove_file(root.join("STOP")).unwrap();
    let mut out = Vec::new();
    assert_eq!(run_at(&short, &env, &mut out, FROM - 1).unwrap(), 1);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("after the start of the window"), "{text}");
}

#[test]
fn a_log_that_cannot_be_read_is_exit_2_not_a_fail() {
    let dir = folder("unreadable");
    let root = dir.0.join("bot");
    std::fs::write(root.join("agent.env"), "AGENT=bot\n").unwrap();
    // A folder in the place of loop.log cannot be read as a file.
    std::fs::create_dir_all(root.join(LOG_FILE)).unwrap();
    let args = parse_soak(&soak_words(&dir.0)).unwrap();
    let mut out = Vec::new();
    let err = run_at(&args, &|_| None, &mut out, NOW).unwrap_err();
    assert_eq!(err.exit_code(), 2, "{err}");
    assert!(err.to_string().contains("cannot read"), "{err}");
    assert!(out.is_empty());
}

#[test]
fn bad_utf8_in_a_log_is_not_an_error() {
    let dir = folder("utf8");
    let root = dir.0.join("bot");
    std::fs::write(root.join("agent.env"), "AGENT=bot\n").unwrap();
    let mut bytes = log(&started_before()).into_bytes();
    bytes.extend_from_slice(b"\xff\xfe broken\n");
    std::fs::write(root.join(LOG_FILE), bytes).unwrap();
    let args = parse_soak(&soak_words(&dir.0)).unwrap();
    let mut out = Vec::new();
    // No session: FAIL, but a clean one.
    assert_eq!(run_at(&args, &|_| None, &mut out, NOW).unwrap(), 1);
}

#[test]
fn coor_agent_lists_and_dispatches_soak() {
    let words = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let mut out = Vec::new();
    let code = crate::agent::run(
        &words(&["soak", "--help"]),
        &|_| None,
        &mut std::io::empty(),
        &mut out,
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(code, 0);
    assert!(String::from_utf8(out)
        .unwrap()
        .starts_with("Usage: coor agent soak <name>"));
    assert!(crate::agent::USAGE.contains("  soak <name>"));
    assert!(crate::agent::run_quiet(&words(&["soak", "bot", "--hours", "0"]), &|_| None).is_err());
}

/// An agent folder `name` in `dir` that ran the whole window with `tool`.
fn ran(dir: &Path, name: &str, tool: &str) {
    let root = dir.join(name);
    std::fs::create_dir_all(root.join("runs")).unwrap();
    std::fs::write(root.join("agent.env"), format!("AGENT={name}\n")).unwrap();
    std::fs::write(root.join(LOG_FILE), log(&started_before())).unwrap();
    std::fs::write(
        root.join("runs").join(SESSIONS_FILE),
        session(FROM + H, tool, "RESULT: DONE"),
    )
    .unwrap();
}

#[test]
fn the_done_means_pair_is_one_check() {
    let dir = folder("pair");
    ran(&dir.0, "cx", "codex");
    ran(&dir.0, "cl", "claude");
    let pair = |names: &[&str]| {
        let mut words: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        words.extend(
            [
                "--need-tool",
                "codex",
                "--need-tool",
                "claude",
                "--agents-dir",
            ]
            .iter()
            .map(|s| s.to_string()),
        );
        words.push(dir.0.display().to_string());
        parse_soak(&words).unwrap()
    };
    let mut out = Vec::new();
    assert_eq!(
        run_at(&pair(&["cx", "cl"]), &|_| None, &mut out, NOW).unwrap(),
        0
    );
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("PASS: agent cx ran 24 h"), "{text}");
    assert!(text.contains("PASS: agent cl ran 24 h"), "{text}");
    assert!(
        text.ends_with("PASS: 2 agents ran 24 h with no manual step, needed tools codex, claude\n"),
        "{text}"
    );

    // Only the codex agent: the claude need fails.
    let mut out = Vec::new();
    assert_eq!(run_at(&pair(&["cx"]), &|_| None, &mut out, NOW).unwrap(), 1);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("only the tool claude"), "{text}");

    // A STOP file on the claude agent fails it and its need.
    std::fs::write(dir.0.join("cl").join("STOP"), "x").unwrap();
    let mut out = Vec::new();
    assert_eq!(
        run_at(&pair(&["cx", "cl"]), &|_| None, &mut out, NOW).unwrap(),
        1
    );
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("problem: agent cl did not pass"), "{text}");

    // A missing folder is a usage or folder error (exit 2) before any report.
    let mut out = Vec::new();
    let err = run_at(&pair(&["cx", "nobody"]), &|_| None, &mut out, NOW).unwrap_err();
    assert_eq!(err.exit_code(), 2, "{err}");
    assert!(out.is_empty());

    // One agent with two tools in the window counts for neither need.
    std::fs::remove_file(dir.0.join("cl").join("STOP")).unwrap();
    let both = session(FROM + H, "codex", "") + &session(FROM + 2 * H, "claude", "");
    std::fs::write(dir.0.join("cx").join("runs").join(SESSIONS_FILE), both).unwrap();
    let mut out = Vec::new();
    assert_eq!(run_at(&pair(&["cx"]), &|_| None, &mut out, NOW).unwrap(), 1);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("PASS: agent cx ran 24 h"), "{text}");
    assert!(text.contains("only the tool codex"), "{text}");
    assert!(text.contains("only the tool claude"), "{text}");
}

#[test]
fn a_session_line_with_no_tool_breaks_the_one_tool_rule() {
    let dir = folder("notool");
    ran(&dir.0, "bot", "codex");
    let lines = session(FROM + H, "codex", "") + &session(FROM + 2 * H, "", "");
    std::fs::write(dir.0.join("bot").join("runs").join(SESSIONS_FILE), lines).unwrap();
    let mut args = parse_soak(&soak_words(&dir.0)).unwrap();
    args.need_tools = vec!["codex".into()];
    let mut out = Vec::new();
    assert_eq!(run_at(&args, &|_| None, &mut out, NOW).unwrap(), 1);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("(tool -, codex)"), "{text}");
    assert!(text.contains("only the tool codex"), "{text}");
}

#[test]
fn one_name_with_no_need_has_no_summary() {
    let dir = folder("one");
    ran(&dir.0, "bot", "codex");
    let mut args = parse_soak(&soak_words(&dir.0)).unwrap();
    let mut out = Vec::new();
    assert_eq!(run_at(&args, &|_| None, &mut out, NOW).unwrap(), 0);
    let text = String::from_utf8(out).unwrap();
    assert!(!text.contains("summary:"), "{text}");

    // One name with --need-tool gets the summary.
    args.need_tools = vec!["codex".into()];
    let mut out = Vec::new();
    assert_eq!(run_at(&args, &|_| None, &mut out, NOW).unwrap(), 0);
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.ends_with(
            "summary:\nPASS: 1 agents ran 24 h with no manual step, needed tools codex\n"
        ),
        "{text}"
    );
}

#[cfg(unix)]
#[test]
fn the_file_names_are_those_of_the_loop() {
    assert_eq!(LOG_FILE, crate::agent::record::LOG_FILE);
    assert_eq!(SESSIONS_FILE, crate::agent::record::SESSIONS_FILE);
    assert_eq!(OLD_LOG_FILE, format!("{LOG_FILE}.1"));
}
