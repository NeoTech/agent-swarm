//! Tests of the agent_id that `coor login` writes (#424), with a loopback mock of the broker (RFC 9112); no user settings are used.

use super::*;
use crate::issued::tests::{broker, new_token};
use crate::login::Identity;
use crate::settings::{self, Overrides, Settings};
use serde_json::json;

fn temp() -> std::path::PathBuf {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).unwrap();
    let name: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    std::env::temp_dir().join(format!("coor-login-config-{name}"))
}

fn config(home: &Path) -> String {
    std::fs::read_to_string(home.join(CONFIG_FILE)).unwrap()
}

#[test]
fn an_empty_folder_gets_worker_url_channel_and_agent_id() {
    let home = temp();
    std::fs::create_dir_all(&home).unwrap();
    let done = record(
        &home,
        Some("https://broker.example"),
        "example/repo",
        "gh-7.tank",
    )
    .unwrap();
    assert_eq!(
        done,
        Recorded::Written(vec!["worker_url", "channel", "agent_id"])
    );
    assert_eq!(
        config(&home),
        "worker_url = \"https://broker.example\"\nchannel = \"example/repo\"\nagent_id = \"gh-7.tank\"\n"
    );
    // A second login with the same id changes nothing.
    let again = record(
        &home,
        Some("https://broker.example"),
        "example/repo",
        "gh-7.tank",
    );
    assert_eq!(again.unwrap(), Recorded::Unchanged);
    std::fs::remove_dir_all(home).unwrap();
}

/// The issue case: `worker_url` and `channel` are set, `agent_id` is not.
/// Only `agent_id` is added; each other line and table stays.
#[test]
fn a_folder_without_agent_id_keeps_its_lines_and_tables() {
    let home = temp();
    std::fs::create_dir_all(&home).unwrap();
    let before = "# my settings\nworker_url = \"https://file.example\"\nchannel = \"file/repo\"\ngroups = [\"worker\"]\n\n[host]\nreport = false\n";
    std::fs::write(home.join(CONFIG_FILE), before).unwrap();
    let done = record(&home, Some("https://other.example"), "other/repo", "gh-7").unwrap();
    assert_eq!(done, Recorded::Written(vec!["agent_id"]));
    let after = config(&home);
    assert_eq!(after, format!("agent_id = \"gh-7\"\n{before}"));
    let env = |key: &str| (key == "COOR_HOME").then(|| home.to_string_lossy().into_owned());
    let loaded = settings::load(&Overrides::default(), &env).unwrap();
    assert_eq!(loaded.agent_id.as_deref(), Some("gh-7"));
    assert_eq!(loaded.channel.as_str(), "file/repo");
    assert_eq!(loaded.groups, ["worker"]);
    std::fs::remove_dir_all(home).unwrap();
}

/// A different agent_id stays, and the report names both ids (the issue:
/// "unless one is already set to a different id (then warn)").
#[test]
fn a_different_agent_id_stays_and_gives_a_warning() {
    let home = temp();
    std::fs::create_dir_all(&home).unwrap();
    let before =
        "worker_url = \"https://a.example\"\nchannel = \"a/b\"\nagent_id = \"gh-1.other\"\n";
    std::fs::write(home.join(CONFIG_FILE), before).unwrap();
    let result = record(&home, None, "a/b", "gh-2.tank");
    assert_eq!(
        result.as_ref().unwrap(),
        &Recorded::Kept("gh-1.other".into())
    );
    assert_eq!(config(&home), before);
    let (line, warning) = report(&home, "gh-2.tank", result);
    assert_eq!(line, "");
    let warning = warning.unwrap();
    assert!(warning.contains("has agent_id gh-1.other"), "{warning}");
    assert!(
        warning.contains("set agent_id = \"gh-2.tank\""),
        "{warning}"
    );
    std::fs::remove_dir_all(home).unwrap();
}

/// A file that coor cannot change safely is not changed: the login keeps its
/// credential and prints the line to set by hand.
#[test]
fn a_bad_or_linked_file_is_not_changed_and_gives_the_line_to_set() {
    let home = temp();
    std::fs::create_dir_all(&home).unwrap();
    for bad in ["worker_url = [\n", "agent_id = 7\n"] {
        std::fs::write(home.join(CONFIG_FILE), bad).unwrap();
        let result = record(&home, None, "a/b", "gh-2");
        assert!(result.is_err(), "{bad}");
        assert_eq!(config(&home), bad);
        let (line, warning) = report(&home, "gh-2", result);
        assert_eq!(line, "");
        assert!(warning.unwrap().contains("set agent_id = \"gh-2\""));
    }
    #[cfg(unix)]
    {
        let target = home.join("real.toml");
        std::fs::write(&target, "channel = \"a/b\"\n").unwrap();
        std::fs::remove_file(home.join(CONFIG_FILE)).unwrap();
        std::os::unix::fs::symlink(&target, home.join(CONFIG_FILE)).unwrap();
        assert!(record(&home, None, "a/b", "gh-2").is_err());
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "channel = \"a/b\"\n"
        );
    }
    std::fs::remove_dir_all(home).unwrap();
}

/// The done-means test of #424: a login into an empty `--home` with
/// `--worker-url` gives a folder that `coor doctor` accepts with the id set.
/// The sign-in itself (GitHub device flow) and the HTTPS check of `run` are
/// not run: `finish` gets the identity that the broker exchange returns, over
/// a plain-HTTP loopback broker.
#[test]
fn a_login_into_an_empty_home_gives_a_folder_that_doctor_accepts() {
    let token = new_token();
    let agent = "gh-424.fresh";
    let (base, server) = broker(vec![
        (
            200,
            json!({"ok": true, "service": "coor", "protocol": crate::PROTOCOL_VERSION, "version": crate::VERSION}).to_string(),
        ),
        (200, json!({"agent": agent, "role": "worker"}).to_string()),
        (404, json!({"error": {"code": "not_found", "message": "no notes"}}).to_string()),
    ]);
    let home = temp();
    let home_text = home.to_string_lossy().into_owned();
    // `coor login --home <empty> --worker-url <url> --channel example/repo`.
    let flags = Overrides {
        home: Some(home_text.clone()),
        worker_url: Some(base.clone()),
        channel: Some("example/repo".into()),
        agent_id: None,
    };
    let no_env = |_: &str| None;
    let settings: Settings = settings::load(&flags, &no_env).unwrap();
    assert!(!home.exists());
    crate::issued::track(&settings.endpoint, &settings.channel, &token);
    let identity = Identity {
        agent: agent.into(),
        role: "worker".into(),
        token: token.clone(),
    };
    let mut diag = Vec::new();
    // The same lookup of the broker address as `login::run`.
    let worker = crate::login::login_worker(flags.worker_url.clone(), &no_env);
    let saved =
        crate::login::finish(&settings, worker.as_deref(), false, &identity, &mut diag).unwrap();
    drop(identity);
    assert!(saved.starts_with(&format!(
        "Saved the channel credential for {agent} (worker).\n"
    )));
    assert!(
        saved.contains("Wrote worker_url, channel, agent_id to "),
        "{saved}"
    );
    assert!(diag.is_empty(), "{}", String::from_utf8_lossy(&diag));
    assert!(!config(&home).contains(&token.authorization()[7..]));

    // `coor doctor --home <folder>` with no other option and no environment.
    let mut diag = Vec::new();
    let checked = crate::doctor::run(&["--home".into(), home_text], &no_env, &mut diag).unwrap();
    let diag = String::from_utf8(diag).unwrap();
    assert_eq!(
        checked,
        format!(
            "settings=ok\ncredentials=ok\nbroker=ok\nprotocol={}\nrole=worker\n",
            crate::PROTOCOL_VERSION
        )
    );
    // No agent_id warning: the id of the folder is the id of the token.
    assert!(!diag.contains("agent_id"), "{diag}");
    let env = |key: &str| (key == "COOR_HOME").then(|| home.to_string_lossy().into_owned());
    let loaded = settings::load(&Overrides::default(), &env).unwrap();
    assert_eq!(loaded.agent_id.as_deref(), Some(agent));
    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("GET /health "), "{}", requests[0]);
    assert!(requests[1].starts_with("GET /v1/channels/example/repo/identity "));
    std::fs::remove_dir_all(home).unwrap();
}

/// A console login writes no agent_id: a console session is not an agent.
#[test]
fn a_console_login_does_not_write_config() {
    let token = new_token();
    // No broker listens: the stored token is not revoked, so no request is made.
    let mut settings = crate::issued::tests::settings("http://127.0.0.1:9");
    settings.agent_id = None;
    crate::issued::track(&settings.endpoint, &settings.channel, &token);
    let identity = Identity {
        agent: "gh-9".into(),
        role: "console".into(),
        token,
    };
    let saved = crate::login::finish(
        &settings,
        Some("http://127.0.0.1:9"),
        true,
        &identity,
        &mut Vec::new(),
    )
    .unwrap();
    drop(identity);
    assert_eq!(saved, "Saved the channel credential for gh-9 (console).\n");
    assert!(!settings.home.join(CONFIG_FILE).exists());
    std::fs::remove_dir_all(&settings.home).unwrap();
}

/// A file that an editor saved with a byte order mark still gets agent_id:
/// the mark is dropped, as the new keys go first.
#[test]
fn a_file_with_a_byte_order_mark_gets_agent_id() {
    let home = temp();
    std::fs::create_dir_all(&home).unwrap();
    let body = "worker_url = \"https://a.example\"\nchannel = \"a/b\"\n";
    std::fs::write(home.join(CONFIG_FILE), format!("\u{FEFF}{body}")).unwrap();
    let done = record(&home, None, "a/b", "gh-3").unwrap();
    assert_eq!(done, Recorded::Written(vec!["agent_id"]));
    assert_eq!(config(&home), format!("agent_id = \"gh-3\"\n{body}"));
    std::fs::remove_dir_all(home).unwrap();
}

/// A file with a different `worker_url` keeps it, and the login warns: each
/// command without `--worker-url` uses the file value.
#[test]
fn a_different_worker_url_stays_and_gives_a_warning() {
    let home = temp();
    std::fs::create_dir_all(&home).unwrap();
    let before = "worker_url = \"https://file.example\"\nchannel = \"a/b\"\n";
    std::fs::write(home.join(CONFIG_FILE), before).unwrap();
    record(&home, Some("https://login.example"), "a/b", "gh-3").unwrap();
    assert!(config(&home).ends_with(before));
    let warning = other_worker(&home, Some("https://login.example")).unwrap();
    assert!(
        warning.contains("has worker_url https://file.example"),
        "{warning}"
    );
    assert!(
        warning.contains("this login used https://login.example"),
        "{warning}"
    );
    assert_eq!(other_worker(&home, Some("https://file.example")), None);
    assert_eq!(other_worker(&home, None), None);
    std::fs::remove_dir_all(home).unwrap();
}

/// The broker address that `coor login` passes to `finish`: the option, then
/// `COOR_WORKER_URL`; an empty value is none.
#[test]
fn the_login_worker_is_the_option_then_the_environment() {
    use crate::login::login_worker;
    let env = |key: &str| (key == "COOR_WORKER_URL").then(|| "https://env.example".to_string());
    let none = |_: &str| None;
    let flag = Some("https://flag.example".to_string());
    assert_eq!(
        login_worker(flag.clone(), &env).as_deref(),
        Some("https://flag.example")
    );
    assert_eq!(
        login_worker(None, &env).as_deref(),
        Some("https://env.example")
    );
    assert_eq!(login_worker(None, &none), None);
    assert_eq!(login_worker(Some(" ".into()), &none), None);
}
