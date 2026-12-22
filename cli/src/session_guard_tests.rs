// Unit tests: AGENTS.md permits unwrap, expect and panic in tests.
use super::*;

const SESSION: &str = "/agents/bot/coor";

fn session_env(home: &'static str) -> impl Fn(&str) -> Option<String> {
    move |key: &str| match key {
        ENV_SESSION_HOME => Some(SESSION.to_string()),
        "COOR_HOME" => Some(home.to_string()),
        _ => None,
    }
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_string).collect()
}

/// The subcommands that #399 names as risky are refused in a session.
#[test]
fn the_risky_subcommands_are_refused_with_the_folder_of_the_session() {
    let env = session_env(SESSION);
    for word in [
        "token",
        "admin",
        "login",
        "install",
        "self-update",
        "backup",
        "recovery",
        "update-order",
        "monitor",
        "join",
        "agent",
        "job",
    ] {
        let sub = Subcommand::ALL
            .into_iter()
            .find(|s| s.word() == word)
            .unwrap();
        let why = refusal(sub, &words("issue x --out f"), &env)
            .unwrap_or_else(|| panic!("coor {word} is not refused"));
        assert!(why.contains(&format!("'coor {word}'")), "{why}");
        assert!(why.contains("send, who, lease"), "{why}");
    }
}

/// Each subcommand is either in the round set or refused: a new subcommand
/// is refused until it is added to ROUND.
#[test]
fn each_subcommand_outside_the_round_set_is_refused() {
    let env = session_env(SESSION);
    for sub in Subcommand::ALL {
        let refused = refusal(sub, &[], &env).is_some();
        assert_eq!(refused, !ROUND.contains(&sub), "coor {}", sub.word());
    }
}

#[test]
fn skill_show_is_a_round_command_and_skill_install_is_not() {
    let env = session_env(SESSION);
    assert_eq!(refusal(Subcommand::Skill, &words("show"), &env), None);
    assert!(refusal(Subcommand::Skill, &words("install --force"), &env).is_some());
    assert!(refusal(Subcommand::Skill, &[], &env).is_some());
}

#[test]
fn outside_a_session_nothing_is_refused() {
    let env = |key: &str| (key == "COOR_HOME").then(|| SESSION.to_string());
    for sub in Subcommand::ALL {
        assert_eq!(refusal(sub, &[], &env), None, "coor {}", sub.word());
    }
    let empty = |key: &str| (key == ENV_SESSION_HOME).then(String::new);
    assert_eq!(refusal(Subcommand::Token, &[], &empty), None);
}

/// A different settings folder is not the identity of the agent: a test
/// with its own COOR_HOME, or a job folder, runs as before.
#[test]
fn a_different_settings_folder_is_not_refused() {
    let other = session_env("/tmp/test-home");
    assert_eq!(refusal(Subcommand::Token, &words("list"), &other), None);
    let same = session_env(SESSION);
    assert_eq!(
        refusal(Subcommand::Token, &words("list --home /tmp/x"), &same),
        None
    );
    // --home names the folder of the session: refused.
    assert!(refusal(
        Subcommand::Token,
        &[String::from("list"), format!("--home={SESSION}")],
        &other
    )
    .is_some());
    assert!(refusal(
        Subcommand::Admin,
        &[String::from("--home"), SESSION.to_string()],
        &other
    )
    .is_some());
    // A parser can keep the last --home: each value is checked.
    for args in [
        vec!["issue", "x", "--home", "/tmp/x", "--home", SESSION],
        vec!["issue", "x", "--home=/tmp/x", "--home", SESSION],
        vec!["issue", "x", "--home", SESSION, "--home", "/tmp/x"],
        // An empty --home means COOR_HOME, which is the session folder.
        vec!["issue", "x", "--home", ""],
        vec!["issue", "x", "--home=", "--home", "/tmp/x"],
    ] {
        let args: Vec<String> = args.into_iter().map(str::to_string).collect();
        assert!(
            refusal(Subcommand::Token, &args, &same).is_some(),
            "{args:?}"
        );
    }
    // A --home after `--` is not an option.
    assert!(refusal(Subcommand::Token, &words("list -- --home /tmp/x"), &same).is_some());
    // A leading `~/` in --home expands before comparing with the session folder.
    let tilde_env = |key: &str| match key {
        ENV_SESSION_HOME => Some("/users/a/agents/bot/coor".to_string()),
        "COOR_HOME" => Some("/tmp/other".to_string()),
        "HOME" => Some("/users/a".to_string()),
        _ => None,
    };
    assert!(refusal(
        Subcommand::Token,
        &words("list --home ~/agents/bot/coor"),
        &tilde_env
    )
    .is_some());
}

/// Review of PR 544 (#530): `coor repo` works with the GitHub login, so a
/// session cannot get around the refusal with a different settings folder.
#[test]
fn coor_repo_is_refused_with_any_settings_folder() {
    for home in [SESSION, "/tmp/other"] {
        let env = session_env(home);
        for line in [
            "prune --fork a/b --apply --home /tmp/other",
            "prune --fork a/b --apply --home=/tmp/other",
            "restore --fork a/b --apply --home /tmp/other",
            "prune --fork a/b",
        ] {
            let why = refusal(Subcommand::Repo, &words(line), &env)
                .unwrap_or_else(|| panic!("coor repo {line} is not refused"));
            assert!(why.contains("'coor repo'"), "{why}");
        }
    }
}

/// Without COOR_HOME the default folder (~/.coor) is the folder of the
/// command; the session folder is compared with it.
#[test]
fn the_default_folder_is_compared_too() {
    let env = |key: &str| match key {
        ENV_SESSION_HOME => Some("/h/.coor".to_string()),
        "HOME" => Some("/h".to_string()),
        _ => None,
    };
    assert!(refusal(Subcommand::Login, &[], &env).is_some());
    // No home folder at all: refused (coor cannot prove a different folder).
    let none = |key: &str| (key == ENV_SESSION_HOME).then(|| SESSION.to_string());
    assert!(refusal(Subcommand::Login, &[], &none).is_some());
}

#[cfg(unix)]
#[test]
fn a_link_to_the_session_folder_is_the_same_folder() {
    let dir = std::env::temp_dir().join(format!("coor-guard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let real = dir.join("real");
    std::fs::create_dir_all(&real).unwrap();
    let link = dir.join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let real_text = real.display().to_string();
    let link_text = link.display().to_string();
    let env = move |key: &str| match key {
        ENV_SESSION_HOME => Some(real_text.clone()),
        "COOR_HOME" => Some(link_text.clone()),
        _ => None,
    };
    assert!(refusal(Subcommand::Token, &[], &env).is_some());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// #480: `coor channel` with the folder of the session (the form of the MCP
/// config that `coor wrap` writes) is refused like each other non-round
/// subcommand.
#[test]
fn coor_channel_with_the_folder_of_the_session_is_refused() {
    let env = session_env(SESSION);
    let line = words(&format!("--home {SESSION} --session 42"));
    let why = refusal(Subcommand::Channel, &line, &env).unwrap();
    assert!(why.contains("'coor channel'"), "{why}");
}
