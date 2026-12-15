//! Local HTTP checks of coor doctor for issue #28 and the health response in docs/protocol.md.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::atomic::Ordering;

use common::{run, Broker};

#[test]
fn doctor_checks_protocol_and_channel_role() {
    let broker = Broker::start();
    let home = broker.home("worker");
    let checked = run::coor(&home, &["doctor"]);
    assert_eq!(checked.code, Some(0), "{}", checked.stderr);
    assert_eq!(
        checked.stdout,
        "settings=ok\ncredentials=ok\nbroker=ok\nprotocol=1\nrole=worker\n"
    );

    broker.state.request_lines.lock().unwrap().clear();
    broker.state.health_protocol.store(2, Ordering::SeqCst);
    let mismatch = run::coor(&home, &["doctor"]);
    assert_eq!(mismatch.code, Some(1));
    assert!(mismatch.stderr.contains("protocol"));
    assert_eq!(
        &*broker.state.request_lines.lock().unwrap(),
        &["GET /health HTTP/1.1"]
    );

    broker.state.health_protocol.store(1, Ordering::SeqCst);
    let invalid = format!("{}-invalid", broker.token());
    common::write_credentials(&home, &format!("token = \"{invalid}\"\n"), 0o600);
    let refused = run::coor(&home, &["doctor"]);
    assert_eq!(refused.code, Some(1));
    assert!(refused.stderr.contains("HTTP 401"));
    assert!(!refused.stderr.contains(&invalid));

    #[cfg(unix)]
    {
        let count = broker.state.request_lines.lock().unwrap().len();
        common::write_credentials(&home, &format!("token = \"{invalid}\"\n"), 0o644);
        let loose_mode = run::coor(&home, &["doctor"]);
        assert_eq!(loose_mode.code, Some(2));
        assert!(loose_mode.stderr.contains("file mode"));
        assert_eq!(broker.state.request_lines.lock().unwrap().len(), count);
    }
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn doctor_warns_on_a_build_difference_and_accepts_its_protocol() {
    let broker = Broker::start();
    let home = broker.home("worker");
    *broker.state.health_version.lock().unwrap() = "0.0.1";
    let result = run::coor(&home, &["doctor"]);
    assert_eq!(result.code, Some(0));
    assert!(result.stdout.contains("protocol=1"));
    assert!(result
        .stderr
        .contains("the broker build differs from CLI version"));
}

#[test]
fn doctor_warns_and_names_both_agents_when_the_config_differs_from_the_token() {
    let broker = Broker::start();
    let home = broker.home("worker");
    let result = run::coor(&home, &["doctor"]);
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert!(result.stderr.contains("agent_id in the settings is worker"));
    assert!(result.stderr.contains("sender-from-token"));
    // The warning names the id to use: the id of the token (#243).
    assert!(
        result
            .stderr
            .contains("set agent_id = \"sender-from-token\" in config.toml"),
        "{}",
        result.stderr
    );
    assert!(!result.stderr.contains(broker.token()));

    let same = broker.home("sender-from-token");
    let quiet = run::coor(&same, &["doctor"]);
    assert_eq!(quiet.code, Some(0), "{}", quiet.stderr);
    assert!(!quiet.stderr.contains("agent_id"));
}

#[cfg(unix)]
#[test]
fn doctor_expands_leading_tilde_in_home_flag() {
    let broker = Broker::start();
    let user = std::env::temp_dir().join(format!("coor-doctor-tilde-{}", common::unique()));
    let settings = user.join("my-coor");
    let created = broker.home("sender-from-token");
    std::fs::create_dir_all(&user).unwrap();
    std::fs::rename(&created, &settings).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_coor"))
        .args(["doctor", "--home", "~/my-coor"])
        .env("HOME", &user)
        .env_remove("COOR_HOME")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(&user);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stdout={stdout} stderr={stderr}"
    );
    assert!(stdout.contains("settings=ok"), "{stdout}");
    let bad = std::process::Command::new(env!("CARGO_BIN_EXE_coor"))
        .args(["doctor", "--home", "~bob/x"])
        .env("HOME", &user)
        .env_remove("COOR_HOME")
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(2));
}
