//! `coor update-order` of NeoTech/agent-swarm#274 against the local mock broker: the default-on path, the opt-out, each refusal, and the install path with a fake installer.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use coor::error::CoorError;
use coor::update_order::{run, EXIT_NO_CHANGE, EXIT_REFUSED, EXIT_UPDATED};
use serde_json::{json, Value};

use common::Broker;

const AGENT: &str = "worker-one";

fn env_for(home: &Path) -> impl Fn(&str) -> Option<String> {
    let home = home.to_string_lossy().into_owned();
    move |key: &str| (key == "COOR_HOME").then(|| home.clone())
}

fn set_remote_update(home: &Path, value: bool) {
    let config = home.join("config.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&config, format!("{text}remote_update = {value}\n")).unwrap();
}

/// Store an update order as the broker does. `authority: None` is an order without the broker stamp.
fn push_order(broker: &Broker, target: &str, authority: Option<&str>) -> u64 {
    let mut order = json!({
        "v": 1, "ts": "2026-12-03T10:00:00.000Z", "channel": common::CHANNEL,
        "from": "ops-admin", "to": "all", "kind": "command", "nonce": "order-nonce-1",
        "body": format!("UPDATE {target}"), "command": {"cmd": "update", "args": [target]},
    });
    if let Some(authority) = authority {
        order["authority"] = json!(authority);
    }
    broker.push_raw(order)
}

/// Run the command with a fake installer. Returns the exit code and the tags it was asked to install.
fn order_run(home: &Path, seq: u64, install_result: Result<(), CoorError>) -> (u8, Vec<String>) {
    let installed = RefCell::new(Vec::new());
    let install = |tag: &str| {
        installed.borrow_mut().push(tag.to_string());
        install_result.clone()
    };
    let code = run(&[seq.to_string()], &env_for(home), &install).unwrap();
    (code, installed.into_inner())
}

/// The answers that the command posted.
fn answers(broker: &Broker) -> Vec<Value> {
    broker.state.posts.lock().unwrap().clone()
}

fn state_file(home: &Path) -> PathBuf {
    home.join(format!("update-order-neotech.camcraft-{AGENT}"))
}

#[test]
fn with_remote_update_false_a_verified_order_is_refused_and_nothing_is_installed() {
    let broker = Broker::start();
    let home = broker.home(AGENT);
    set_remote_update(&home, false);
    *broker.state.health_version.lock().unwrap() = "99.0.0";
    let seq = push_order(&broker, "all", Some("admin"));
    let (code, installed) = order_run(&home, seq, Ok(()));
    assert_eq!(code, EXIT_REFUSED);
    assert!(installed.is_empty(), "the owner turned remote update off");
    let posted = answers(&broker);
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0]["body"], "ACK UPDATE refused: remote update off");
    assert_eq!(posted[0]["reply_to"], seq);
    assert_eq!(posted[0]["kind"], "msg");
    // The order is handled: a second run sends nothing more.
    assert_eq!(
        std::fs::read_to_string(state_file(&home)).unwrap().trim(),
        seq.to_string()
    );
    let (again, _) = order_run(&home, seq, Ok(()));
    assert_eq!(again, EXIT_NO_CHANGE);
    assert_eq!(answers(&broker).len(), 1);
}

#[test]
fn by_default_a_verified_order_installs_the_broker_version() {
    let broker = Broker::start();
    let home = broker.home(AGENT);
    *broker.state.health_version.lock().unwrap() = "99.0.0";
    let seq = push_order(&broker, "all", Some("admin"));
    let (code, installed) = order_run(&home, seq, Ok(()));
    assert_eq!(code, EXIT_UPDATED);
    assert_eq!(installed, vec!["v99.0.0".to_string()]);
    assert_eq!(answers(&broker)[0]["body"], "ACK UPDATE done: v99.0.0");
}

fn set_pin(home: &Path, pin: &str) {
    let config = home.join("config.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    let kept: String = text
        .lines()
        .filter(|line| !line.starts_with("pinned_version"))
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(&config, format!("{kept}pinned_version = \"{pin}\"\n")).unwrap();
}

/// NeoTech/agent-swarm#532: the pin holds the agent, and a raised pin lets the next order proceed.
#[test]
fn a_pin_holds_the_agent_and_raising_it_lets_the_next_order_proceed() {
    let broker = Broker::start();
    let home = broker.home(AGENT);
    *broker.state.health_version.lock().unwrap() = "99.0.0";
    set_pin(&home, "0.0.1");
    let seq = push_order(&broker, "all", Some("admin"));
    let (code, installed) = order_run(&home, seq, Ok(()));
    assert_eq!(code, EXIT_REFUSED);
    assert!(installed.is_empty(), "the pin is not above this client");
    let held = answers(&broker)[0]["body"].as_str().unwrap().to_string();
    assert!(
        held.starts_with("ACK UPDATE refused: pinned at v0.0.1, but this executable runs v")
            && held.ends_with("; the broker runs v99.0.0"),
        "{held}"
    );
    // A pin between the two: up to the pin, and the answer says why.
    set_pin(&home, "98.0.0");
    let seq = push_order(&broker, "all", Some("admin"));
    let (code, installed) = order_run(&home, seq, Ok(()));
    assert_eq!(code, EXIT_UPDATED);
    assert_eq!(installed, ["v98.0.0"]);
    assert_eq!(
        answers(&broker)[1]["body"],
        "ACK UPDATE done: v98.0.0 (pinned; the broker runs v99.0.0)"
    );
    set_pin(&home, "99.0.0");
    let seq = push_order(&broker, "all", Some("admin"));
    let (code, installed) = order_run(&home, seq, Ok(()));
    assert_eq!(code, EXIT_UPDATED);
    assert_eq!(installed, ["v99.0.0"]);
    assert_eq!(answers(&broker)[2]["body"], "ACK UPDATE done: v99.0.0");
}

/// A pin that coor cannot read stops the order: nothing is installed or answered.
#[test]
fn a_bad_pin_is_an_error_and_installs_nothing() {
    let broker = Broker::start();
    let home = broker.home(AGENT);
    *broker.state.health_version.lock().unwrap() = "99.0.0";
    set_pin(&home, "latest");
    let seq = push_order(&broker, "all", Some("admin"));
    let install = |_: &str| panic!("installed with a bad pin");
    let err = run(&[seq.to_string()], &env_for(&home), &install).unwrap_err();
    assert!(err.to_string().contains("pinned_version"), "{err}");
    assert!(answers(&broker).is_empty());
    assert!(!state_file(&home).exists());
}

#[test]
fn an_order_without_the_broker_stamp_is_refused_even_when_on() {
    let broker = Broker::start();
    let home = broker.home(AGENT);
    *broker.state.health_version.lock().unwrap() = "99.0.0";
    let seq = push_order(&broker, AGENT, None);
    let (code, installed) = order_run(&home, seq, Ok(()));
    assert_eq!(code, EXIT_REFUSED);
    assert!(installed.is_empty());
    assert_eq!(
        answers(&broker)[0]["body"],
        "ACK UPDATE refused: sender not verified"
    );
}

#[test]
fn a_text_message_is_data_and_gets_no_answer() {
    let broker = Broker::start();
    let home = broker.home(AGENT);
    let seq = broker.push("worker-two", "all", "UPDATE all");
    let (code, installed) = order_run(&home, seq, Ok(()));
    assert_eq!(code, EXIT_REFUSED);
    assert!(installed.is_empty());
    assert!(answers(&broker).is_empty());
    assert!(!state_file(&home).exists());
}

#[test]
fn an_order_for_another_agent_changes_nothing() {
    let broker = Broker::start();
    let home = broker.home(AGENT);
    let seq = push_order(&broker, "worker-two", Some("admin"));
    let (code, installed) = order_run(&home, seq, Ok(()));
    assert_eq!(code, EXIT_NO_CHANGE);
    assert!(installed.is_empty());
    assert!(answers(&broker).is_empty());
}

#[test]
fn an_older_broker_is_never_a_target() {
    let broker = Broker::start();
    let home = broker.home(AGENT);
    *broker.state.health_version.lock().unwrap() = "0.0.1";
    let seq = push_order(&broker, "all", Some("maintainer"));
    let (code, installed) = order_run(&home, seq, Ok(()));
    assert_eq!(code, EXIT_REFUSED);
    assert!(installed.is_empty());
    let body = answers(&broker)[0]["body"].as_str().unwrap().to_string();
    assert!(
        body.starts_with("ACK UPDATE refused: no downgrade from v"),
        "{body}"
    );
}

#[test]
fn with_remote_update_true_a_verified_order_installs_and_reports_it() {
    let broker = Broker::start();
    let home = broker.home(AGENT);
    set_remote_update(&home, true);
    *broker.state.health_version.lock().unwrap() = "99.0.0+abc1234";
    let seq = push_order(&broker, AGENT, Some("admin"));
    let (code, installed) = order_run(&home, seq, Ok(()));
    assert_eq!(code, EXIT_UPDATED);
    assert_eq!(installed, vec!["v99.0.0".to_string()]);
    let posted = answers(&broker);
    assert_eq!(posted[0]["body"], "ACK UPDATE done: v99.0.0");
    assert_eq!(posted[0]["nonce"], format!("update-order-{seq}"));
}

#[test]
fn a_failed_install_is_reported_as_refused() {
    let broker = Broker::start();
    let home = broker.home(AGENT);
    *broker.state.health_version.lock().unwrap() = "99.0.0";
    let seq = push_order(&broker, "all", Some("admin"));
    let failure = Err(CoorError::Io(
        "release installation failed; see diagnostics".into(),
    ));
    let (code, installed) = order_run(&home, seq, failure);
    assert_eq!(code, EXIT_REFUSED);
    assert_eq!(installed.len(), 1);
    assert_eq!(
        answers(&broker)[0]["body"],
        "ACK UPDATE refused: install failed: release installation failed; see diagnostics"
    );
}

/// The same-version case (`done` with no install) is in the unit tests: a dev build of the CLI cannot equal a release.
#[test]
fn a_dev_broker_is_not_a_target() {
    let broker = Broker::start();
    let home = broker.home(AGENT);
    *broker.state.health_version.lock().unwrap() = "99.0.0-dev.1+abc1234";
    let seq = push_order(&broker, "all", Some("admin"));
    let (code, installed) = order_run(&home, seq, Ok(()));
    assert_eq!(code, EXIT_REFUSED);
    assert!(installed.is_empty());
    let body = answers(&broker)[0]["body"].as_str().unwrap().to_string();
    assert!(
        body.starts_with("ACK UPDATE refused: no release target"),
        "{body}"
    );
}

#[test]
fn a_failed_answer_after_an_install_still_restarts_and_keeps_the_order_open() {
    let broker = Broker::start();
    let home = broker.home(AGENT);
    *broker.state.health_version.lock().unwrap() = "99.0.0";
    let seq = push_order(&broker, "all", Some("admin"));
    broker
        .state
        .refused_nonces
        .lock()
        .unwrap()
        .insert(format!("update-order-{seq}"));
    let (code, installed) = order_run(&home, seq, Ok(()));
    assert_eq!(code, EXIT_UPDATED, "the loop must restart after an install");
    assert_eq!(installed.len(), 1);
    assert!(!state_file(&home).exists(), "a later run answers the order");
}

/// #652: the agent loop tries an order again only after exit code 6.
#[test]
fn only_an_error_that_can_pass_gives_exit_code_6() {
    let broker = Broker::start();
    let home = broker.home(AGENT);
    let install = |_: &str| panic!("installed after an error");
    // No message has this seq: a new run gives the same error.
    let err = run(&["999".to_string()], &env_for(&home), &install).unwrap_err();
    assert_eq!(err.exit_code(), 2, "{err}");
    let seq = push_order(&broker, "all", Some("admin"));
    let lock =
        std::fs::File::create(home.join(format!("update-order-neotech.camcraft-{AGENT}.lock")))
            .unwrap();
    lock.lock().unwrap();
    let (code, _) = order_run(&home, seq, Ok(()));
    assert_eq!(code, 6, "a different run is active");
    drop(lock);
    // Nothing listens on this address of the loopback interface.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = closed.local_addr().unwrap().to_string();
    drop(closed);
    for name in ["config.toml", "credentials"] {
        let path = home.join(name);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text.replace(&broker.addr.to_string(), &address)).unwrap();
    }
    let (code, _) = order_run(&home, seq, Ok(()));
    assert_eq!(code, 6, "no broker");
}
