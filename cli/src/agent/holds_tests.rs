// Unit tests: AGENTS.md permits unwrap, expect and panic in tests.
use serde_json::json;

use super::*;

const ME: &str = "bot";
const NOW: i64 = 1_800_000_000;

fn text(seq: u64, from: &str, to: &str, body: &str) -> Msg {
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
