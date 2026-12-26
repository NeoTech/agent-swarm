//! Tests of `coor agent new` (NeoTech/agent-swarm#497) with no broker: the `--interactive` convention and the state of an access request that waits.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;

use crate::credentials::Token;
use crate::error::CoorError;
use crate::login::Identity;
use crate::prompt_ui::Prompter;
use crate::settings::Settings;

use super::new;
use super::new_args::parse_new;

/// A temp HOME that its drop removes.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Home {
        let dir = std::env::temp_dir().join(format!("coor-new-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Home(std::fs::canonicalize(dir).unwrap())
    }

    fn env(&self) -> impl Fn(&str) -> Option<String> + '_ {
        move |key: &str| (key == "HOME").then(|| self.0.display().to_string())
    }

    fn root(&self) -> PathBuf {
        self.0.join("agents/bot")
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn no_sign_in(
    _: &Settings,
    _: Option<String>,
    _: Option<String>,
    _: Option<Token>,
    _: &mut dyn std::io::Write,
) -> Result<Identity, CoorError> {
    panic!("no sign-in in this test")
}

#[cfg(unix)]
fn waits(
    _: &Settings,
    alias: Option<String>,
    role: Option<String>,
    _: Option<Token>,
    _: &mut dyn std::io::Write,
) -> Result<Identity, CoorError> {
    assert_eq!(alias.as_deref(), Some("bot"));
    assert_eq!(
        role.as_deref(),
        Some("worker"),
        "the default role of coor join"
    );
    Err(CoorError::Refused {
        status: 202,
        code: "access_pending".into(),
        message: "access request recorded for someone (worker), no token".into(),
    })
}

const BROKER: [&str; 4] = ["--worker-url", "https://broker.test", "--channel", "o/repo"];

fn words(items: &[&str]) -> Vec<String> {
    items
        .iter()
        .chain(BROKER.iter())
        .map(|s| s.to_string())
        .collect()
}

/// Run with `--interactive` and the answers of `input`. Gives the exit
/// code, the questions and the report.
/// The questions go to the output of the command, as the report does.
fn ask(home: &Home, flags: &[&str], input: &str) -> (Result<u8, CoorError>, String, String) {
    let args = parse_new(&words(flags)).unwrap();
    let (mut input, mut out) = (input.as_bytes(), Vec::new());
    let mut prompter = Prompter::new(&mut input);
    let code = new::run(
        &args,
        &home.env(),
        &mut std::io::empty(),
        &mut out,
        &mut Vec::new(),
        Some(&mut prompter),
        &no_sign_in,
    );
    let out = String::from_utf8(out).unwrap();
    (code, out.clone(), out)
}

/// #676: Windows has headless agents only, so there is no question about the
/// kind, and `--mode wrap` is refused before a write.
#[cfg(windows)]
#[test]
fn windows_takes_headless_with_no_question_and_refuses_wrap() {
    let home = Home::new("windows");
    let flags = ["bot", "--interactive", "--tool", "codex"];
    let (code, shown, _) = ask(&home, &flags, "no\n");
    assert_eq!(code.unwrap(), 1, "{shown}");
    assert!(!shown.contains("Kind of agent"), "{shown}");
    assert!(shown.contains("headless"), "{shown}");
    let flags = ["bot", "--interactive", "--mode", "wrap"];
    let (code, _, _) = ask(&home, &flags, "");
    let err = code.unwrap_err().to_string();
    assert!(err.contains("not supported on Windows"), "{err}");
    assert!(!home.root().exists());
}

#[cfg(unix)]
#[test]
fn interactive_asks_only_for_the_missing_values_and_no_writes_nothing() {
    let home = Home::new("ask");
    let file = home.0.join("issued");
    let flags = [
        "bot",
        "--interactive",
        "--tool",
        "codex",
        "--token-file",
        file.to_str().unwrap(),
    ];
    let (code, shown, out) = ask(&home, &flags, "wrap\nboss web-console:ann\nno\n");
    assert_eq!(code.unwrap(), 1);
    assert!(shown.contains("Kind of agent [wrap|headless]"), "{shown}");
    assert!(shown.contains("Senders whose direct messages"), "{shown}");
    assert!(
        !shown.contains("Tool of the agent"),
        "the flag gave it: {shown}"
    );
    assert!(!shown.contains("Channel of the agent"), "{shown}");
    // The summary names the token source, never a token.
    assert!(
        shown.contains(&format!("the file {}", file.display())),
        "{shown}"
    );
    assert!(shown.contains("boss web-console:ann"), "{shown}");
    assert!(out.contains("not confirmed; nothing changed"), "{out}");
    assert!(!home.root().exists(), "no answer yes: no folder");
    assert!(!home.0.join("agents").exists());
}

#[test]
fn without_interactive_a_missing_value_names_its_flag() {
    let home = Home::new("flag");
    let run = |flags: &[&str]| {
        let args = parse_new(&words(flags)).unwrap();
        new::run(
            &args,
            &home.env(),
            &mut std::io::empty(),
            &mut Vec::new(),
            &mut Vec::new(),
            None,
            &no_sign_in,
        )
        .unwrap_err()
        .to_string()
    };
    let err = run(&["bot", "--tool", "codex"]);
    assert!(
        err.contains("--mode wrap|headless") && err.contains("--interactive"),
        "{err}"
    );
    let err = run(&["bot", "--mode", "headless"]);
    assert!(err.contains("--tool claude|codex|grok|agy"), "{err}");
    assert!(!home.root().exists());
}

// Unix only: `--mode wrap` is refused on Windows.
#[cfg(unix)]
#[test]
fn an_access_request_that_waits_leaves_the_folder_and_config_and_a_next_step() {
    let home = Home::new("waits");
    let work = home.0.join("work");
    std::fs::create_dir(&work).unwrap();
    let flags = [
        "bot",
        "--mode",
        "wrap",
        "--tool",
        "codex",
        "--workdir",
        work.to_str().unwrap(),
        "--direct-from",
        "boss",
    ];
    let args = parse_new(&words(&flags)).unwrap();
    let mut out = Vec::new();
    let code = new::run(
        &args,
        &home.env(),
        &mut std::io::empty(),
        &mut out,
        &mut Vec::new(),
        None,
        &waits,
    )
    .unwrap();
    let out = String::from_utf8(out).unwrap();
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("access request recorded"), "{out}");
    assert!(
        out.contains("run the same coor agent new command again"),
        "{out}"
    );
    let coor = home.root().join("coor");
    assert_mode(&coor, 0o700);
    let text = std::fs::read_to_string(coor.join("config.toml")).unwrap();
    let table: toml::Table = toml::from_str(&text).unwrap();
    assert_eq!(table["worker_url"].as_str(), Some("https://broker.test"));
    assert_eq!(table["channel"].as_str(), Some("o/repo"));
    assert!(table.get("agent_id").is_none(), "{text}");
    assert_eq!(table["wrap"]["direct_from"][0].as_str(), Some("boss"));
    assert!(!coor.join("credentials").exists());
    // The next run continues: the broker comes from config.toml.
    assert_eq!(
        super::broker::read_config(&coor)
            .unwrap()
            .unwrap()
            .channel
            .as_str(),
        "o/repo"
    );
    // wrap.env marks the mode: a run with only the name signs in again.
    assert!(home.root().join("wrap.env").is_file());
    let again = parse_new(&["bot".to_string()]).unwrap();
    let mut out = Vec::new();
    let code = new::run(
        &again,
        &home.env(),
        &mut std::io::empty(),
        &mut out,
        &mut Vec::new(),
        None,
        &waits,
    );
    let out = String::from_utf8(out).unwrap();
    assert_eq!(code.unwrap(), 1, "{out}");
    assert!(out.contains("access request recorded"), "{out}");
}

#[cfg(unix)]
fn assert_mode(path: &std::path::Path, want: u32) {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, want, "{}", path.display());
}
