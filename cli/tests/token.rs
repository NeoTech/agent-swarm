//! `coor token` against the local mock broker: the token goes only into the new credentials file, the admin credential goes only into the header, and bad input costs no request; behaviour from NeoTech/agent-swarm#6 and docs/protocol.md (section 13).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use common::run::{coor, Run};
use common::{write_credentials, Broker};
use serde_json::Value;

/// The settings folder of an admin: the credentials file has the admin secret of the mock broker.
fn admin_home(broker: &Broker) -> PathBuf {
    let home = broker.home("m5-admin");
    write_credentials(
        &home,
        &format!("admin_secret = \"{}\"\n", broker.token()),
        0o600,
    );
    home
}

fn issue(home: &Path, agent: &str, role: &str, out: &Path) -> Run {
    coor(
        home,
        &[
            "token",
            "issue",
            agent,
            "--role",
            role,
            "--out",
            out.to_str().unwrap(),
        ],
    )
}

fn json(text: &str) -> Value {
    serde_json::from_str(text.trim()).unwrap()
}

#[test]
fn issue_writes_the_token_only_into_a_new_private_file() {
    let broker = Broker::start();
    let home = admin_home(&broker);
    let out = home.join("new-credentials");
    let run = issue(&home, "m5-worker-2", "worker", &out);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stderr, "");
    let token = broker.state.tokens.issued.lock().unwrap()[0].token.clone();
    // The screen shows the token id, the agent and the role, and never the token.
    let shown = json(&run.stdout);
    assert_eq!(shown["agent"], "m5-worker-2");
    assert_eq!(shown["role"], "worker");
    assert_eq!(shown["token_id"], "0000000000000001");
    assert!(shown.get("token").is_none());
    assert!(!run.stdout.contains(&token));
    assert_eq!(
        std::fs::read_to_string(&out).unwrap(),
        format!("token = \"{token}\"\n")
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&out).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert_eq!(
        broker.state.tokens.requests.lock().unwrap()[0],
        serde_json::json!({"agent": "m5-worker-2", "role": "worker"})
    );
    // The admin secret is in the Authorization header (the broker accepted it) and nowhere else.
    let lines = broker.state.request_lines.lock().unwrap().clone();
    assert_eq!(
        lines,
        vec!["POST /v1/channels/NeoTech/Camcraft/tokens HTTP/1.1"]
    );
    assert!(!run.stdout.contains(broker.token()));

    // The new file is the credentials file of the agent: coor send works with it.
    let agent_home = broker.home("m5-worker-2");
    std::fs::rename(&out, agent_home.join("credentials")).unwrap();
    let sent = coor(&agent_home, &["send", "hello"]);
    assert_eq!(sent.code, Some(0), "{}", sent.stderr);

    // After the revoke the broker refuses the agent.
    let revoked = coor(&home, &["token", "revoke", "0000000000000001"]);
    assert_eq!(revoked.code, Some(0), "{}", revoked.stderr);
    assert_eq!(
        json(&revoked.stdout)["revoked"],
        serde_json::json!(["0000000000000001"])
    );
    let refused = coor(&agent_home, &["send", "hello again"]);
    assert_eq!(refused.code, Some(1));
    assert!(
        refused.stderr.contains("HTTP 401 unauthorized"),
        "{}",
        refused.stderr
    );
    assert!(!refused.stderr.contains(&token));
}

#[test]
fn issue_sends_the_time_and_the_limits() {
    let broker = Broker::start();
    let home = admin_home(&broker);
    let out = home.join("cred");
    let run = coor(
        &home,
        &[
            "token",
            "issue",
            "fork-agent",
            "--role",
            "sender",
            "--out",
            out.to_str().unwrap(),
            "--ttl-days",
            "7",
            "--rate",
            "5",
            "--streams",
            "1",
        ],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(
        broker.state.tokens.requests.lock().unwrap()[0],
        serde_json::json!({"agent": "fork-agent", "role": "sender", "ttl_days": 7, "limits": {"messages_per_minute": 5, "streams": 1}})
    );
}

#[test]
fn issue_with_no_role_sends_no_role_and_the_reason_goes_into_the_body() {
    let broker = Broker::start();
    let home = admin_home(&broker);
    let out = home.join("cred");
    // Least privilege: the CLI names no role, so the broker gives the role reader.
    let run = coor(
        &home,
        &[
            "token",
            "issue",
            "fork-agent",
            "--out",
            out.to_str().unwrap(),
            "--reason",
            "an outside agent",
        ],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let revoked = coor(
        &home,
        &[
            "token",
            "revoke",
            "--agent",
            "fork-agent",
            "--reason",
            "the work is done",
        ],
    );
    assert_eq!(revoked.code, Some(0), "{}", revoked.stderr);
    assert_eq!(
        broker.state.tokens.requests.lock().unwrap().clone(),
        vec![
            serde_json::json!({"agent": "fork-agent", "reason": "an outside agent"}),
            serde_json::json!({"agent": "fork-agent", "reason": "the work is done"}),
        ]
    );
}

#[test]
fn an_admin_token_works_when_the_file_has_no_admin_secret() {
    let broker = Broker::start();
    // `Broker::home` writes the line token = "..." only.
    let home = broker.home("m5-coordinator");
    let run = coor(&home, &["token", "list"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout, "");
    // With the two lines, the admin secret is used.
    write_credentials(
        &home,
        &format!(
            "token = \"not-the-admin-token\"\nadmin_secret = \"{}\"\n",
            broker.token()
        ),
        0o600,
    );
    assert_eq!(coor(&home, &["token", "list"]).code, Some(0));
    write_credentials(&home, "groups = 1\n", 0o600);
    let none = coor(&home, &["token", "list"]);
    assert_eq!(none.code, Some(2));
    assert!(none.stderr.contains("admin_secret"), "{}", none.stderr);
}

/// #426: the admin credential is in a folder below the settings folder. The
/// error names that folder, and does not tell the admin to write a token.
#[test]
fn a_token_command_with_no_credential_names_the_admin_folder() {
    let broker = Broker::start();
    let home = broker.home("m5-person");
    std::fs::remove_file(home.join("credentials")).unwrap();
    let admin = home.join("admin");
    std::fs::create_dir(&admin).unwrap();
    std::fs::copy(home.join("config.toml"), admin.join("config.toml")).unwrap();
    write_credentials(
        &admin,
        &format!("admin_secret = \"{}\"\n", broker.token()),
        0o600,
    );
    let out = home.join("new-credentials");
    let run = issue(&home, "m5-worker-2", "worker", &out);
    assert_eq!(run.code, Some(2));
    assert_eq!(run.stdout, "");
    for want in [
        "needs an admin credential",
        "admin_secret",
        &format!("in {};", home.display()),
        &format!("try --home {};", admin.display()),
    ] {
        assert!(run.stderr.contains(want), "{want}: {}", run.stderr);
    }
    assert!(!run.stderr.contains("write the line"), "{}", run.stderr);
    assert!(!run.stderr.contains(broker.token()));
    assert!(!out.exists());
    for words in [
        vec!["token", "list"],
        vec!["token", "revoke", "--agent", "m5-worker-2"],
        vec!["admin", "alias", "list"],
    ] {
        let run = coor(&home, &words);
        assert_eq!(run.code, Some(2), "{words:?}");
        assert!(run.stderr.contains("try --home "), "{}", run.stderr);
    }
    assert!(broker.state.request_lines.lock().unwrap().is_empty());
    // The folder of the hint works.
    let run = coor(&home, &["token", "list", "--home", admin.to_str().unwrap()]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    // A command of an agent keeps the hint for an agent.
    let send = coor(&home, &["send", "hello"]);
    assert!(
        send.stderr.contains("write the line token"),
        "{}",
        send.stderr
    );
}

#[test]
fn issue_never_replaces_a_file_and_bad_words_cost_no_request() {
    let broker = Broker::start();
    let home = admin_home(&broker);
    let run = issue(&home, "m5-worker-2", "worker", &home.join("credentials"));
    assert_eq!(run.code, Some(2));
    assert!(run.stderr.contains("exists"), "{}", run.stderr);
    assert!(std::fs::read_to_string(home.join("credentials"))
        .unwrap()
        .contains("admin_secret"));
    for words in [
        vec![
            "token",
            "issue",
            "m5-worker-2",
            "--role",
            "root",
            "--out",
            "x",
        ],
        vec!["token", "issue", "m5-worker-2", "--role", "worker"],
        vec!["token", "revoke", "m5-worker-2"],
        vec!["token", "revoke", "--all"],
        vec!["token", "revoke", "--all", "--confirm", "NeoTech/other"],
        vec!["token"],
    ] {
        let run = coor(&home, &words);
        assert_eq!(run.code, Some(2), "{words:?}: {}", run.stderr);
        assert_eq!(run.stdout, "");
    }
    assert!(
        broker.state.request_lines.lock().unwrap().is_empty(),
        "no request for a refused command"
    );
    assert!(broker.state.tokens.issued.lock().unwrap().is_empty());
}

#[test]
fn a_refused_issue_leaves_no_file() {
    let broker = Broker::start();
    let home = admin_home(&broker);
    let out = home.join("cred");
    broker.state.tokens.forbid.store(true, Ordering::SeqCst);
    let run = issue(&home, "m5-worker-2", "worker", &out);
    assert_eq!(run.code, Some(1));
    assert!(run.stderr.contains("HTTP 403 forbidden"), "{}", run.stderr);
    assert!(!out.exists());
    // An answer with no token is bad broker data: no file, and the admin is told to look at the list.
    broker.state.tokens.forbid.store(false, Ordering::SeqCst);
    broker.state.tokens.hide_token.store(true, Ordering::SeqCst);
    let run = issue(&home, "m5-worker-2", "worker", &out);
    assert_eq!(run.code, Some(1));
    assert!(run.stderr.contains("coor token list"), "{}", run.stderr);
    assert!(!out.exists());
}

#[test]
fn list_and_the_three_revoke_forms() {
    let broker = Broker::start();
    let home = admin_home(&broker);
    for (n, agent) in ["m5-worker-1", "m5-worker-1", "m5-worker-2", "m5-scout-1"]
        .iter()
        .enumerate()
    {
        assert_eq!(
            issue(&home, agent, "worker", &home.join(format!("cred-{n}"))).code,
            Some(0)
        );
    }
    let list = coor(&home, &["token", "list"]);
    assert_eq!(list.code, Some(0), "{}", list.stderr);
    let rows: Vec<Value> = list.stdout.lines().map(json).collect();
    assert_eq!(rows.len(), 4);
    assert!(rows
        .iter()
        .all(|row| row["state"] == "live" && row.get("token").is_none()));
    for token in broker.state.tokens.issued.lock().unwrap().iter() {
        assert!(!list.stdout.contains(&token.token));
    }
    let by_agent = coor(&home, &["token", "revoke", "--agent", "m5-worker-1"]);
    assert_eq!(
        json(&by_agent.stdout)["revoked"].as_array().unwrap().len(),
        2
    );
    // The kill switch needs the channel name a second time. The name is not case-sensitive.
    let all = coor(
        &home,
        &["token", "revoke", "--all", "--confirm", "neotech/camcraft"],
    );
    assert_eq!(all.code, Some(0), "{}", all.stderr);
    assert_eq!(json(&all.stdout)["revoked"].as_array().unwrap().len(), 2);
    assert!(broker
        .state
        .tokens
        .issued
        .lock()
        .unwrap()
        .iter()
        .all(|t| t.revoked));
    let requests = broker.state.tokens.requests.lock().unwrap().clone();
    assert_eq!(requests[5], serde_json::json!({"agent": "m5-worker-1"}));
    assert_eq!(requests[6], serde_json::json!({"all": true}));
}
