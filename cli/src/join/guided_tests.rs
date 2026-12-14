//! Tests of `coor join --interactive` and of the check lines of the normal join (NeoTech/agent-swarm#496): in-memory answers, a fake sign-in and fake probes; scratch folders only, no broker and no GitHub.

use serde_json::{json, Value};

use super::checks::Probe;
use super::tests::{isolated_project, temp};
use super::*;
use crate::endpoint::Endpoint;

pub(super) const TOKEN: &str = "fake-token-496-not-for-output";

pub(super) fn coor_toml(_: &str) -> Result<Option<String>, CoorError> {
    Ok(Some("worker_url = \"https://broker.example\"\n".into()))
}

pub(super) fn doctor_ok(
    _: &[String],
    _: &dyn Fn(&str) -> Option<String>,
    _: &mut dyn Write,
) -> Result<String, CoorError> {
    Ok("broker ok\ntoken ok\n".into())
}

pub(super) fn no_notes(
    _: &[String],
    _: &dyn Fn(&str) -> Option<String>,
    _: &mut dyn Write,
) -> String {
    String::new()
}

pub(super) fn health(_: &Endpoint) -> Result<Value, CoorError> {
    Ok(json!({"version": "999.0.0"}))
}

pub(super) fn preflight(_: &std::path::Path) -> Result<crate::preflight::Outcome, CoorError> {
    Ok(crate::preflight::Outcome::Ready(
        crate::preflight::Level::Full,
    ))
}

pub(super) fn signed(
    _: &settings::Settings,
    alias: Option<String>,
    role: Option<String>,
) -> login::Identity {
    login::Identity {
        agent: format!("gh-7.{}", alias.unwrap_or_else(|| "x".into())),
        role: role.unwrap_or_else(|| "worker".into()),
        token: crate::credentials::Token::new(TOKEN).unwrap(),
    }
}

pub(super) type Signed = Result<login::Identity, CoorError>;

pub(super) fn sign_ok(
    s: &settings::Settings,
    alias: Option<String>,
    role: Option<String>,
    _: Option<crate::credentials::Token>,
    _: &mut dyn Write,
) -> Signed {
    Ok(signed(s, alias, role))
}

pub(super) fn never(
    _: &settings::Settings,
    _: Option<String>,
    _: Option<String>,
    _: Option<crate::credentials::Token>,
    _: &mut dyn Write,
) -> Signed {
    panic!("no sign-in expected")
}

pub(super) fn waits(
    _: &settings::Settings,
    _: Option<String>,
    _: Option<String>,
    _: Option<crate::credentials::Token>,
    _: &mut dyn Write,
) -> Signed {
    Err(CoorError::Refused {
        status: 202,
        code: "access_pending".into(),
        message: "access request recorded for ann (reader), no token".into(),
    })
}

pub(super) fn no_agent(
    _: &str,
    _: &dyn Fn(&str) -> Option<String>,
    _: &mut crate::prompt_ui::Prompter,
    _: &mut dyn Write,
    _: &mut dyn Write,
) -> Result<u8, CoorError> {
    panic!("no hand-over expected")
}

/// The fake world: GitHub gives `.coor.toml`, each probe answers.
pub(super) fn live<'a>(sign_in: flow::SignIn<'a>, new_agent: flow::NewAgent<'a>) -> Live<'a> {
    Live {
        fetch: &coor_toml,
        sign_in,
        doctor: &doctor_ok,
        notes: &no_notes,
        stored_agent: &|_| None,
        probe: Probe {
            health: &health,
            preflight: &preflight,
            machine: &|| None,
        },
        terminal: true,
        new_agent,
    }
}

/// Run join with `words` and the answers of `input`: exit code, stdout, stderr.
pub(super) fn join(
    words: &[&str],
    env: &dyn Fn(&str) -> Option<String>,
    input: &str,
    live: &Live,
) -> (Result<u8, CoorError>, String, String) {
    let words: Vec<String> = words.iter().map(|w| w.to_string()).collect();
    let mut input = input.as_bytes();
    let (mut out, mut diag) = (Vec::new(), Vec::new());
    let code = run_with(&words, env, (&mut input, &mut out, &mut diag), live);
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
    (code, text(out), text(diag))
}

#[test]
fn interactive_asks_only_the_missing_values_and_no_writes_nothing() {
    let user = temp();
    let home = user.join("settings");
    let env = |key: &str| (key == "HOME").then(|| user.to_string_lossy().into_owned());
    let answers = format!(
        "Bad Repo\nexample/repo\n{}\nbot-1\nHost.Name\n\nno\n",
        home.display()
    );
    let (code, out, diag) = join(
        &[
            "--interactive",
            "--worker-url",
            "https://broker.example",
            "--role",
            "worker",
        ],
        &env,
        &answers,
        &live(&never, &no_agent),
    );
    assert_eq!(code.unwrap(), 1, "{out}");
    for asked in [
        "Repository of the team",
        "Settings folder",
        "Agent name suffix",
        "Host label (--host-label",
    ] {
        assert!(out.contains(asked), "{asked}: {out}");
    }
    assert!(!out.contains("Role limit"), "the flag gave it: {out}");
    assert!(out.contains("type owner/repo"), "{out}");
    assert!(out.contains("tools: found"), "{out}");
    assert!(out.contains("run coor self-update --to v999.0.0"), "{out}");
    assert!(
        out.contains("GitHub sign-in (agent name suffix bot-1, role worker)"),
        "{out}"
    );
    assert!(out.contains("no change"), "{out}");
    assert!(
        out.contains("join: not confirmed; nothing changed"),
        "{out}"
    );
    assert!(!out.contains(TOKEN) && !diag.contains(TOKEN));
    assert!(!home.exists(), "nothing is written");
    std::fs::remove_dir_all(user).unwrap();
}

#[test]
fn interactive_with_no_terminal_is_a_clean_error_and_reads_nothing() {
    let mut world = live(&never, &no_agent);
    world.terminal = false;
    let (code, out, _) = join(
        &["example/repo", "--interactive"],
        &|_| None,
        "yes\n",
        &world,
    );
    let err = code.unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert!(
        err.to_string()
            .contains("coor join --interactive needs a terminal"),
        "{err}"
    );
    assert!(out.is_empty());
}

#[test]
fn an_access_request_that_waits_is_a_state_and_a_second_run_continues() {
    if !isolated_project(
        "join::guided_tests::an_access_request_that_waits_is_a_state_and_a_second_run_continues",
    ) {
        return;
    }
    let user = temp();
    let home = user.join("settings").to_string_lossy().into_owned();
    let env = |key: &str| (key == "HOME").then(|| user.to_string_lossy().into_owned());
    let words = [
        "example/repo",
        "--interactive",
        "--home",
        &home,
        "--agent",
        "bot",
        "--role",
        "reader",
        "--host-label",
        "lab-1",
    ];
    let (code, out, _) = join(&words, &env, "yes\n", &live(&waits, &no_agent));
    assert_eq!(code.unwrap(), 1, "{out}");
    assert!(
        out.contains("join: access request recorded for ann"),
        "{out}"
    );
    assert!(
        out.contains("waits for an admin") && out.contains("run the same coor join command again"),
        "{out}"
    );
    assert!(!std::path::Path::new(&home).join("config.toml").exists());
    // The normal join keeps its error and exit code 1.
    let (code, _, _) = join(&words[..1], &env, "", &live(&waits, &no_agent));
    assert_eq!(code.unwrap_err().exit_code(), 1);
    // After the approval the same command signs in and continues.
    let (code, out, _) = join(&words, &env, "yes\n\n", &live(&sign_ok, &no_agent));
    assert_eq!(code.unwrap(), 0, "{out}");
    assert!(
        out.contains("Connected to example/repo as gh-7.bot (reader)"),
        "{out}"
    );
    assert!(
        out.contains("host label: set lab-1") && out.contains("preflight: READY full"),
        "{out}"
    );
    assert!(out.contains("doctor: broker ok\ndoctor: token ok"), "{out}");
    // Windows has no coor agent new: the line names where it runs.
    let next = if cfg!(windows) {
        "next: coor agent new <name> --mode wrap|headless (on Linux, macOS or WSL)\n"
    } else {
        "next: coor agent new <name> --mode wrap|headless\n"
    };
    assert!(out.ends_with(next), "{out}");
    assert!(!out.contains(TOKEN));
    std::fs::remove_dir_all(user).unwrap();
}

/// The hand-over: `coor agent new --interactive` reads the next answers
/// from the same prompter. A stored token is kept with "no".
#[test]
#[cfg(unix)]
fn the_first_agent_is_asked_with_the_same_input() {
    if !isolated_project("join::guided_tests::the_first_agent_is_asked_with_the_same_input") {
        return;
    }
    let user = temp();
    let home = user.join("settings");
    let home_text = home.to_string_lossy().into_owned();
    let env = |key: &str| match key {
        "HOME" => Some(user.to_string_lossy().into_owned()),
        "COOR_HOME" => Some(home_text.clone()),
        _ => None,
    };
    let (code, _, _) = join(
        &["example/repo", "--agent", "me", "--home", &home_text],
        &env,
        "",
        &live(&sign_ok, &no_agent),
    );
    assert_eq!(code.unwrap(), 0);
    let answers = "\nno\n\nyes\nbot\nwrap\ncodex\n\nno\n";
    let (code, out, _) = join(
        &["example/repo", "--interactive"],
        &env,
        answers,
        &live(&never, &crate::agent::new_interactive),
    );
    assert_eq!(code.unwrap(), 1, "agent new was not confirmed: {out}");
    assert!(
        out.contains("settings: a token of this channel is stored"),
        "{out}"
    );
    assert!(out.contains("the stored token; no sign-in"), "{out}");
    assert!(out.contains("(stored token)"), "{out}");
    for asked in [
        "Name of the first agent",
        "Kind of agent",
        "Tool of the agent",
        "coor agent new bot:",
    ] {
        assert!(out.contains(asked), "{asked}: {out}");
    }
    assert!(
        out.contains("agent bot: not confirmed; nothing changed"),
        "{out}"
    );
    assert!(!user.join("agents/bot").exists());
    assert!(!out.contains(TOKEN));
    std::fs::remove_dir_all(user).unwrap();
}
