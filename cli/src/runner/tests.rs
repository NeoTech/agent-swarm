//! Tests of the creating agent and the host with a fake broker and a fake GitHub (NeoTech/agent-swarm#304); no network, and each secret is a fake that the test makes. The whole path against the real Worker is in worker/test/runner_cli_e2e.test.mjs.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::Duration;

use serde_json::{json, Value};

use super::broker::Asked;
use super::fakes::{
    asks, channel, custom, orders, pass, pass_again, pin, unlock, work, FakeBroker, FakeGitHub,
    Home, FAKE_CONFIG, ID,
};
use super::github::Call;
use super::receive::HostSide;
use super::seal::SecretKey;
use super::serve::Memory;
use super::store::Creator;
use crate::error::CoorError;

pub(crate) type RepoCheck =
    Box<dyn Fn(&dyn Fn(&str) -> Option<String>, &str) -> Result<(), CoorError>>;

pub(crate) fn repo_option_case() -> (&'static str, RepoCheck) {
    let check = |env: &dyn Fn(&str) -> Option<String>, value: &str| {
        let words = ["list", "--channel", value].map(String::from);
        super::run(&words, env, &mut Vec::new()).map(|_| ())
    };
    ("runner/parse.rs", Box::new(check))
}

#[test]
fn a_runner_goes_from_the_creating_agent_to_the_host_and_no_clear_secret_to_the_broker() {
    let home = Home::new("whole");
    let host_key = SecretKey::generate().unwrap();
    pin(&home, &host_key);
    let broker = FakeBroker::new(work(|w| asks(w, &host_key)));
    let github = FakeGitHub::default();
    let (result, text) = pass(&home, &broker, &github);
    result.unwrap();
    assert!(text.contains("runner coor-host-one-01 made for host-one"));
    let made = github.did(|call| matches!(call, Call::NewRunner(_)));
    assert_eq!(
        made,
        [Some(json!({
            "name": "coor-host-one-01", "runner_group_id": 1, "labels": ["self-hosted", "pr-test"],
        }))]
    );
    let put = broker.of("put").remove(0);
    assert_eq!((&put["id"], &put["runner_id"]), (&json!(ID), &json!(5)));
    let sent = Value::from(broker.orders.borrow().clone()).to_string();
    assert!(
        !sent.contains(FAKE_CONFIG),
        "the broker sees no clear config"
    );

    // The host.
    let maker_print = home.store().key().unwrap().unwrap().fingerprint();
    let channel = channel();
    let open = |from: &str, pinned: &str, labels: &[String]| {
        let host_broker = FakeBroker::new(Value::Null);
        host_broker.messages.borrow_mut().push(unlock(&put, from));
        let mut picked = put["secret"].clone();
        picked["name"] = "coor-host-one-01".into();
        picked["labels"] = json!(["pr-test"]);
        picked["expires_ms"] = 99.into();
        *host_broker.picked.borrow_mut() = picked;
        let creator = Creator {
            agent: "maker".into(),
            fingerprint: pinned.into(),
        };
        let host = HostSide {
            broker: &host_broker,
            channel: &channel,
            agent: "host-one",
            key: &host_key,
            creator: &creator,
            pause: &|| {},
            stop: &|| false,
        };
        let asked = Asked {
            id: ID.into(),
            name: "coor-host-one-01".into(),
            labels: vec!["pr-test".into()],
            expires_ms: 99,
            creator: "maker".into(),
        };
        host.receive(&asked, labels, 0, Duration::from_millis(30))
    };
    let labels = ["pr-test".to_string()];
    let opened = open("maker", &maker_print, &labels).unwrap();
    assert_eq!(opened.config, FAKE_CONFIG);
    assert_eq!(opened.label_events, ["workflow_dispatch"]);
    assert_eq!(format!("{opened:?}"), "Opened(<redacted>)");
    // Another agent, also an admin, cannot send the message (13.2, step 7).
    assert!(open("boss", &maker_print, &labels).is_err());
    assert!(open("maker", &"ab".repeat(32), &labels).is_err());
    assert!(open("maker", &maker_print, &["cut".to_string()]).is_err());
}

#[test]
fn a_host_with_no_good_pin_gets_no_runner() {
    let home = Home::new("pin");
    let (real, thief) = (
        SecretKey::generate().unwrap(),
        SecretKey::generate().unwrap(),
    );
    for code in ["not_pinned", "pin_mismatch"] {
        // A thief with the token of the host published its own key.
        let broker = FakeBroker::new(work(|w| asks(w, &thief)));
        let github = FakeGitHub::default();
        pass(&home, &broker, &github).0.unwrap();
        assert_eq!(broker.of("settle")[0]["code"], code);
        assert_eq!(github.changes(), 0);
        pin(&home, &real);
    }
}

#[test]
fn each_failed_check_of_the_repository_stops_the_runner() {
    let home = Home::new("checks");
    let key = SecretKey::generate().unwrap();
    pin(&home, &key);
    let run = |github: FakeGitHub, wide: bool| {
        let broker = FakeBroker::new(work(|w| {
            asks(w, &key);
            w["settings"]["wide_permission"] = wide.into();
        }));
        pass(&home, &broker, &github).0.unwrap();
        let code = broker.of("settle").first().map(|s| s["code"].clone());
        (code, github.changes())
    };
    let fake = FakeGitHub::default;
    let no = |code: &str| (Some(json!(code)), 0);
    assert_eq!(run(fake(), false), no("wide_permission"));
    let first_time = FakeGitHub {
        policy: "first_time_contributors",
        ..fake()
    };
    assert_eq!(run(first_time, true), no("fork_policy"));
    let fork = FakeGitHub {
        workflow: "on: pull_request\njobs:\n  a:\n    runs-on: pr-test\n",
        ..fake()
    };
    assert_eq!(run(fork, true), no("workflow_trigger"));
    // An organization needs a group with this repository only.
    let organization = |group_count| FakeGitHub {
        owner: "Organization",
        group_count,
        ..fake()
    };
    assert_eq!(run(organization(2), false), no("runner_group"));
    assert_eq!(run(organization(1), false), (None, 1));
    // The token cannot read a private repository: only the hook checks the event there.
    let private = FakeGitHub {
        private: true,
        policy: "",
        ..fake()
    };
    assert_eq!(run(private, true), (None, 1));
}

#[test]
fn a_config_that_nobody_gets_leaves_no_runner() {
    let home = Home::new("orphan");
    let key = SecretKey::generate().unwrap();
    pin(&home, &key);
    let mut broker = FakeBroker::new(work(|w| asks(w, &key)));
    broker.refuse = Some(("put", 409, "runner_state"));
    let github = FakeGitHub::default();
    pass(&home, &broker, &github).0.unwrap();
    assert_eq!(
        github.did(|c| matches!(c, Call::DeleteRunner(_, 5))).len(),
        1
    );
    assert_eq!(broker.of("settle")[0]["clean"], true);

    // No answer: GitHub can have the runner. The request waits, and the next pass gets a conflict.
    for (status, settled) in [(0, None), (409, Some(false)), (403, Some(true))] {
        let broker = FakeBroker::new(work(|w| asks(w, &key)));
        let github = FakeGitHub::default();
        github.new_runner.set(status);
        let (result, _) = pass(&home, &broker, &github);
        assert_eq!(result.is_err(), settled.is_none(), "{status}");
        let clean = broker.of("settle").first().map(|s| s["clean"] == true);
        assert_eq!(clean, settled, "{status}");
    }
}

#[test]
fn ended_and_lost_runners_are_deleted_on_github() {
    let home = Home::new("ended");
    let entry =
        |name: &str, changed_ms: u64| json!([{"id": ID, "name": name, "changed_ms": changed_ms}]);
    let run = |key: &str, changed_ms: u64, github: &FakeGitHub| {
        let broker = FakeBroker::new(work(|w| w[key] = entry("coor-a", changed_ms)));
        pass(&home, &broker, github).0.unwrap();
        broker.of("settle").pop()
    };
    let live = || FakeGitHub::default().with_runner("coor-a", &["pr-test"]);
    let github = live();
    assert_eq!(run("ended", 0, &github).unwrap()["clean"], true);
    assert!(github.runners.borrow().is_empty());
    // A busy runner: the next pass tries again.
    let github = live();
    github.delete.set(422);
    assert_eq!(run("ended", 0, &github), None);
    // Gone from GitHub: the one job is done. A new runner has some time to show.
    let now = 10_000_000;
    assert_eq!(run("started", now, &FakeGitHub::default()), None);
    assert_eq!(
        run("started", now - 200_000, &FakeGitHub::default()).unwrap()["outcome"],
        "finished"
    );
    // Online for a long time is not lost; offline is.
    assert_eq!(run("started", 0, &live()), None);
    let github = live();
    github.runners.borrow_mut()[0]["status"] = "offline".into();
    assert_eq!(run("started", 0, &github).unwrap()["outcome"], "lost");
    assert!(github.runners.borrow().is_empty());
}

#[test]
fn a_refused_delete_does_not_stop_the_other_work() {
    let home = Home::new("refused");
    let broker = FakeBroker::new(work(|w| {
        w["ended"] = json!([{"id": ID, "name": "coor-a", "changed_ms": 0}]);
        orders(w, "add", &["cut"]);
    }));
    let github = FakeGitHub::default()
        .with_runner("coor-a", &[])
        .with_runner("nm-01", &[]);
    github.runners.borrow_mut()[1]["id"] = 10.into();
    github.delete.set(403);
    let mut memory = Memory::default();
    let (result, text) = pass_again(&home, &broker, &github, &mut memory);
    result.unwrap();
    assert!(text.contains("HTTP 403"), "{text}");
    assert!(broker.of("settle").is_empty(), "it is not clean");
    assert_eq!(broker.of("label_done")[0]["ok"], true);
    assert_eq!(broker.of("inventory").len(), 1);
    // The next pass does not say it again. A new problem is said.
    let (_, text) = pass_again(&home, &broker, &github, &mut memory);
    assert!(!text.contains("HTTP 403"), "{text}");
    github.delete.set(401);
    let (_, text) = pass_again(&home, &broker, &github, &mut memory);
    assert!(text.contains("HTTP 401"), "{text}");
}

#[test]
fn a_large_inventory_is_cut_to_the_limit_of_the_broker() {
    let home = Home::new("large");
    let broker = FakeBroker::new(work(|_| {}));
    let github = FakeGitHub::default();
    let labels: Vec<String> = (0..60).map(|n| format!("label-{n}")).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    *github.runners.borrow_mut() = (0..99)
        .map(|n| super::fakes::runner(n + 1, &format!("nm-{n}"), &labels))
        .collect();
    pass(&home, &broker, &github).0.unwrap();
    let sent = broker.of("inventory").remove(0);
    assert!(sent.to_string().len() < 48 * 1024);
    assert!(sent["runners"].as_array().unwrap().len() > 20);
}

#[test]
fn the_labels_of_an_existing_runner_change_after_the_plan_only() {
    let home = Home::new("labels");
    let run = |change: &str, labels: &[&str], refuse: Option<(&'static str, u16, &'static str)>| {
        let mut broker = FakeBroker::new(work(|w| orders(w, change, labels)));
        broker.refuse = refuse;
        let github = FakeGitHub::default().with_runner("nm-01", &["PR-Test", "big"]);
        pass(&home, &broker, &github).0.unwrap();
        let now = custom(&github.runners.borrow()[0]);
        (
            now,
            github.changes(),
            broker.of("label_plan"),
            broker.of("label_done"),
        )
    };
    let (now, _, plan, done) = run("add", &["cut", "pr-test"], None);
    assert_eq!(now, ["PR-Test", "big", "cut"]);
    assert_eq!(plan[0]["old"], json!(["PR-Test", "big"]));
    assert_eq!(plan[0]["new"], json!(["PR-Test", "big", "cut"]));
    assert_eq!(done[0]["ok"], true);
    assert_eq!(run("remove", &["pr-test"], None).0, ["big"]);
    assert_eq!(run("set", &["cut"], None).0, ["cut"]);
    let (now, changes, _, done) = run("set", &["pr-test", "big"], None);
    assert_eq!((now.len(), changes), (2, 0), "no call for no change");
    assert_eq!(done[0]["ok"], true);
    // The broker refuses the plan: GitHub does not change, and the broker ended the order.
    for code in ["label_not_allowed", "label_protected"] {
        let refuse = Some(("label_plan", 403, code));
        let (now, changes, _, done) = run("remove", &["pr-test"], refuse);
        assert_eq!((now.len(), changes, done.len()), (2, 0, 0), "{code}");
    }
}

#[test]
fn a_label_order_for_an_unknown_runner_fails_and_changes_nothing() {
    let home = Home::new("unknown");
    let broker = FakeBroker::new(work(|w| orders(w, "add", &["cut"])));
    let github = FakeGitHub::default().with_runner("other", &[]);
    pass(&home, &broker, &github).0.unwrap();
    assert_eq!(broker.of("label_done")[0]["code"], "unknown_runner");
    assert_eq!(github.changes(), 0);
    assert_eq!(broker.of("inventory")[0]["runners"][0]["name"], "other");
}

#[test]
fn each_route_is_of_the_channel_repository_or_its_owner() {
    use super::github::Scope;
    let channel = channel();
    let (repo, group) = (Scope::Repository, Scope::Group(7));
    for call in [
        Call::Repository,
        Call::ForkPolicy,
        Call::Workflows,
        Call::Workflow("../../../x?y".into()),
        Call::Runners(repo.clone(), 1),
        Call::NewRunner(repo.clone()),
        Call::DeleteRunner(repo.clone(), 1),
        Call::SetLabels(repo, 1),
    ] {
        let (_, path) = call.route(&channel);
        assert!(path.starts_with("/repos/example/repo"), "{path}");
        assert!(!path.contains("/../"), "{path}");
    }
    for call in [
        Call::Group(7),
        Call::GroupRepositories(7),
        Call::Runners(group.clone(), 1),
        Call::NewRunner(group),
    ] {
        assert!(call
            .route(&channel)
            .1
            .starts_with("/orgs/example/actions/runner"));
    }
}

#[test]
fn a_rate_limit_is_known_by_its_headers_or_its_text() {
    use super::github::is_rate_limit;
    use ureq::http::{HeaderMap, HeaderValue};
    let with = |name: &'static str, value: &'static str| {
        let mut headers = HeaderMap::new();
        headers.insert(name, HeaderValue::from_static(value));
        headers
    };
    let refused = "Resource not accessible by personal access token";
    assert!(is_rate_limit(&with("retry-after", "60"), ""));
    assert!(is_rate_limit(&with("x-ratelimit-remaining", "0"), refused));
    assert!(!is_rate_limit(
        &with("x-ratelimit-remaining", "10"),
        refused
    ));
    let second = "You have exceeded a secondary Rate Limit.";
    assert!(is_rate_limit(&HeaderMap::new(), second));
}
