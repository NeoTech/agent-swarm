//! Tests of the normal `coor join` of NeoTech/agent-swarm#496: stdout and the exit code stay, the check lines go to stderr, `--host-label` and `--keep-token`; fakes of guided_tests.rs, scratch folders only.

use super::checks::Probe;
use super::guided_tests::{health, join, live, never, no_agent, preflight, sign_ok, TOKEN};
use super::tests::{isolated_project, temp};
use super::*;

#[test]
fn without_interactive_a_missing_repository_names_the_flag() {
    let (code, _, _) = join(&[], &|_| None, "", &live(&never, &no_agent));
    let err = code.unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert!(
        err.to_string().contains("--interactive asks for it"),
        "{err}"
    );
    let help = join(&["--help"], &|_| None, "", &live(&never, &no_agent)).1;
    assert!(
        help.contains("--interactive") && help.contains("--host-label"),
        "{help}"
    );
}

#[test]
fn the_normal_join_keeps_its_stdout_and_puts_the_checks_on_stderr() {
    if !isolated_project(
        "join::normal_tests::the_normal_join_keeps_its_stdout_and_puts_the_checks_on_stderr",
    ) {
        return;
    }
    let user = temp();
    let home = user.join("settings");
    let env = |key: &str| (key == "HOME").then(|| user.to_string_lossy().into_owned());
    let failing = Probe {
        health: &|_| Err(CoorError::BrokerUnreachable("down".into())),
        preflight: &|_, _| Err(CoorError::Config("bad".into())),
        machine: &|| None,
    };
    let world = Live {
        probe: failing,
        ..live(&sign_ok, &no_agent)
    };
    let home_text = home.to_string_lossy().into_owned();
    let (code, out, diag) = join(
        &["example/repo", "--agent", "bot", "--home", &home_text],
        &env,
        "",
        &world,
    );
    assert_eq!(code.unwrap(), 0, "{diag}");
    assert_eq!(
        out,
        "Connected to example/repo as gh-7.bot (worker). Agents: run coor monitor.\n"
    );
    let lines: Vec<&str> = diag.lines().map(|l| l.split(':').next().unwrap()).collect();
    assert_eq!(
        lines,
        ["tools", "version", "host label", "preflight", "next"],
        "{diag}"
    );
    assert!(diag.contains("next: coor agent new <name> --mode wrap|headless"));
    assert!(!out.contains(TOKEN) && !diag.contains(TOKEN));
    // --host-label writes [host] label; the rest of config.toml stays.
    let (code, _, diag) = join(
        &[
            "example/repo",
            "--agent",
            "bot",
            "--home",
            &home_text,
            "--host-label",
            "lab-1",
        ],
        &env,
        "",
        &world,
    );
    assert_eq!(code.unwrap(), 0, "{diag}");
    let config = config::read(&home).unwrap().unwrap();
    assert!(
        config.contains("agent_id = \"gh-7.bot\"")
            && config.ends_with("[host]\nlabel = \"lab-1\"\n"),
        "{config}"
    );
    assert!(
        diag.contains("host label: lab-1 (from [host] label"),
        "{diag}"
    );
    // --keep-token: the stored token, no sign-in.
    let kept = Live {
        probe: Probe {
            health: &health,
            preflight: &preflight,
            machine: &|| None,
        },
        ..live(&never, &no_agent)
    };
    let (code, out, _) = join(
        &["example/repo", "--keep-token", "--home", &home_text],
        &env,
        "",
        &kept,
    );
    assert_eq!(code.unwrap(), 0);
    assert!(
        out.starts_with("Connected to example/repo as gh-7.bot (stored token)."),
        "{out}"
    );
    let other = user.join("empty").to_string_lossy().into_owned();
    let (code, _, _) = join(
        &["example/repo", "--keep-token", "--home", &other],
        &env,
        "",
        &kept,
    );
    assert!(code.unwrap_err().to_string().contains("--keep-token needs"));
    std::fs::remove_dir_all(user).unwrap();
}
