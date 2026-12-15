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
        preflight: &|_| Err(CoorError::Config("bad".into())),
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

/// `--host-label` is checked before the sign-in; a failed write after the
/// join is a line and exit 0. `--keep-token` refuses a token of an other agent.
#[test]
fn a_label_and_a_kept_token_fail_before_the_sign_in() {
    if !isolated_project("join::normal_tests::a_label_and_a_kept_token_fail_before_the_sign_in") {
        return;
    }
    let user = temp();
    let home = user.join("settings");
    let home_text = home.to_string_lossy().into_owned();
    let env = |key: &str| (key == "HOME").then(|| user.to_string_lossy().into_owned());
    let words = |extra: &[&str]| {
        let mut all = vec!["example/repo", "--home", &home_text];
        all.extend_from_slice(extra);
        all.iter().map(|w| w.to_string()).collect::<Vec<_>>()
    };
    let run = |words: &[String], live: &Live| {
        let w: Vec<&str> = words.iter().map(String::as_str).collect();
        join(&w, &env, "", live)
    };
    assert_eq!(
        run(&words(&["--agent", "bot"]), &live(&sign_ok, &no_agent))
            .0
            .unwrap(),
        0
    );
    let path = home.join(crate::settings::CONFIG_FILE);
    let good = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{good}host = {{ label = \"a\" }}\n")).unwrap();
    let before = std::fs::read(&path).unwrap();
    let (code, _, _) = run(&words(&["--host-label", "b"]), &live(&never, &no_agent));
    let err = code.unwrap_err().to_string();
    assert!(
        err.contains("--host-label") && err.contains("nothing changed"),
        "{err}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    // A config.toml that changes after the check: a line, exit code 0.
    std::fs::write(&path, &good).unwrap();
    let spoil = |_: &[String], _: &dyn Fn(&str) -> Option<String>, _: &mut dyn Write| {
        std::fs::write(&path, format!("{good}host = {{ label = \"a\" }}\n")).unwrap();
        Ok(String::new())
    };
    let world = Live {
        doctor: &spoil,
        ..live(&sign_ok, &no_agent)
    };
    let (code, _, diag) = run(&words(&["--agent", "bot", "--host-label", "b"]), &world);
    assert_eq!(code.unwrap(), 0, "{diag}");
    assert!(diag.contains("host label: not set: "), "{diag}");
    // --keep-token with a stored token of an other agent: refused, no write.
    std::fs::write(&path, &good).unwrap();
    let other = Live {
        stored_agent: &|_| Some("gh-9.other".into()),
        ..live(&never, &no_agent)
    };
    let (code, _, _) = run(&words(&["--keep-token"]), &other);
    let err = code.unwrap_err().to_string();
    assert!(err.contains("the stored token is for gh-9.other"), "{err}");
    assert!(!err.contains(TOKEN));
    std::fs::remove_dir_all(user).unwrap();
}

#[test]
fn a_settings_folder_with_a_tilde_is_in_the_home_folder() {
    let user = std::path::Path::new("/u");
    let env = |key: &str| (key == "HOME").then(|| user.to_string_lossy().into_owned());
    let expand = |dir: &str| crate::settings::expand_home(dir, &env);
    assert_eq!(expand("~/x").unwrap(), user.join("x").to_string_lossy());
    assert_eq!(expand("~").unwrap(), user.join("").to_string_lossy());
    assert_eq!(expand("/a/~/b").unwrap(), "/a/~/b");
    assert_eq!(expand("~bob/x").unwrap_err().exit_code(), 2);
    assert!(crate::settings::expand_home("~/x", &|_| None).is_err());
    let two = join(&["a/b", "c/d"], &|_| None, "", &live(&never, &no_agent)).0;
    assert!(two.unwrap_err().to_string().contains("--interactive"));
}
