//! Tests of `coor status` and the listener rule of NeoTech/agent-swarm#268.
use super::*;
use crate::channel::Channel;
use crate::message::{parse_envelope, Envelope};

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| w.to_string()).collect()
}
fn action(list: &[&str]) -> Action {
    parse(&words(list), 1_000_000).unwrap().unwrap().0
}

#[test]
fn set_takes_each_state_and_the_optional_fields() {
    for state in STATES {
        assert_eq!(
            action(&["set", state]),
            Action::Set(json!({ "state": state }))
        );
    }
    assert_eq!(
        action(&[
            "set",
            "sleeping",
            "--until",
            "2026-12-03T09:43:00Z",
            "--text",
            "idle x5",
            "--last-result=RESULT: IDLE build slots full",
        ]),
        Action::Set(json!({
            "state": "sleeping",
            "until": "2026-12-03T09:43:00Z",
            "text": "idle x5",
            "last_result": "RESULT: IDLE build slots full",
        }))
    );
    assert_eq!(action(&["clear"]), Action::Clear(None));
    assert_eq!(
        action(&["clear", "--only", "stopped"]),
        Action::Clear(Some("stopped".into()))
    );
    assert!(parse(&words(&[]), 0).unwrap().is_none());
    assert!(parse(&words(&["--help"]), 0).unwrap().is_none());
}

#[test]
fn bad_words_are_usage_errors() {
    for list in [
        vec!["set"],
        vec!["set", "dreaming"],
        vec!["set", "session", "extra"],
        vec!["set", "session", "--only", "stopped"],
        vec!["clear", "--text", "x"],
        vec!["clear", "--only", "nap"],
        vec!["show"],
        vec!["set", "session", "--until", "tomorrow"],
        vec!["set", "session", "--until", "+5d"],
        vec!["set", "session", "--until", "+5é"],
        vec!["set", "session", "--until", "+99999h"],
        vec!["set", "session", "--text", "   "],
        vec!["set", "session", "--colour", "red"],
    ] {
        assert!(
            matches!(parse(&words(&list), 0), Err(CoorError::Usage(_))),
            "{list:?}"
        );
    }
}

#[test]
fn until_from_now_uses_the_local_clock() {
    // 1_000_000 s after 1970 is 1970-01-12T13:46:40Z.
    assert_eq!(until("+20m", 1_000_000).unwrap(), "1970-01-12T14:06:40Z");
    assert_eq!(until("+2h", 1_000_000).unwrap(), "1970-01-12T15:46:40Z");
    assert_eq!(
        until("2026-12-03T01:22:00-08:00", 0).unwrap(),
        "2026-12-03T01:22:00-08:00"
    );
}

#[test]
fn a_text_is_one_line_cut_at_200_characters_and_never_a_token() {
    assert_eq!(
        one_line("text", "  RESULT: DONE\nsecond line").unwrap(),
        "RESULT: DONE"
    );
    let long = one_line("text", &"é".repeat(300)).unwrap();
    assert_eq!(long.encode_utf16().count(), 200);
    assert!(long.ends_with('…'));
    let token = format!("coor1.0123456789abcdef.{}", "a".repeat(43));
    assert!(one_line("last-result", &format!("RESULT: {token}")).is_err());
    // A token that the cut would split is still refused.
    assert!(one_line("last-result", &format!("{}{token}", "x".repeat(170))).is_err());
    // A line of exactly 200 characters is not cut.
    assert_eq!(one_line("text", &"x".repeat(200)).unwrap(), "x".repeat(200));
}

#[test]
fn a_preflight_wait_sets_waiting_and_a_ready_clears_only_waiting() {
    assert_eq!(
        preflight_action(Some("disk 2.1 GB free, need 5 GB")),
        Action::Set(
            json!({ "state": "waiting", "text": "preflight WAIT: disk 2.1 GB free, need 5 GB" })
        )
    );
    assert_eq!(
        preflight_action(None),
        Action::Clear(Some("waiting".into()))
    );
    // A long reason is cut as for `--text`; a reason that the status cannot hold still sets `waiting`.
    let Action::Set(long) = preflight_action(Some(&"é".repeat(300))) else {
        panic!("a WAIT sets the status");
    };
    assert_eq!(long["text"].as_str().unwrap().encode_utf16().count(), 200);
    let token = format!("coor1.0123456789abcdef.{}", "a".repeat(43));
    assert_eq!(
        preflight_action(Some(&token)),
        Action::Set(json!({ "state": "waiting", "text": "preflight WAIT" }))
    );
}

#[test]
fn each_final_preflight_result_gives_its_status_action() {
    use crate::preflight::{wait_reason, Level, Outcome};
    // `coor preflight` sends the action of its final result (after the broker checks).
    let wait = Outcome::wait("no build slot", Some(600));
    assert_eq!(
        preflight_action(wait_reason(&wait)),
        Action::Set(json!({ "state": "waiting", "text": "preflight WAIT: no build slot" }))
    );
    let paused = Outcome::wait("paused by operator", Some(600));
    assert_eq!(
        preflight_action(wait_reason(&paused)),
        Action::Set(json!({ "state": "waiting", "text": "preflight WAIT: paused by operator" }))
    );
    for level in [Level::Full, Level::ReviewOnly] {
        assert_eq!(
            preflight_action(wait_reason(&Outcome::Ready(level))),
            Action::Clear(Some("waiting".into()))
        );
    }
}

fn envelope(value: &Value) -> Envelope {
    parse_envelope(value, &Channel::parse("NeoTech/Camcraft").unwrap()).unwrap()
}
fn message(from: &str, to: &str, body: &str) -> Value {
    json!({"v": 1, "seq": 7, "ts": "2026-12-03T00:15:00Z", "channel": "NeoTech/Camcraft",
        "from": from, "to": to, "kind": "msg", "body": body})
}
fn command(to: &str, cmd: &str, args: &[&str]) -> Value {
    let mut value = message("coordinator", to, "order");
    value["kind"] = json!("command");
    value["command"] = json!({ "cmd": cmd, "args": args });
    value
}
fn reader(all: bool) -> Reader {
    Reader {
        agent_id: Some("worker-1".into()),
        groups: vec!["build".into()],
        all,
    }
}
fn signal_of(value: &Value) -> Option<Signal> {
    signal(value, &envelope(value), &reader(false))
}

#[test]
fn hold_stop_and_freeze_set_stopped_with_the_sender_and_go_clears() {
    for word in ["HOLD", "STOP", "FREEZE", "HOLD:"] {
        let value = message("maintainer", "worker-1", &format!("{word} wait for #12"));
        let plain = word.trim_end_matches(':');
        assert_eq!(
            signal_of(&value),
            Some(Signal::Stop(format!("{plain} from maintainer")))
        );
    }
    assert_eq!(
        signal_of(&message("maintainer", "worker-1", "GO")),
        Some(Signal::Go)
    );
    assert_eq!(
        signal_action(&Signal::Stop("HOLD from maintainer".into())),
        Action::Set(json!({"state": "stopped", "text": "HOLD from maintainer"}))
    );
    assert_eq!(
        signal_action(&Signal::Go),
        Action::Clear(Some("stopped".into()))
    );
    // A typed command to all or to a group of this agent also counts.
    assert!(signal_of(&command("all", "hold", &[])).is_some());
    assert!(signal_of(&command("group:build", "freeze", &[])).is_some());
}

#[test]
fn other_messages_do_not_change_the_status() {
    for value in [
        message("maintainer", "worker-2", "HOLD"),
        message("maintainer", "group:docs", "HOLD"),
        // A text HOLD to all or a group can name a different agent: it does not count.
        message("maintainer", "all", "HOLD worker-3: rebase first"),
        message("maintainer", "group:build", "FREEZE"),
        message("worker-1", "all", "HOLD"),
        message("maintainer", "worker-1", "hold on, a question"),
        message("maintainer", "worker-1", "Please HOLD"),
        message("maintainer", "worker-1", "GOOD work"),
        message("maintainer", "worker-1", "PAUSE"),
        message("maintainer", "worker-1", ""),
    ] {
        assert_eq!(signal_of(&value), None, "{value}");
    }
    // --all prints each message, but the status follows only the messages for this agent.
    let other = message("maintainer", "worker-2", "HOLD");
    assert_eq!(signal(&other, &envelope(&other), &reader(true)), None);
    let anonymous = Reader::default();
    let mine = message("maintainer", "worker-1", "HOLD");
    assert_eq!(signal(&mine, &envelope(&mine), &anonymous), None);
}

#[test]
fn typed_commands_must_name_this_agent_when_they_have_arguments() {
    assert_eq!(
        signal_of(&command("all", "pause", &["worker-1"])),
        Some(Signal::Stop("PAUSE from coordinator".into()))
    );
    assert_eq!(signal_of(&command("all", "pause", &["worker-2"])), None);
    assert_eq!(
        signal_of(&command("worker-1", "hold", &[])),
        Some(Signal::Stop("HOLD from coordinator".into()))
    );
    assert_eq!(
        signal_of(&command("all", "resume", &["worker-1"])),
        Some(Signal::Go)
    );
    assert_eq!(signal_of(&command("worker-1", "review", &["12"])), None);
}

// Issue #387: `--watch <file>` is only for `set session`; the body has `watch: true` and never the path.
#[test]
fn watch_marks_a_session_and_keeps_the_path_off_the_body() {
    let Action::SetWatched { body, file } = action(&[
        "set",
        "session",
        "--watch",
        "session.log",
        "--text",
        "build",
    ]) else {
        panic!("not a watched session");
    };
    assert_eq!(
        body,
        json!({"state": "session", "watch": true, "text": "build"})
    );
    assert!(std::path::Path::new(&file).is_absolute(), "{file}");
    assert!(file.ends_with("session.log"));
    assert!(!body.to_string().contains("session.log"));
    let Action::SetWatched { file, .. } = action(&["set", "session", "--watch=/tmp/out.log"])
    else {
        panic!("not a watched session");
    };
    // An absolute path stays as it is (on Windows `/tmp/out.log` gets a drive, so compare with the same rule).
    let expected = std::path::absolute("/tmp/out.log").unwrap();
    assert_eq!(std::path::Path::new(&file), expected);
    // Without --watch the action stays a plain set.
    assert_eq!(
        action(&["set", "session"]),
        Action::Set(json!({"state": "session"}))
    );
    for list in [
        vec!["set", "sleeping", "--watch", "out.log"],
        vec!["clear", "--watch", "out.log"],
        vec!["set", "session", "--watch"],
        vec!["set", "session", "--watch", ""],
    ] {
        assert!(
            matches!(parse(&words(&list), 0), Err(CoorError::Usage(_))),
            "{list:?}"
        );
    }
}
