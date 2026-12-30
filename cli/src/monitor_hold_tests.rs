// Unit tests: AGENTS.md permits unwrap, expect and panic in tests.
use serde_json::json;

use super::*;
use crate::agent::holds::HOLD_TTL;

const ME: &str = "bot";
const NOW: i64 = 1_800_000_000;

fn reader() -> Reader {
    Reader {
        agent_id: Some(ME.into()),
        groups: vec!["worker".into()],
        all: false,
    }
}

fn on() -> HoldRelease {
    HoldRelease {
        on: true,
        ..HoldRelease::default()
    }
}

/// Give one text message to the tracker at the time `now`.
fn see(hold: &mut HoldRelease, seq: u64, from: &str, to: &str, body: &str, now: i64) -> bool {
    // As the broker gives a FREEZE or UNFREEZE of a coordinator.
    let value = json!({"seq": seq, "from": from, "to": to, "kind": "msg", "body": body,
        "may_freeze": body.contains("FREEZE")});
    let envelope = Envelope {
        seq,
        from: from.into(),
        to: to.into(),
        line: value.to_string(),
    };
    hold.see_at(&value, &envelope, &reader(), now)
}

#[test]
fn a_stopping_hold_with_no_session_is_due_and_a_session_keeps_its_leases() {
    for (to, body, label) in [
        ("all", "HOLD all: the week is used up", "HOLD all from lead"),
        ("group:worker", "HOLD all", "HOLD all from lead"),
        ("bot", "STOP all", "HOLD all from lead"),
        ("all", "HOLD bot", "HOLD bot from lead"),
        ("bot", "HOLD #12 do not merge", "HOLD #12 from lead"),
        ("all", "FREEZE now", "FREEZE from lead"),
    ] {
        let mut hold = on();
        assert!(see(&mut hold, 1, "lead", to, body, NOW), "{to} {body}");
        assert_eq!(hold.due(true, NOW), None, "{body}: a session runs");
        assert_eq!(hold.due(false, NOW).as_deref(), Some(label), "{body}");
        // The hold stays in force: the next heartbeat releases a lease that came later.
        assert_eq!(hold.due(false, NOW + 300).as_deref(), Some(label));
    }
}

#[test]
fn without_the_flag_no_message_makes_a_release_due() {
    let mut hold = HoldRelease::default();
    assert!(!see(&mut hold, 1, "lead", "all", "HOLD all", NOW));
    assert!(!see(&mut hold, 2, "boss", ME, "FREEZE", NOW));
    assert_eq!(hold.due(false, NOW), None);
    assert!(hold.holds.list.is_empty());
}

#[test]
fn a_hold_that_does_not_stop_the_agent_releases_nothing() {
    for (from, to, body) in [
        ("lead", "bot", "HOLD"),
        ("lead", "bot", "HOLD merges: main is red"),
        // The monitor does not know the issues of its agent: `HOLD #N` to all does not stop.
        ("lead", "all", "HOLD #12"),
        ("lead", "all", "HOLD other-agent"),
        ("lead", "bot", "STATUS all is well"),
        // A message for a different agent or group, and the own message.
        ("lead", "other-agent", "HOLD all"),
        ("lead", "group:reviewer", "HOLD all"),
        (ME, "all", "HOLD all"),
    ] {
        let mut hold = on();
        assert!(!see(&mut hold, 1, from, to, body, NOW), "{to} {body}");
        assert_eq!(hold.due(false, NOW), None, "{from} {to} {body}");
    }
}

#[test]
fn a_message_for_a_different_agent_does_not_count_with_all() {
    let mut hold = on();
    let value =
        json!({"seq": 1, "from": "lead", "to": "other-agent", "kind": "msg", "body": "FREEZE"});
    let envelope = Envelope {
        seq: 1,
        from: "lead".into(),
        to: "other-agent".into(),
        line: value.to_string(),
    };
    let all = Reader {
        all: true,
        ..reader()
    };
    assert!(!hold.see_at(&value, &envelope, &all, NOW));
    assert_eq!(hold.due(false, NOW), None);
}

#[test]
fn go_of_the_sender_ends_the_hold_and_a_go_of_a_different_sender_does_not() {
    let mut hold = on();
    assert!(see(&mut hold, 1, "lead", "all", "HOLD all", NOW));
    assert!(!see(&mut hold, 2, "stranger", "all", "GO", NOW));
    assert!(hold.due(false, NOW).is_some());
    assert!(see(&mut hold, 3, "lead", "all", "GO", NOW));
    assert_eq!(hold.due(false, NOW), None);
    // UNFREEZE ends a FREEZE; GO does not.
    assert!(see(&mut hold, 4, "boss", ME, "FREEZE", NOW));
    assert!(!see(&mut hold, 5, "boss", ME, "GO", NOW));
    assert!(hold.due(false, NOW).is_some());
    assert!(see(&mut hold, 6, "boss", ME, "UNFREEZE", NOW));
    assert_eq!(hold.due(false, NOW), None);
}

#[test]
fn a_hold_ends_after_four_hours_and_a_freeze_stays() {
    let mut hold = on();
    assert!(see(&mut hold, 1, "lead", "all", "HOLD all", NOW));
    assert!(hold.due(false, NOW + HOLD_TTL - 1).is_some());
    assert_eq!(hold.due(false, NOW + HOLD_TTL), None);
    assert!(see(&mut hold, 2, "boss", "all", "FREEZE", NOW));
    assert_eq!(
        hold.due(false, NOW + 10 * HOLD_TTL).as_deref(),
        Some("FREEZE from boss")
    );
    // A HOLD of a replay that is older than 4 h is not applied.
    let mut late = on();
    let value = json!({"seq": 1, "from": "lead", "to": "all", "kind": "msg", "body": "HOLD all",
        "ts": "2026-01-01T00:00:00Z"});
    let envelope = Envelope {
        seq: 1,
        from: "lead".into(),
        to: "all".into(),
        line: value.to_string(),
    };
    assert!(!late.see_at(&value, &envelope, &reader(), NOW));
    assert_eq!(late.due(false, NOW), None);
}

#[test]
fn a_typed_hold_command_counts_only_when_it_names_no_agent_or_this_agent() {
    let command = |args: serde_json::Value| {
        let value = json!({"seq": 1, "from": "lead", "to": "all", "kind": "command",
            "command": {"cmd": "hold", "args": args}});
        let envelope = Envelope {
            seq: 1,
            from: "lead".into(),
            to: "all".into(),
            line: value.to_string(),
        };
        let mut hold = on();
        hold.see_at(&value, &envelope, &reader(), NOW) && hold.due(false, NOW).is_some()
    };
    assert!(command(json!([])));
    assert!(command(json!([ME])));
    assert!(!command(json!(["other-agent"])));
}

#[test]
fn only_a_typed_hold_permits_a_release() {
    let mut hold = on();
    // The `from` of a text is the agent id of the token: a `sender` token can
    // have the agent id of the holder of coordinator:main. The text is data.
    assert!(see(&mut hold, 1, "lead", "all", "HOLD all", NOW));
    assert!(hold.due(false, NOW).is_some(), "the hold stops the agent");
    assert_eq!(hold.authorized(), None, "a text HOLD permits no release");
    let value = json!({"seq": 2, "from": "boss", "to": "all", "kind": "command",
        "command": {"cmd": "freeze", "args": []}});
    let envelope = Envelope {
        seq: 2,
        from: "boss".into(),
        to: "all".into(),
        line: value.to_string(),
    };
    assert!(hold.see_at(&value, &envelope, &reader(), NOW));
    assert_eq!(hold.authorized().as_deref(), Some("FREEZE from boss"));
    // The UNFREEZE ends the typed hold: its seq does not stay.
    assert!(see(&mut hold, 3, "boss", "all", "UNFREEZE", NOW));
    assert_eq!(hold.authorized(), None);
    assert!(hold.typed.list.is_empty());
}

/// A typed FREEZE of `boss` with the seq `seq`.
fn typed_freeze(hold: &mut HoldRelease, seq: u64) {
    let value = json!({"seq": seq, "from": "boss", "to": "all", "kind": "command",
        "command": {"cmd": "freeze", "args": []}});
    let envelope = Envelope {
        seq,
        from: "boss".into(),
        to: "all".into(),
        line: value.to_string(),
    };
    assert!(hold.see_at(&value, &envelope, &reader(), NOW));
}

#[test]
fn a_text_stop_of_the_same_sender_does_not_replace_a_typed_hold() {
    let mut hold = on();
    typed_freeze(&mut hold, 1);
    assert!(see(&mut hold, 2, "boss", "all", "FREEZE", NOW));
    assert_eq!(hold.authorized().as_deref(), Some("FREEZE from boss"));
    // A text UNFREEZE of the sender still ends the two.
    assert!(see(&mut hold, 3, "boss", "all", "UNFREEZE", NOW));
    assert_eq!(hold.authorized(), None);
    assert_eq!(hold.due(false, NOW), None);
}

#[test]
fn a_text_hold_does_not_make_a_typed_hold_last_longer() {
    let mut hold = on();
    let value = json!({"seq": 1, "from": "lead", "to": "all", "kind": "command",
        "command": {"cmd": "hold", "args": []}});
    let envelope = Envelope {
        seq: 1,
        from: "lead".into(),
        to: "all".into(),
        line: value.to_string(),
    };
    assert!(hold.see_at(&value, &envelope, &reader(), NOW));
    assert!(see(&mut hold, 2, "lead", "all", "HOLD all", NOW + 3600));
    assert!(hold.due(false, NOW + HOLD_TTL - 1).is_some());
    assert_eq!(hold.authorized().as_deref(), Some("HOLD all from lead"));
    // The text HOLD is still in force, but the typed one had its 4 hours.
    assert!(hold.due(false, NOW + HOLD_TTL).is_some());
    assert_eq!(hold.authorized(), None);
}

#[test]
fn a_subscribe_after_deleted_messages_drops_the_holds() {
    // A FREEZE, then the stream is lost; its UNFREEZE leaves the broker log
    // before the monitor connects again.
    for frame in [
        json!({"op": "subscribed", "after": 4, "first_seq": 9, "last_seq": 12}),
        json!({"op": "subscribed", "after": 4, "first_seq": 5, "last_seq": 12,
            "gap": {"from": 5, "to": 8}}),
    ] {
        let mut hold = on();
        typed_freeze(&mut hold, 4);
        let note = hold.subscribed(&frame).expect("a note");
        assert!(note.contains("dropped FREEZE from boss"), "{note}");
        assert_eq!(hold.due(false, NOW), None, "{frame}");
        assert_eq!(hold.authorized(), None);
        assert!(hold.typed.list.is_empty());
        assert_eq!(hold.live_at, Some(12));
        // Nothing more to drop: no second note.
        assert_eq!(hold.deleted(), None);
    }
    // A subscribe with no deleted message keeps the hold.
    let mut hold = on();
    typed_freeze(&mut hold, 4);
    let frame = json!({"op": "subscribed", "after": 4, "first_seq": 1, "last_seq": 12});
    assert_eq!(hold.subscribed(&frame), None);
    assert_eq!(hold.authorized().as_deref(), Some("FREEZE from boss"));
    // A gap of the replay route drops it too.
    assert!(hold.deleted().is_some());
    assert_eq!(hold.due(false, NOW), None);
}

#[test]
fn a_record_that_cannot_be_read_keeps_the_leases_and_gives_one_note() {
    let dir = std::env::temp_dir().join(format!("coor-hold-record-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let record = dir.join("watch.txt");
    let mut hold = on();
    assert!(see(&mut hold, 1, "lead", "all", "HOLD all", NOW));
    assert_eq!(hold.session(&record), (false, None), "a missing record");
    // A folder at the path of the record: the read fails, and not with NotFound.
    std::fs::create_dir(&record).unwrap();
    let (session, note) = hold.session(&record);
    assert!(session, "the leases stay");
    let note = note.unwrap();
    assert!(
        note.starts_with("could not read the session watch record (")
            && note.ends_with("); the leases stay"),
        "{note}"
    );
    assert!(!note.contains("watch.txt"), "the note has no path: {note}");
    assert_eq!(hold.due(session, NOW), None);
    assert_eq!(hold.session(&record), (true, None), "one note only");
    // A read that works ends the state: a new failure is a new note.
    std::fs::remove_dir(&record).unwrap();
    assert_eq!(hold.session(&record), (false, None));
    assert!(hold.due(false, NOW).is_some());
    std::fs::create_dir(&record).unwrap();
    assert!(hold.session(&record).1.is_some());
    std::fs::remove_dir_all(&dir).unwrap();
}
