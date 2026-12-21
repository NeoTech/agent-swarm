//! Tests of the options of `coor monitor` and `coor send` (args.rs).

use super::*;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| w.to_string()).collect()
}

#[test]
fn monitor_options() {
    let args = parse_monitor(&words(&[
        "--once",
        "--all",
        "--from",
        "12",
        "--channel=a/b",
    ]))
    .unwrap();
    assert!(args.once && args.all);
    assert_eq!(args.from, Some(12));
    assert_eq!(args.channels, ["a/b"]);
    assert!(!args.release_on_hold);
    // Issue #528: the flag takes no value.
    let args = parse_monitor(&words(&["--release-on-hold"])).unwrap();
    assert!(args.release_on_hold);
    let err = parse_monitor(&words(&["--release-on-hold=yes"])).unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert!(MONITOR_USAGE.contains("--release-on-hold"));
    assert_eq!(parse_monitor(&[]).unwrap(), MonitorArgs::default());
    assert!(parse_monitor(&words(&["--help"])).unwrap().help);
}

#[test]
fn monitor_refuses_bad_words() {
    for bad in [
        vec!["--frm", "1"],
        vec!["--from"],
        vec!["--from", "x"],
        vec!["--from", "-1"],
        vec!["--once=yes"],
        vec!["extra"],
    ] {
        let err = parse_monitor(&words(&bad)).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{bad:?}");
    }
}

#[test]
fn send_options_and_message() {
    let args = parse_send(&words(&["--to", "group:worker", "main", "is", "green"])).unwrap();
    assert_eq!(args.to.as_deref(), Some("group:worker"));
    assert_eq!(args.message, "main is green");
    assert_eq!(args.nonce, None);
    let args = parse_send(&words(&["--nonce=retry-key_0001", "again"])).unwrap();
    assert_eq!(args.nonce.as_deref(), Some("retry-key_0001"));
    assert_eq!(
        parse_send(&words(&["x", "--nonce"]))
            .unwrap_err()
            .exit_code(),
        2
    );
    let args = parse_send(&words(&[
        "--home",
        "/x",
        "--worker-url",
        "https://a.dev",
        "--agent-id",
        "me",
        "--",
        "--not-an-option",
    ]))
    .unwrap();
    assert_eq!(args.message, "--not-an-option");
    assert_eq!(args.overrides.home.as_deref(), Some("/x"));
    assert_eq!(args.overrides.worker_url.as_deref(), Some("https://a.dev"));
    assert_eq!(args.overrides.agent_id.as_deref(), Some("me"));
}

#[test]
fn send_needs_a_message() {
    assert_eq!(parse_send(&[]).unwrap_err().exit_code(), 2);
    assert_eq!(parse_send(&words(&["--to"])).unwrap_err().exit_code(), 2);
    assert_eq!(
        parse_send(&words(&["--bogus", "x"]))
            .unwrap_err()
            .exit_code(),
        2
    );
    assert!(parse_send(&words(&["--help"])).unwrap().help);
}

#[test]
fn send_notify_is_a_flag_without_a_value_and_not_for_flush() {
    assert!(!parse_send(&words(&["hello"])).unwrap().notify);
    let args = parse_send(&words(&["--notify", "--to", "all", "release", "out"])).unwrap();
    assert!(args.notify);
    assert_eq!(args.message, "release out");
    for bad in [
        vec!["--notify=yes", "hello"],
        vec!["--flush", "--notify"],
        vec!["--notify"],
    ] {
        let err = parse_send(&words(&bad)).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{bad:?}");
    }
    assert_eq!(
        parse_send(&words(&["--", "--notify"])).unwrap(),
        SendArgs {
            message: "--notify".into(),
            ..SendArgs::default()
        }
    );
}

#[test]
fn send_direct_needs_one_agent_and_marks_the_body() {
    let args = parse_send(&words(&[
        "--direct", "--to", "boss-1", "run", "the", "tests",
    ]))
    .unwrap();
    assert!(args.direct);
    assert_eq!(args.to.as_deref(), Some("boss-1"));
    assert_eq!(args.message, "DIRECT run the tests");
    assert!(!parse_send(&words(&["hello"])).unwrap().direct);
    for bad in [
        vec!["--direct", "hello"],
        vec!["--direct", "--to", "all", "hello"],
        vec!["--direct", "--to", "group:worker", "hello"],
        vec!["--direct=yes", "--to", "boss-1", "hello"],
        vec!["--flush", "--direct"],
        vec!["--direct", "--to", "boss-1"],
    ] {
        let err = parse_send(&words(&bad)).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{bad:?}");
    }
    assert!(parse_send(&words(&["--direct", "--help"])).unwrap().help);
}
