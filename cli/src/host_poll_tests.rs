//! Tests of the host poll of NeoTech/agent-swarm#364: which message is a poll, the arguments, and the wait for a fresh snapshot.

use std::cell::Cell;

use super::*;

fn reader(agent: Option<&str>) -> Reader {
    Reader {
        agent_id: agent.map(str::to_owned),
        groups: Vec::new(),
        all: false,
    }
}

fn envelope(from: &str, to: &str) -> Envelope {
    Envelope {
        seq: 7,
        from: from.into(),
        to: to.into(),
        line: String::new(),
    }
}

fn words(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| item.to_string()).collect()
}

#[test]
fn only_a_metrics_command_for_this_agent_is_a_poll() {
    let me = reader(Some("worker-one"));
    let poll = |args: Value, to: &str| json!({"kind": "command", "to": to, "command": {"cmd": "metrics", "args": args}});
    assert!(is_poll(
        &poll(json!(["worker-one"]), "worker-one"),
        &envelope("lead", "worker-one"),
        &me
    ));
    assert!(is_poll(
        &poll(json!(["worker-one"]), "all"),
        &envelope("lead", "all"),
        &me
    ));
    assert!(is_poll(
        &poll(json!([]), "worker-one"),
        &envelope("lead", "worker-one"),
        &me
    ));
    // Another agent, a broadcast with no argument, two arguments, a message and another command: no poll.
    assert!(!is_poll(
        &poll(json!(["worker-two"]), "all"),
        &envelope("lead", "all"),
        &me
    ));
    assert!(!is_poll(
        &poll(json!([]), "all"),
        &envelope("lead", "all"),
        &me
    ));
    assert!(!is_poll(
        &poll(json!(["worker-one", "x"]), "worker-one"),
        &envelope("lead", "worker-one"),
        &me
    ));
    let text = json!({"kind": "msg", "to": "worker-one", "body": "REQ metrics worker-one"});
    assert!(!is_poll(&text, &envelope("lead", "worker-one"), &me));
    let status = json!({"kind": "command", "command": {"cmd": "status", "args": []}});
    assert!(!is_poll(&status, &envelope("lead", "worker-one"), &me));
    // A monitor without an agent id answers nothing.
    assert!(!is_poll(
        &poll(json!(["worker-one"]), "all"),
        &envelope("lead", "all"),
        &reader(None)
    ));
}

#[test]
fn the_answer_goes_to_the_asker() {
    assert_eq!(answer_to("lead"), "lead");
    assert_eq!(answer_to("web console"), "all");
}

#[test]
fn the_arguments_are_checked() {
    let (request, _) = parse(&words(&["worker-one", "--timeout", "5", "--json"]))
        .unwrap()
        .unwrap();
    assert_eq!(
        request,
        Request {
            agent: "worker-one".into(),
            timeout: 5,
            json: true,
            jq: None,
        }
    );
    let (request, _) = parse(&words(&["worker-one"])).unwrap().unwrap();
    assert_eq!(request.timeout, DEFAULT_TIMEOUT);
    // #393: --jq implies --json.
    let (request, _) = parse(&words(&["worker-one", "--jq", ".load"]))
        .unwrap()
        .unwrap();
    assert!(request.json);
    assert_eq!(request.jq.as_deref(), Some(".load"));
    let err = parse(&words(&["worker-one", "--jq", ".["])).unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert!(parse(&words(&[])).unwrap().is_none());
    assert!(parse(&words(&["--help"])).unwrap().is_none());
    for bad in [
        vec!["worker-one", "worker-two"],
        vec!["worker-one", "--timeout", "0"],
        vec!["worker-one", "--timeout", "601"],
        vec!["worker-one", "--timeout", "x"],
        vec!["worker-one", "--bogus"],
        vec!["Not An Id"],
    ] {
        assert!(parse(&words(&bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn only_the_snapshot_of_this_poll_is_fresh() {
    let read = json!({"snapshot": {"reply_to": 40, "host": "lab-7"}});
    assert!(fresh(&read, 40).is_some());
    assert!(fresh(&read, 41).is_none());
    assert!(fresh(&json!({"snapshot": null}), 40).is_none());
    // A heartbeat snapshot without reply_to is older than the poll: not fresh.
    assert!(fresh(&json!({"snapshot": {"reply_to": null}}), 40).is_none());
}

#[test]
fn the_wait_returns_the_fresh_snapshot() {
    let calls = Cell::new(0);
    let mut read = || {
        calls.set(calls.get() + 1);
        Ok(match calls.get() {
            1 => json!({"snapshot": {"reply_to": null, "age_ms": 1000}}),
            2 => json!({"snapshot": {"reply_to": 39, "age_ms": 0}}),
            _ => json!({"snapshot": {"reply_to": 40, "host": "lab-7"}}),
        })
    };
    let got = wait_for(
        40,
        Duration::from_secs(5),
        Duration::from_millis(1),
        &mut read,
    )
    .unwrap();
    assert_eq!(got["host"], "lab-7");
    assert_eq!(calls.get(), 3);
}

#[test]
fn the_wait_ends_with_a_clear_timeout() {
    let mut stale =
        || Ok(json!({"snapshot": {"reply_to": null, "age_ms": 1_200_000, "stale": true}}));
    let started = Instant::now();
    let last = wait_for(
        40,
        Duration::from_millis(30),
        Duration::from_millis(5),
        &mut stale,
    )
    .unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(2));
    let text = timeout_error("worker-one", 30, last.as_ref()).to_string();
    assert!(
        text.contains("no fresh host snapshot from worker-one within 30 s"),
        "{text}"
    );
    assert!(text.contains("1200 s old (stale)"), "{text}");
    // No snapshot at all, and read errors: the wait still ends.
    let mut failing = || Err(CoorError::BrokerUnreachable("down".into()));
    let last = wait_for(
        40,
        Duration::from_millis(20),
        Duration::from_millis(5),
        &mut failing,
    )
    .unwrap_err();
    assert!(last.is_none());
    let text = timeout_error("worker-one", 1, None).to_string();
    assert!(text.contains("the broker has no snapshot of it"), "{text}");
}

#[test]
fn a_later_heartbeat_snapshot_does_not_hide_the_answer() {
    let read = json!({
        "snapshot": {"reply_to": null, "host": "lab-7"},
        "answers": [{"reply_to": 41}, {"reply_to": 40, "host": "lab-7"}],
    });
    assert_eq!(fresh(&read, 40).unwrap()["reply_to"], 40);
    assert!(fresh(&read, 39).is_none());
}

#[test]
fn a_kept_poll_is_answered_only_for_its_own_seq() {
    let me = reader(Some("worker-one"));
    let poll = json!({"kind": "command", "to": "worker-one", "command": {"cmd": "metrics", "args": ["worker-one"]}});
    let mut host = MonitorHost::default();
    host.see(&poll, &envelope("lead", "worker-one"), &me);
    // Another message comes next (the delivery of seq 7 failed): the kept poll is dropped.
    let text = json!({"kind": "msg", "to": "all", "body": "hi"});
    host.see(
        &text,
        &Envelope {
            seq: 8,
            ..envelope("lead", "all")
        },
        &me,
    );
    assert!(host.poll.is_none());
    host.see(&poll, &envelope("lead", "worker-one"), &me);
    assert_eq!(host.poll.as_ref().map(|p| p.0), Some(7));
}

#[test]
fn an_old_poll_is_not_answered() {
    assert!(age("2020-01-01T00:00:00Z").is_some_and(|age| age > MAX_POLL_AGE));
    let now = jiff::Timestamp::now().to_string();
    assert!(age(&now).is_some_and(|age| age < MAX_POLL_AGE));
    assert!(age("not a time").is_none());
}

/// Settings with a home of their own and this `[host]` table.
fn settings_with(name: &str, host: &str) -> Settings {
    let home = std::env::temp_dir().join(format!("coor-poll-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(
        home.join("config.toml"),
        format!("worker_url = \"http://127.0.0.1:1\"\nchannel = \"acme/widgets\"\nagent_id = \"worker-one\"\n[host]\nlabel = \"lab-7\"\n{host}"),
    )
    .unwrap();
    let flags = settings::Overrides {
        home: Some(home.to_string_lossy().into_owned()),
        ..Default::default()
    };
    settings::load(&flags, &|_| None).unwrap()
}

/// Issue #679: an older broker refuses the field, so only a broker with the feature gets it.
#[test]
fn the_free_builds_go_out_only_to_a_broker_that_takes_them() {
    let words = if cfg!(windows) {
        "[\"cmd\", \"/C\", \"echo 2\"]"
    } else {
        "[\"echo\", \"2\"]"
    };
    let settings = settings_with("free", &format!("free_builds = {words}\n"));
    let (sent, why) = body(&settings, None, true).unwrap();
    assert_eq!((&sent["free_builds"], why), (&json!(2), None));
    let (sent, why) = body(&settings, None, false).unwrap();
    assert_eq!((sent.get("free_builds"), why), (None, None));

    let mut host = MonitorHost::default();
    for (features, on, free) in [
        (json!(["free-builds", "host-metrics"]), true, true),
        (json!(["host-metrics"]), true, false),
        (json!([]), false, false),
    ] {
        assert_eq!(
            host.connect(&json!({"features": features}), &settings),
            None
        );
        assert_eq!((host.on, host.free), (on, free), "{features}");
    }
    let _ = std::fs::remove_dir_all(&settings.home);
}

/// Issue #679: a build queue that does not answer costs the number only, never the snapshot.
#[test]
fn a_failed_command_leaves_the_field_out_and_gives_one_note() {
    let settings = settings_with("failed", "free_builds = [\"coor-no-such-program-679\"]\n");
    let (sent, why) = body(&settings, None, true).unwrap();
    assert_eq!(sent.get("free_builds"), None);
    assert_eq!(sent["host"], "lab-7");
    let why = why.unwrap();
    assert!(
        why.starts_with("no number of free builds: cannot run coor-no-such-program-679"),
        "{why}"
    );
    let mut host = MonitorHost::default();
    assert_eq!(host.tell(Some(why.clone())), Some(why.clone()));
    assert_eq!(host.tell(Some(why.clone())), None);
    // After a good number the same failure is a new fact.
    assert_eq!(host.tell(None), None);
    assert_eq!(host.tell(Some(why.clone())), Some(why));
    let _ = std::fs::remove_dir_all(&settings.home);
}
