//! Tests of the session settings of NeoTech/agent-swarm#468: TOOL_ENV_FILE, FOCUS_FILE and the init report.
// AGENTS.md permits unwrap, expect and panic in tests.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A new, empty folder.
fn temp() -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("coor-extras-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Write a file with a mode (Unix), or for this user only (Windows).
fn write(path: &Path, text: &str, _mode: u32) {
    #[cfg(windows)]
    {
        let _ = std::fs::remove_file(path);
        crate::install::secret_file::write_new_private(path, text).unwrap();
    }
    #[cfg(unix)]
    std::fs::write(path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(_mode)).unwrap();
    }
}

fn env(pairs: &[(&str, &str)]) -> AgentEnv {
    let mut env = AgentEnv::default();
    for (k, v) in pairs {
        env.set(k, v);
    }
    env
}

const SECRET: &str = "sk-test-value-never-shown";

#[test]
fn no_key_gives_no_extra_and_an_empty_description() {
    let dir = temp();
    let extras = load(&AgentEnv::default(), &dir, Tool::Claude).unwrap();
    assert_eq!(extras, Extras::default());
    assert_eq!(extras.describe(), "");
    let empty = env(&[(keys::TOOL_ENV_FILE, ""), (keys::FOCUS_FILE, "")]);
    assert_eq!(load(&empty, &dir, Tool::Claude).unwrap(), Extras::default());
}

#[test]
fn a_tool_env_file_gives_its_variables_and_shows_only_the_keys() {
    let dir = temp();
    write(
        &dir.join("tool.env"),
        &format!(
            "# local model server\nANTHROPIC_BASE_URL=http://127.0.0.1:8000\nANTHROPIC_AUTH_TOKEN='{SECRET}'\n"
        ),
        0o600,
    );
    // A relative path is in the agent folder.
    let extras = load(
        &env(&[(keys::TOOL_ENV_FILE, "tool.env")]),
        &dir,
        Tool::Claude,
    )
    .unwrap();
    assert_eq!(
        extras.tool_env,
        vec![
            ("ANTHROPIC_AUTH_TOKEN".to_string(), SECRET.to_string()),
            (
                "ANTHROPIC_BASE_URL".to_string(),
                "http://127.0.0.1:8000".to_string()
            ),
        ]
    );
    assert_eq!(extras.tool_env_file, Some(dir.join("tool.env")));
    let shown = extras.describe();
    assert!(
        shown.contains("ANTHROPIC_AUTH_TOKEN, ANTHROPIC_BASE_URL"),
        "{shown}"
    );
    assert!(!shown.contains(SECRET), "{shown}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn a_tool_env_file_that_others_can_read_is_refused() {
    let dir = temp();
    let file = dir.join("tool.env");
    for mode in [0o644, 0o640, 0o604, 0o660] {
        write(&file, &format!("ANTHROPIC_AUTH_TOKEN={SECRET}\n"), mode);
        let err = read_tool_env(&file, Tool::Claude).unwrap_err();
        assert!(err.contains("chmod 600"), "{mode:o}: {err}");
        assert!(!err.contains(SECRET));
    }
    write(&file, &format!("ANTHROPIC_AUTH_TOKEN={SECRET}\n"), 0o400);
    assert!(read_tool_env(&file, Tool::Claude).is_ok());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_bad_tool_env_file_is_an_error_that_shows_no_value() {
    let dir = temp();
    let file = dir.join("tool.env");
    let cases = [
        (format!("A={SECRET} more\n"), "line 1"),
        (format!("A=\"$X{SECRET}\"\n"), "sh expands"),
        (format!("A={SECRET}\nA=2\n"), "given twice"),
        (format!("lower={SECRET}\n"), "line 1"),
        (
            format!("COOR_HOME=/x{SECRET}\n"),
            "COOR_HOME is a coor setting",
        ),
        (format!("CLAUDE_CONFIG_DIR=/x{SECRET}\n"), "TOOL_CONFIG_DIR"),
        (
            format!("CLAUDECODE={SECRET}\n"),
            "marks a running tool session",
        ),
    ];
    for (text, want) in cases {
        write(&file, &text, 0o600);
        let err = read_tool_env(&file, Tool::Claude).unwrap_err();
        assert!(err.contains(want), "{text}: {err}");
        assert!(!err.contains(SECRET), "{err}");
    }
    // grok and agy run on the subscription login: no API key.
    write(&file, &format!("XAI_API_KEY={SECRET}\n"), 0o600);
    for tool in [Tool::Grok, Tool::Agy] {
        let err = read_tool_env(&file, tool).unwrap_err();
        assert!(err.contains("subscription login"), "{err}");
    }
    assert!(read_tool_env(&file, Tool::Claude).is_ok());
    // codex: the sandbox writes only the cargo and sccache folders of the loop.
    for key in ["CARGO_HOME", "SCCACHE_DIR"] {
        write(&file, &format!("{key}=/opt/x\n"), 0o600);
        let err = read_tool_env(&file, Tool::Codex).unwrap_err();
        assert!(err.contains("outside the codex sandbox"), "{err}");
        assert!(read_tool_env(&file, Tool::Claude).is_ok());
    }
    // A missing file and a folder are errors with the key and the path.
    let missing = env(&[(keys::TOOL_ENV_FILE, "no-such.env")]);
    let err = load(&missing, &dir, Tool::Claude).unwrap_err();
    assert_eq!(
        err,
        format!(
            "TOOL_ENV_FILE {}: the file does not exist",
            dir.join("no-such.env").display()
        )
    );
    let folder = env(&[(keys::TOOL_ENV_FILE, dir.to_str().unwrap())]);
    let err = load(&folder, &dir, Tool::Claude).unwrap_err();
    assert!(err.ends_with("it is not a regular file"), "{err}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_focus_file_gives_its_text_and_a_bad_one_is_an_error() {
    let dir = temp();
    let file = dir.join("focus.md");
    write(&file, "\n  Work only on issue 12.\n\n", 0o644);
    let set = env(&[(keys::FOCUS_FILE, file.to_str().unwrap())]);
    let extras = load(&set, &dir, Tool::Codex).unwrap();
    assert_eq!(extras.focus.as_deref(), Some("Work only on issue 12."));
    assert!(extras
        .describe()
        .contains(&format!("focus from {}", file.display())));
    for (text, want) in [
        (" \n\t\n".to_string(), "the file is empty"),
        ("a\u{0}b".to_string(), "control character"),
        (
            "x".repeat(MAX_FOCUS_BYTES as usize + 1),
            "larger than 8192 bytes",
        ),
    ] {
        write(&file, &text, 0o644);
        let err = load(&set, &dir, Tool::Codex).unwrap_err();
        assert!(err.starts_with("FOCUS_FILE "), "{err}");
        assert!(err.contains(want), "{err}");
    }
    std::fs::write(&file, [0xff, 0xfe]).unwrap();
    assert!(read_focus(&file).unwrap_err().contains("cannot read"));
    std::fs::remove_file(&file).unwrap();
    assert!(load(&set, &dir, Tool::Codex)
        .unwrap_err()
        .ends_with("the file does not exist"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_focus_comes_after_the_startup_text_under_the_owner_heading() {
    let text = add_focus("startup text\nRESULT: rules", "Work on the docs.");
    let heading = text.find(FOCUS_HEADING).unwrap();
    assert!(text.starts_with("startup text\nRESULT: rules\n\n"));
    assert!(heading > text.find("RESULT: rules").unwrap());
    assert!(text[heading..].contains("owner of this agent wrote these standing instructions"));
    assert!(text.ends_with("\n\nWork on the docs.\n"), "{text}");
}

#[test]
fn the_init_report_names_each_setting_and_flags_problems() {
    let dir = temp();
    let lines = report(&AgentEnv::default(), &dir, Tool::Claude);
    let shown: Vec<&str> = lines.iter().map(|(l, _)| l.as_str()).collect();
    assert_eq!(
        shown,
        vec![
            "MODEL not set: the default model of claude",
            "TOOL_ENV_FILE not set",
            "FOCUS_FILE not set"
        ]
    );
    assert!(lines.iter().all(|(_, bad)| !bad));
    write(
        &dir.join("tool.env"),
        &format!("ANTHROPIC_AUTH_TOKEN={SECRET}\n"),
        0o600,
    );
    write(&dir.join("focus.md"), "Fix the docs.\n", 0o644);
    let good = env(&[
        (keys::MODEL, "qwen4"),
        (keys::TOOL_ENV_FILE, "tool.env"),
        (keys::FOCUS_FILE, "focus.md"),
    ]);
    let lines = report(&good, &dir, Tool::Claude);
    assert_eq!(lines[0].0, "MODEL qwen4: the model of each claude session");
    assert!(
        lines[1].0.contains("1 variable for the claude environment")
            && lines[1].0.contains("ANTHROPIC_AUTH_TOKEN")
    );
    assert!(lines[2].0.contains("13 bytes of standing instructions"));
    assert!(lines.iter().all(|(l, bad)| !bad && !l.contains(SECRET)));
    // A model that the tool does not take and a missing file are problems.
    let bad = env(&[
        (keys::MODEL, "qwen4"),
        (keys::TOOL_ENV_FILE, "gone.env"),
        (keys::FOCUS_FILE, "gone.md"),
    ]);
    let lines = report(&bad, &dir, Tool::Grok);
    assert!(lines.iter().all(|(_, bad)| *bad), "{lines:?}");
    assert!(lines[0].0.contains("not a Grok model"));
    std::fs::remove_dir_all(dir).unwrap();
}
