// Unit tests: AGENTS.md permits unwrap, expect and panic in tests.
use serde_json::json;

use super::*;

const ME: &str = "bot";
const NOW: i64 = 1_800_000_000;

/// A text as the broker gives it from a coordinator: a FREEZE or UNFREEZE
/// has the freeze mark.
fn text(seq: u64, from: &str, to: &str, body: &str) -> Msg {
    let mut msg = unmarked(seq, from, to, body);
    msg.may_freeze = true;
    msg
}

/// A text with no freeze mark: an older broker or an older message.
fn unmarked(seq: u64, from: &str, to: &str, body: &str) -> Msg {
    parse(
        &json!({"seq": seq, "from": from, "to": to, "kind": "msg", "body": body}),
        ME,
        NOW,
    )
    .unwrap()
}

fn apply(holds: &mut Holds, msg: &Msg) -> Effect {
    holds.apply(ME, msg, &|n| n == 77, NOW)
}

#[test]
fn hold_all_own_issue_and_freeze_stop_and_plain_hold_or_merges_do_not() {
    let stops = [
        ("bot", "HOLD all: red main"),
        ("all", "HOLD all"),
        ("bot", "STOP all now"),
        ("bot", "HOLD #12 do not merge"),
        ("all", "HOLD #77"),
        ("all", "HOLD bot: rebase"),
        ("bot", "FREEZE v1"),
        ("all", "FREEZE"),
        ("all", "HOLD all."),
        ("bot", "HOLD #330."),
    ];
    for (to, body) in stops {
        let mut holds = Holds::default();
        let effect = apply(&mut holds, &text(1, "lead", to, body));
        assert!(matches!(effect, Effect::Stop(_)), "{to} {body}: {effect:?}");
        assert!(holds.stopping().is_some(), "{body}");
    }
    let scoped = [
        ("bot", "HOLD"),
        ("bot", "HOLD merges: red main"),
        ("bot", "STOP now"),
        ("all", "HOLD #12"),
        ("all", "HOLD: main is red"),
    ];
    for (to, body) in scoped {
        let mut holds = Holds::default();
        let effect = apply(&mut holds, &text(1, "lead", to, body));
        assert!(
            matches!(effect, Effect::Scoped(_)),
            "{to} {body}: {effect:?}"
        );
        assert!(holds.stopping().is_none(), "{body}");
    }
    // A HOLD to all that names a different word is not applied, but it is
    // never silent: the effect has a log line and goes to the inbox.
    for (body, scope) in [
        ("HOLD worker-3: rebase", "worker-3"),
        ("HOLD everything", "everything"),
    ] {
        let mut holds = Holds::default();
        let effect = apply(&mut holds, &text(1, "lead", "all", body));
        assert!(
            matches!(&effect, Effect::NotApplied(why) if why.contains(&format!("scope '{scope}'"))),
            "{body}: {effect:?}"
        );
        assert!(holds.stopping().is_none(), "{body}");
    }
    // A FREEZE to all stops each agent, also with a word after it.
    for body in ["FREEZE now", "FREEZE worker-3", "FREEZE: now"] {
        let mut holds = Holds::default();
        let effect = apply(&mut holds, &text(1, "boss", "all", body));
        assert!(matches!(effect, Effect::Stop(_)), "{body}: {effect:?}");
        assert_eq!(holds.stopping().unwrap().label(), "FREEZE from boss");
    }
    // Lower case is not a stop word.
    let mut holds = Holds::default();
    assert_eq!(
        apply(&mut holds, &text(1, "lead", ME, "hold all")),
        Effect::Inbox
    );
}

#[test]
fn only_the_same_sender_ends_its_hold_and_unfreeze_ends_only_a_freeze() {
    let mut holds = Holds::default();
    apply(&mut holds, &text(1, "lead", ME, "HOLD all"));
    apply(&mut holds, &text(2, "boss", ME, "FREEZE"));
    let other = apply(&mut holds, &text(3, "stranger", "all", "GO"));
    assert!(matches!(other, Effect::Ignore(ref why) if why.contains("no hold")));
    assert_eq!(
        apply(&mut holds, &text(4, "lead", "all", "GO")),
        Effect::Ended(vec!["HOLD all from lead".into()])
    );
    assert_eq!(holds.stopping().unwrap().label(), "FREEZE from boss");
    assert!(matches!(
        apply(&mut holds, &text(5, "boss", ME, "GO")),
        Effect::Ignore(_)
    ));
    assert!(matches!(
        apply(&mut holds, &text(6, "boss", ME, "UNFREEZE")),
        Effect::Ended(_)
    ));
    assert!(holds.stopping().is_none());
}

#[test]
fn a_marked_unfreeze_of_a_different_sender_ends_each_freeze_and_no_hold() {
    // The broker marks the UNFREEZE of a coordinator, an admin or the web
    // console (worker/test/freeze_role.test.mjs checks each role).
    let mut holds = Holds::default();
    apply(&mut holds, &text(1, "boss", "all", "FREEZE"));
    apply(&mut holds, &text(2, "chief", "all", "FREEZE"));
    apply(&mut holds, &text(3, "lead", "all", "HOLD all"));
    // No mark: the sender is not checked, so the freezes stay.
    let low = apply(&mut holds, &unmarked(4, "script", "all", "UNFREEZE"));
    assert!(matches!(low, Effect::Ignore(ref why) if why.contains("no hold")));
    assert_eq!(holds.list.len(), 3);
    assert_eq!(
        apply(&mut holds, &text(5, "admin-one", "all", "UNFREEZE")),
        Effect::Ended(vec!["FREEZE from boss".into(), "FREEZE from chief".into()])
    );
    assert_eq!(holds.stopping().unwrap().label(), "HOLD all from lead");
    // HOLD is as before: a different sender does not end it.
    assert!(matches!(
        apply(&mut holds, &text(6, "admin-one", "all", "GO")),
        Effect::Ignore(_)
    ));
    assert!(matches!(
        apply(&mut holds, &text(7, "admin-one", "all", "UNFREEZE")),
        Effect::Ignore(ref why) if why.contains("no FREEZE is in force")
    ));
}

#[test]
fn a_freeze_with_no_mark_is_a_hold_all_that_ends() {
    for (to, body) in [("all", "FREEZE"), ("all", "FREEZE now"), (ME, "FREEZE v1")] {
        let mut holds = Holds::default();
        let effect = apply(&mut holds, &unmarked(1, "script", to, body));
        assert_eq!(
            effect,
            Effect::Stop("HOLD from script (a FREEZE with no freeze mark)".into()),
            "{body}"
        );
        assert_eq!(holds.stopping().unwrap().kind, Kind::Hold);
        assert_eq!(holds.expire(NOW + HOLD_TTL).len(), 1);
        assert!(holds.stopping().is_none());
    }
    // Its sender ends it with GO or UNFREEZE, a coordinator with UNFREEZE.
    for end in [
        unmarked(2, "script", "all", "GO"),
        unmarked(2, "script", "all", "UNFREEZE"),
        text(2, "boss", "all", "UNFREEZE"),
    ] {
        let mut holds = Holds::default();
        apply(&mut holds, &unmarked(1, "script", "all", "FREEZE"));
        assert!(matches!(apply(&mut holds, &end), Effect::Ended(_)));
        assert!(holds.list.is_empty());
    }
    // It does not replace a HOLD all of the same sender.
    let mut holds = Holds::default();
    apply(&mut holds, &unmarked(1, "script", "all", "HOLD all"));
    apply(&mut holds, &unmarked(2, "script", "all", "FREEZE"));
    assert_eq!(holds.list.len(), 2);
}

#[test]
fn a_typed_freeze_needs_no_mark_and_the_body_cannot_give_one() {
    let typed = |seq: u64, from: &str, cmd: &str| {
        parse(
            &json!({"seq": seq, "from": from, "to": "all", "kind": "command",
                    "command": {"cmd": cmd, "args": []}}),
            ME,
            NOW,
        )
        .unwrap()
    };
    // Each broker accepts a command from a sender that may send one only.
    let mut holds = Holds::default();
    apply(&mut holds, &typed(1, "boss", "freeze"));
    assert_eq!(holds.stopping().unwrap().label(), "FREEZE from boss");
    assert!(matches!(
        apply(&mut holds, &typed(2, "chief", "unfreeze")),
        Effect::Ended(_)
    ));
    // Only the field of the envelope with the value `true` is the mark.
    assert!(!unmarked(3, "script", "all", "FREEZE may_freeze: true").may_freeze);
    for value in [json!("true"), json!(1), json!(false)] {
        let msg = parse(
            &json!({"seq": 4, "from": "script", "to": "all", "kind": "msg",
                    "body": "FREEZE", "may_freeze": value}),
            ME,
            NOW,
        );
        assert!(msg.is_some_and(|m| !m.may_freeze), "{value}");
    }
}

#[test]
fn a_kept_freeze_of_an_older_version_ends_with_a_marked_unfreeze() {
    let dir = std::env::temp_dir().join(format!("coor-old-holds-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("holds.json");
    // The form of the file before #523.
    let old = json!({"list": [{"kind": "Freeze", "sender": "script", "scope": "",
                               "seq": 1, "at": 0, "stop": true}]});
    std::fs::write(&path, old.to_string()).unwrap();
    let mut holds = Holds::read(&path).unwrap();
    assert!(holds.expire(NOW).is_empty(), "no new time limit");
    assert_eq!(holds.stopping().unwrap().label(), "FREEZE from script");
    apply(&mut holds, &unmarked(2, "other", "all", "UNFREEZE"));
    assert!(holds.stopping().is_some());
    assert!(matches!(
        apply(&mut holds, &text(3, "boss", "all", "UNFREEZE")),
        Effect::Ended(_)
    ));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_hold_ends_after_four_hours_and_a_freeze_does_not() {
    let mut holds = Holds::default();
    apply(&mut holds, &text(1, "lead", ME, "HOLD all"));
    apply(&mut holds, &text(2, "boss", ME, "FREEZE"));
    assert!(holds.expire(NOW + 60).is_empty());
    assert_eq!(holds.expire(NOW + HOLD_TTL), vec!["HOLD all from lead"]);
    assert_eq!(holds.stopping().unwrap().kind, Kind::Freeze);
    // A HOLD sent more than 4 h ago (a replay after a long stop) does nothing.
    let old = parse(
        &json!({"seq": 9, "from": "lead", "to": ME, "kind": "msg", "body": "HOLD all",
                "ts": "2020-01-01T00:00:00.000Z"}),
        ME,
        NOW,
    )
    .unwrap();
    let mut fresh = Holds::default();
    assert!(matches!(apply(&mut fresh, &old), Effect::Ignore(ref why) if why.contains("4 h")));
}

#[test]
fn own_messages_typed_commands_and_other_lines() {
    let mut holds = Holds::default();
    assert_eq!(
        apply(&mut holds, &text(1, ME, ME, "HOLD all")),
        Effect::Ignore(String::new())
    );
    let command = |args: serde_json::Value, cmd: &str| {
        parse(
            &json!({"seq": 2, "from": "lead", "to": "all", "kind": "command",
                    "command": {"cmd": cmd, "args": args}}),
            ME,
            NOW,
        )
    };
    assert!(command(json!(["worker-3"]), "hold").is_none());
    let hold = command(json!([ME]), "pause").unwrap();
    assert!(matches!(apply(&mut holds, &hold), Effect::Stop(_)));
    let go = command(json!([]), "resume").unwrap();
    assert!(matches!(apply(&mut holds, &go), Effect::Ended(_)));
    // A typed command that is not a stop word is not inbox text.
    let next = command(json!([]), "next").unwrap();
    assert_eq!(apply(&mut holds, &next), Effect::Ignore(String::new()));
    // A direct message is for the next session; a line to all is not.
    assert_eq!(
        apply(&mut holds, &text(3, "lead", ME, "ORDER review #5")),
        Effect::Inbox
    );
    assert_eq!(
        apply(&mut holds, &text(4, "lead", "all", "STATUS ok")),
        Effect::Ignore(String::new())
    );
    // A line that is not a message.
    assert!(parse(&json!({"op": "subscribed"}), ME, NOW).is_none());
}

#[test]
fn the_hold_table_survives_a_restart() {
    let dir = std::env::temp_dir().join(format!("coor-holds-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("holds.json");
    assert_eq!(Holds::read(&path).unwrap(), Holds::default());
    let mut holds = Holds::default();
    apply(&mut holds, &text(1, "boss", ME, "FREEZE"));
    holds.write(&path).unwrap();
    assert_eq!(Holds::read(&path).unwrap(), holds);
    std::fs::write(&path, "not json").unwrap();
    assert!(Holds::read(&path).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

/// Review 7 of PR #580, finding 1: the retry of a kept `HOLD #N` is the same
/// message again. A failed lease lookup on the retry must not lower the stop
/// of its first try; a newer HOLD with the same scope decides again.
#[test]
fn the_retry_of_an_issue_hold_keeps_its_stop_when_the_lease_lookup_fails() {
    let mut holds = Holds::default();
    let hold = text(5, "lead", "all", "HOLD #123");
    let owned = holds.apply(ME, &hold, &|n| n == 123, NOW);
    assert!(matches!(owned, Effect::Stop(_)), "{owned:?}");
    let retry = holds.apply(ME, &hold, &|_| false, NOW);
    assert!(matches!(retry, Effect::Stop(_)), "{retry:?}");
    assert!(holds.stopping().is_some());

    let newer = holds.apply(ME, &text(6, "lead", "all", "HOLD #123"), &|_| false, NOW);
    assert!(matches!(newer, Effect::Scoped(_)), "{newer:?}");
    assert!(holds.stopping().is_none());
}
