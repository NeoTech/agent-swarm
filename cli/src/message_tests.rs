//! Tests of the message envelope checks, with a fuzz run over changed and random input; rules from docs/protocol.md (sections 3, 4 and 6).

use super::*;
use serde_json::json;

fn channel() -> Channel {
    Channel::parse("NeoTech/Camcraft").unwrap()
}

fn good() -> Value {
    json!({"v":1,"seq":42,"ts":"2026-11-29T10:15:02.120Z","channel":"NeoTech/Camcraft",
           "from":"m5-coordinator","to":"group:worker","kind":"msg","body":"main is green"})
}

#[test]
fn accepts_the_protocol_example() {
    let env = parse_envelope(&good(), &channel()).unwrap();
    assert_eq!(env.seq, 42);
    assert_eq!(env.from, "m5-coordinator");
    assert_eq!(env.to, "group:worker");
    assert!(!env.line.contains('\n'));
    assert_eq!(serde_json::from_str::<Value>(&env.line).unwrap(), good());
}

#[test]
fn keeps_unknown_fields_and_escapes_newlines() {
    let mut value = good();
    value["future"] = json!(7);
    value["body"] = json!("line one\nline two");
    let env = parse_envelope(&value, &channel()).unwrap();
    assert!(env.line.contains("\"future\":7"));
    assert!(!env.line.contains('\n'));
}

#[test]
fn channel_case_is_ignored_but_a_different_channel_is_refused() {
    let mut value = good();
    value["channel"] = json!("neotech/camcraft");
    assert!(parse_envelope(&value, &channel()).is_ok());
    value["channel"] = json!("other/repo");
    assert!(parse_envelope(&value, &channel()).is_err());
}

#[test]
fn refuses_each_bad_field() {
    let cases: Vec<(&str, Value)> = vec![
        ("seq", json!(0)),
        ("seq", json!(-1)),
        ("seq", json!(1.5)),
        ("seq", json!("1")),
        ("seq", json!(9_007_199_254_740_992u64)),
        ("v", json!(2)),
        ("v", json!("1")),
        ("from", json!("Bad Id")),
        ("from", json!(7)),
        ("to", json!("group:")),
        ("to", json!("")),
        ("kind", json!("shout")),
        ("body", json!(null)),
        ("body", json!("x".repeat(MAX_BODY_BYTES + 1))),
        ("ts", json!(5)),
        ("channel", json!(null)),
    ];
    for (field, bad) in cases {
        let mut value = good();
        value[field] = bad.clone();
        let err = parse_envelope(&value, &channel()).unwrap_err();
        assert!(!err.reason().is_empty(), "{field} = {bad}");
        // Only a different version and an unknown kind can be read by a
        // newer coor. Each other bad field is malformed.
        let newer = matches!((field, &bad), ("v", Value::Number(_)) | ("kind", _));
        assert_eq!(
            matches!(err, Refusal::Unsupported(_)),
            newer,
            "{field} = {bad}"
        );
    }
    for field in ["v", "seq", "ts", "channel", "from", "to", "kind", "body"] {
        let mut value = good();
        value.as_object_mut().unwrap().remove(field);
        assert!(
            parse_envelope(&value, &channel()).is_err(),
            "missing {field}"
        );
    }
    assert!(parse_envelope(&json!([1, 2]), &channel()).is_err());
    assert!(parse_envelope(&json!("text"), &channel()).is_err());
}

#[test]
fn a_different_version_is_unsupported_also_when_other_fields_are_new() {
    // A newer protocol can change each field. The version decides first.
    let value = json!({"v":2,"seq":7,"payload":{"text":"x"}});
    let err = parse_envelope(&value, &channel()).unwrap_err();
    assert!(matches!(err, Refusal::Unsupported(_)), "{err:?}");
    assert!(err.reason().contains("version 2"), "{err:?}");
    let mut value = good();
    value["kind"] = json!("vote");
    value["from"] = json!("Bad Id");
    let err = parse_envelope(&value, &channel()).unwrap_err();
    assert!(matches!(err, Refusal::Unsupported(_)), "{err:?}");
    assert!(
        !err.reason().contains("vote"),
        "the content is not repeated"
    );
}

#[test]
fn kind_v_is_checked_against_the_kind_registry() {
    // #516: no kind_v (an older broker) and the known version pass.
    assert!(parse_envelope(&good(), &channel()).is_ok());
    let mut value = good();
    value["kind_v"] = json!(1);
    assert!(parse_envelope(&value, &channel()).is_ok());
    // A newer version of a kind is unsupported, with a clear reason.
    value["kind_v"] = json!(2);
    let err = parse_envelope(&value, &channel()).unwrap_err();
    assert!(matches!(err, Refusal::Unsupported(_)), "{err:?}");
    assert!(
        err.reason().contains("version 2 of the kind 'msg'"),
        "{err:?}"
    );
    // A newer event version passes: the reader of the event body checks it.
    let mut event = good();
    event["kind"] = json!("event");
    event["event"] = json!("queue_taken");
    event["kind_v"] = json!(9);
    assert!(parse_envelope(&event, &channel()).is_ok());
    // A bad kind_v is malformed.
    for bad in [json!(0), json!(-1), json!(1.5), json!("1"), json!(null)] {
        let mut value = good();
        value["kind_v"] = bad.clone();
        let err = parse_envelope(&value, &channel()).unwrap_err();
        assert!(matches!(err, Refusal::Malformed(_)), "{bad}: {err:?}");
    }
}

#[test]
fn all_is_an_address_but_not_an_agent_id() {
    assert!(is_address("all"));
    assert!(!is_agent_id("all"));
    assert!(is_agent_id("all-hands") && is_agent_id("a"));
    let mut value = good();
    value["from"] = json!("all");
    assert!(matches!(
        parse_envelope(&value, &channel()),
        Err(Refusal::Malformed(_))
    ));
}

#[test]
fn retry_key_form() {
    let long = "a".repeat(64);
    for ok in ["abcdefgh", "A-Z_a-z0-9", long.as_str()] {
        assert!(is_nonce(ok), "{ok}");
    }
    let too_long = "a".repeat(65);
    for bad in [
        "",
        "short12",
        "has space",
        "new\nline",
        "k\u{e9}y-k\u{e9}y",
        too_long.as_str(),
    ] {
        assert!(!is_nonce(bad), "{bad:?}");
    }
    assert!(is_nonce(&new_nonce().unwrap()));
}

#[test]
fn addresses() {
    for ok in ["all", "group:worker", "m5-worker-2", "a", "9.b_c-d"] {
        assert!(is_address(ok), "{ok}");
    }
    let long = "a".repeat(65);
    for bad in [
        "",
        "All",
        "group:",
        "group:Worker",
        "group:9x",
        "-a",
        "a b",
        "role:x",
        long.as_str(),
    ] {
        assert!(!is_address(bad), "{bad}");
    }
}

#[test]
fn body_limits() {
    assert!(check_body("hello").is_ok());
    assert!(check_body(&"x".repeat(MAX_BODY_BYTES)).is_ok());
    assert!(check_body("").is_err());
    assert!(check_body(&"x".repeat(MAX_BODY_BYTES + 1)).is_err());
    assert!(check_body("a\0b").is_err());
}

#[test]
fn reader_selects_by_address() {
    let reader = Reader {
        agent_id: Some("m5-worker-2".into()),
        groups: vec!["worker".into()],
        all: false,
    };
    let msg = |from: &str, to: &str| Envelope {
        seq: 1,
        from: from.into(),
        to: to.into(),
        line: String::new(),
    };
    assert!(reader.wants(&msg("other", "all")));
    assert!(reader.wants(&msg("other", "m5-worker-2")));
    assert!(reader.wants(&msg("other", "group:worker")));
    assert!(!reader.wants(&msg("other", "group:scout")));
    assert!(!reader.wants(&msg("other", "m5-worker-3")));
    assert!(!reader.wants(&msg("m5-worker-2", "all")), "own message");
    let all = Reader {
        all: true,
        ..reader
    };
    assert!(all.wants(&msg("m5-worker-2", "group:scout")));
    let anonymous = Reader::default();
    assert!(anonymous.wants(&msg("other", "all")));
    assert!(!anonymous.wants(&msg("other", "someone")));
}

#[test]
fn nonce_has_the_protocol_form_and_changes() {
    let a = new_nonce().unwrap();
    let b = new_nonce().unwrap();
    assert_eq!(a.len(), 32);
    assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(a, b);
}

/// A small fixed-seed generator (xorshift64), so that the run is the same each time.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn random_value(rng: &mut Rng, depth: u32) -> Value {
    match rng.below(if depth > 2 { 6 } else { 8 }) {
        0 => Value::Null,
        1 => json!(rng.below(3) == 0),
        2 => json!(rng.next() as i64),
        3 => json!(rng.next() % 100),
        4 => json!((rng.next() % 1000) as f64 / 2.0),
        5 => {
            let len = rng.below(12);
            let text: String = (0..len)
                .map(|_| char::from_u32((rng.next() % 0x2500) as u32).unwrap_or('?'))
                .collect();
            json!(text)
        }
        6 => Value::Array(
            (0..rng.below(4))
                .map(|_| random_value(rng, depth + 1))
                .collect(),
        ),
        _ => {
            let mut map = serde_json::Map::new();
            for _ in 0..rng.below(4) {
                map.insert(format!("k{}", rng.below(5)), random_value(rng, depth + 1));
            }
            Value::Object(map)
        }
    }
}

/// Property: a value that passes the check has every field in its rule, and
/// its line is one line that reads back to the same value. No input makes
/// the check panic.
#[test]
fn fuzz_changed_envelopes_never_panic_and_accepted_ones_obey_the_rules() {
    let fields = [
        "v", "seq", "ts", "channel", "from", "to", "kind", "body", "nonce", "extra",
    ];
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut accepted = 0u32;
    for _ in 0..20_000 {
        let mut value = good();
        for _ in 0..rng.below(3) {
            let field = fields[rng.below(fields.len())];
            if rng.below(4) == 0 {
                if let Some(map) = value.as_object_mut() {
                    map.remove(field);
                }
            } else {
                value[field] = random_value(&mut rng, 0);
            }
        }
        if rng.below(50) == 0 {
            value = random_value(&mut rng, 0);
        }
        if let Ok(env) = parse_envelope(&value, &channel()) {
            accepted += 1;
            assert!((1..=MAX_SEQ).contains(&env.seq));
            assert!(is_agent_id(&env.from));
            assert!(is_address(&env.to));
            assert!(!env.line.contains('\n') && !env.line.contains('\r'));
            assert_eq!(serde_json::from_str::<Value>(&env.line).unwrap(), value);
        }
    }
    assert!(
        accepted > 100,
        "the run must also cover accepted input: {accepted}"
    );
}

/// Random bytes as frame text: the JSON reader and the check give an error, never a panic.
#[test]
fn fuzz_random_text_never_panics() {
    const ALPHABET: &[u8] = b"{}[]\":,0123456789.-eE tfn\\u\x00\xffseqv";
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    for _ in 0..20_000 {
        let len = rng.below(64);
        let bytes: Vec<u8> = (0..len)
            .map(|_| ALPHABET[rng.below(ALPHABET.len())])
            .collect();
        let text = String::from_utf8_lossy(&bytes);
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            let _ = parse_envelope(&value, &channel());
            let _ = seq_of(&value);
        }
    }
}

#[test]
fn accepts_web_console_senders_without_permitting_them_as_agent_addresses() {
    for user in ["operator".to_string(), "all".to_string(), "a".repeat(32)] {
        let sender = format!("web-console:{user}");
        let mut value = good();
        value["from"] = json!(sender);
        assert_eq!(parse_envelope(&value, &channel()).unwrap().from, sender);
        assert!(!is_agent_id(&sender));
        assert!(!is_address(&sender));
    }
    for user in ["".to_string(), "Bad".to_string(), "a".repeat(33)] {
        let mut value = good();
        value["from"] = json!(format!("web-console:{user}"));
        assert!(parse_envelope(&value, &channel()).is_err());
    }
}

#[test]
fn accepts_acknowledgements_and_preserves_the_original_target() {
    let mut value = good();
    value["kind"] = json!("ack");
    value["reply_to"] = json!(12);
    value["body"] = json!("");
    value["from"] = json!("web-console:operator");
    let envelope = parse_envelope(&value, &channel()).unwrap();
    assert_eq!(envelope.seq, 42);
    assert_eq!(envelope.from, "web-console:operator");
    assert_eq!(
        serde_json::from_str::<Value>(&envelope.line).unwrap(),
        value
    );
}

#[test]
fn acknowledgements_require_a_valid_target_sequence() {
    for reply in [
        Value::Null,
        json!(0),
        json!(-1),
        json!(1.5),
        json!("12"),
        json!(MAX_SEQ + 1),
    ] {
        let mut value = good();
        value["kind"] = json!("ack");
        value["reply_to"] = reply;
        assert!(matches!(
            parse_envelope(&value, &channel()),
            Err(Refusal::Malformed(_))
        ));
    }
    let mut value = good();
    value["kind"] = json!("ack");
    assert!(matches!(
        parse_envelope(&value, &channel()),
        Err(Refusal::Malformed(_))
    ));
}

#[test]
fn monitor_preserves_commands_and_reply_threads() {
    let mut command = good();
    command["kind"] = json!("command");
    command["body"] = json!("review #42");
    command["command"] = json!({"cmd":"review","args":["42"]});
    let envelope = parse_envelope(&command, &channel()).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&envelope.line).unwrap(),
        command
    );
    let mut reply = good();
    reply["reply_to"] = json!(42);
    let envelope = parse_envelope(&reply, &channel()).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&envelope.line).unwrap(),
        reply
    );
}
