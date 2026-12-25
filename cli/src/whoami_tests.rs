//! Tests of `coor whoami` (#424) against a loopback mock of the broker (RFC 9112); no user settings are used.

use super::*;
use crate::issued::tests::{broker, new_token};
use serde_json::json;
use std::path::{Path, PathBuf};

/// A new settings folder with config.toml and, when `token` is set, a stored credential.
fn folder(config: &str, token: Option<&crate::credentials::Token>) -> PathBuf {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).unwrap();
    let name: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    let home = std::env::temp_dir().join(format!("coor-whoami-{name}"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join(settings::CONFIG_FILE), config).unwrap();
    if let Some(token) = token {
        let channel = crate::channel::Channel::parse("example/repo").unwrap();
        let table: toml::Table = toml::from_str(config).unwrap();
        let base = table["worker_url"].as_str().unwrap();
        let endpoint = crate::endpoint::Endpoint::parse(base).unwrap();
        credentials::store_channel(&home, &channel, &endpoint, token).unwrap();
    }
    home
}

fn config(base: &str, agent: Option<&str>) -> String {
    let mut text = format!("worker_url = \"{base}\"\nchannel = \"example/repo\"\n");
    if let Some(agent) = agent {
        text.push_str(&format!("agent_id = \"{agent}\"\n"));
    }
    text
}

fn whoami(home: &Path, extra: &[&str]) -> (Result<String, CoorError>, String) {
    let mut args = vec!["--home".to_string(), home.to_string_lossy().into_owned()];
    args.extend(extra.iter().map(|word| word.to_string()));
    let mut diag = Vec::new();
    let result = run(&args, &|_| None, &mut diag);
    (result, String::from_utf8(diag).unwrap())
}

fn identity(agent: &str, role: &str) -> (u16, String) {
    (200, json!({"agent": agent, "role": role}).to_string())
}

#[test]
fn prints_the_agent_channel_role_and_folder_and_never_the_token() {
    let token = new_token();
    let (base, server) = broker(vec![
        identity("gh-7.tank", "worker"),
        identity("gh-7.tank", "worker"),
    ]);
    let home = folder(&config(&base, Some("gh-7.tank")), Some(&token));
    let (result, diag) = whoami(&home, &[]);
    let text = result.unwrap();
    assert_eq!(
        text,
        format!(
            "agent_id=gh-7.tank\nchannel=example/repo\nrole=worker\nhome={}\n",
            home.display()
        )
    );
    assert_eq!(diag, "");
    let (json, _) = whoami(&home, &["--json"]);
    let value: serde_json::Value = serde_json::from_str(&json.unwrap()).unwrap();
    assert_eq!(value["agent_id"], "gh-7.tank");
    assert_eq!(value["role"], "worker");
    assert_eq!(value["channel"], "example/repo");
    let secret = &token.authorization()[7..];
    assert!(!text.contains(secret) && !value.to_string().contains(secret));
    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("GET /v1/channels/example/repo/identity "));
    std::fs::remove_dir_all(home).unwrap();
}

/// The issue case: config.toml has no agent_id. whoami still names the id
/// (from the token) and says how to write it.
#[test]
fn an_unset_agent_id_comes_from_the_token_with_the_fix() {
    let token = new_token();
    let (base, server) = broker(vec![identity("gh-7.tank-fresh", "worker")]);
    let home = folder(&config(&base, None), Some(&token));
    let (result, diag) = whoami(&home, &[]);
    assert!(result.unwrap().starts_with("agent_id=gh-7.tank-fresh\n"));
    assert!(diag.contains("agent_id is not set"), "{diag}");
    assert!(diag.contains("Run coor login again"), "{diag}");
    server.join().unwrap();
    std::fs::remove_dir_all(home).unwrap();
}

/// A different agent_id: the broker uses the id of the token, so whoami
/// prints that id and names both.
#[test]
fn a_different_agent_id_prints_the_token_id_and_warns() {
    let token = new_token();
    let (base, server) = broker(vec![
        identity("gh-7.tank", "sender"),
        identity("gh-7.tank", "sender"),
        identity("gh-7.tank", "sender"),
    ]);
    let home = folder(&config(&base, Some("other")), Some(&token));
    let (result, diag) = whoami(&home, &[]);
    let text = result.unwrap();
    assert!(text.starts_with("agent_id=gh-7.tank\n"), "{text}");
    assert!(text.contains("role=sender\n"));
    assert!(diag.contains("agent_id in the settings is other"), "{diag}");
    let file = home.join(settings::CONFIG_FILE);
    assert!(
        diag.contains(&format!(
            "Change agent_id in {} to gh-7.tank",
            file.display()
        )),
        "{diag}"
    );
    // The fix names the place that set the id: the option, then the environment.
    let (_, diag) = whoami(&home, &["--agent-id", "flag-id"]);
    assert!(
        diag.contains("Change the --agent-id option to gh-7.tank"),
        "{diag}"
    );
    let args = ["--home".to_string(), home.to_string_lossy().into_owned()];
    let env = |key: &str| (key == settings::ENV_AGENT_ID).then(|| "env-id".to_string());
    let mut diag = Vec::new();
    run(&args, &env, &mut diag).unwrap();
    let diag = String::from_utf8(diag).unwrap();
    assert!(
        diag.contains("Change COOR_AGENT_ID in the environment to gh-7.tank"),
        "{diag}"
    );
    server.join().unwrap();
    std::fs::remove_dir_all(home).unwrap();
}

/// No broker or no credential: the settings still give the id, and the role
/// is `unknown`. With no id anywhere, whoami fails with the login command.
#[test]
fn without_a_broker_the_role_is_unknown_and_without_any_id_it_fails() {
    let token = new_token();
    let home = folder(
        &config("http://127.0.0.1:9", Some("gh-7.tank")),
        Some(&token),
    );
    let (result, diag) = whoami(&home, &[]);
    assert!(result
        .unwrap()
        .contains("agent_id=gh-7.tank\nchannel=example/repo\nrole=unknown\n"));
    assert!(
        diag.contains("cannot read the identity of the token"),
        "{diag}"
    );
    std::fs::remove_dir_all(home).unwrap();

    let home = folder(&config("http://127.0.0.1:9", None), None);
    let (result, diag) = whoami(&home, &[]);
    let err = result.unwrap_err();
    assert_eq!(err.exit_code(), 2, "{err}");
    assert!(
        err.to_string()
            .contains("coor login --channel example/repo --home"),
        "{err}"
    );
    assert!(diag.contains("cannot read the identity"), "{diag}");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn help_and_bad_words() {
    let help = run(&["--help".into()], &|_| None, &mut Vec::new()).unwrap();
    assert!(help.starts_with("Usage: coor whoami"));
    assert!(help.contains("--home <folder>"));
    for args in [vec!["x"], vec!["--json=yes"], vec!["--token"]] {
        let words: Vec<String> = args.iter().map(|word| word.to_string()).collect();
        let err = run(&words, &|_| None, &mut Vec::new()).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{err}");
    }
}
