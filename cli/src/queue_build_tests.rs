//! Tests of `coor queue build` (NeoTech/agent-swarm#389): the parser, the answer checks, the wait loop with a fake broker, the result file and the text. The routes are in worker/test/build_queue.test.mjs.
use super::*;
use std::cell::RefCell;

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(String::from).collect()
}

fn parsed(text: &str) -> Action {
    parse(&words(text)).unwrap().unwrap().0
}

fn usage(text: &str) -> String {
    match parse(&words(text)) {
        Err(CoorError::Usage(message)) => message,
        other => panic!("expected a usage error, got {other:?}"),
    }
}

#[test]
fn parse_take_forms() {
    let Action::Take(take) = parsed("take") else {
        panic!("take")
    };
    assert_eq!(
        (
            take.host,
            take.wait,
            take.timeout_secs,
            take.result_file,
            take.json
        ),
        (None, false, DEFAULT_WAIT_SECS, None, false)
    );
    let Action::Take(take) =
        parsed("take --host box-1 --wait --timeout 60 --result-file out.json --json")
    else {
        panic!("take")
    };
    assert_eq!(take.host.as_deref(), Some("box-1"));
    assert!(take.wait && take.json);
    assert_eq!(take.timeout_secs, 60);
    assert_eq!(take.result_file, Some(PathBuf::from("out.json")));
    assert!(matches!(parsed("take --any --wait"), Action::Take(t) if t.host.is_none() && t.wait));
}

#[test]
fn parse_release_list_and_help() {
    assert_eq!(parsed("release"), Action::Release(false));
    assert_eq!(parsed("list --json"), Action::List(true));
    assert!(parse(&words("--help")).unwrap().is_none());
    assert!(parse(&[]).unwrap().is_none());
}

#[test]
fn parse_refuses_bad_input() {
    assert!(usage("take --host Box").contains("host label"));
    assert!(usage("take --host a --any").contains("not both"));
    assert!(usage("take --timeout 5").contains("needs --wait"));
    assert!(usage("take --wait --timeout 0").contains("seconds"));
    assert!(usage("take --wait --timeout 86401").contains("seconds"));
    assert!(usage("take --wait --timeout x").contains("seconds"));
    assert!(usage("list --wait").contains("belong to 'take'"));
    assert!(usage("release --result-file x").contains("belong to 'take'"));
    assert!(usage("push").contains("Usage"));
    assert!(usage("take list").contains("Usage"));
    assert!(usage("take --nope").contains("unknown option"));
    assert!(usage("take --wait=1").contains("takes no value"));
}

fn slot_answer(key: &str) -> Value {
    json!({"key": key, "kind": "file", "holder": "w1", "lease_id": "AbCdEfGh12345678",
        "expires_at": "2026-12-08T17:00:00Z"})
}

#[test]
fn slot_of_checks_the_key_and_the_lease() {
    let slot = slot_of(&slot_answer("file:build/box-1/12")).unwrap();
    assert_eq!((slot.host.as_str(), slot.n), ("box-1", 12));
    for key in [
        "file:build/box-1/0",
        "file:build/box-1/1000",
        "file:build/box-1/01",
        "file:build/Box/1",
        "file:build/box-1",
        "file:src/a.rs",
        "issue:1",
    ] {
        assert!(slot_of(&slot_answer(key)).is_err(), "{key}");
    }
    assert!(slot_of(&json!({"key": "file:build/b/1"})).is_err());
    assert!(slot_of(&json!({"queued": true, "position": 1})).is_err());
}

/// A broker that answers from a list, one answer for each take, and counts the leaves.
struct Fake {
    answers: RefCell<Vec<Result<Value, CoorError>>>,
    asked: RefCell<Vec<Value>>,
    left: RefCell<u32>,
    line_left: RefCell<u32>,
}

impl Fake {
    fn new(mut answers: Vec<Result<Value, CoorError>>) -> Fake {
        answers.reverse();
        Fake {
            answers: RefCell::new(answers),
            asked: RefCell::new(Vec::new()),
            left: RefCell::new(0),
            line_left: RefCell::new(0),
        }
    }
}

impl Broker for Fake {
    fn take(&self, body: &Value) -> Result<Value, CoorError> {
        self.asked.borrow_mut().push(body.clone());
        self.answers
            .borrow_mut()
            .pop()
            .unwrap_or_else(|| Err(CoorError::Protocol("the fake has no answer".into())))
    }
    fn leave(&self) -> Result<Value, CoorError> {
        *self.left.borrow_mut() += 1;
        Ok(json!({"released": null, "left_queue": true}))
    }
    fn leave_line(&self) -> Result<Value, CoorError> {
        *self.line_left.borrow_mut() += 1;
        Ok(json!({"released": null, "left_queue": true}))
    }
}

fn queued(position: u64) -> Result<Value, CoorError> {
    Ok(json!({"queued": true, "position": position, "hosts": []}))
}

fn refused(status: u16, code: &str) -> CoorError {
    CoorError::Refused {
        status,
        code: code.into(),
        message: "no".into(),
    }
}

fn plain_take(wait: bool, timeout_secs: u64) -> Take {
    Take {
        host: None,
        any: false,
        wait,
        timeout_secs,
        result_file: None,
        json: false,
    }
}

fn run_take(fake: &Fake, take: &Take) -> (Result<Value, CoorError>, Vec<Duration>, Vec<String>) {
    let slept = RefCell::new(Vec::new());
    let mut notes = Vec::new();
    let result = take_slot(fake, take, &|d| slept.borrow_mut().push(d), &mut |l| {
        notes.push(l.to_owned())
    });
    (result, slept.into_inner(), notes)
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coor-build-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("result.json")
}

#[test]
fn take_without_wait_sends_no_wait_field_and_returns_the_slot() {
    let fake = Fake::new(vec![Ok(slot_answer("file:build/box-1/1"))]);
    let (result, slept, _) = run_take(&fake, &plain_take(false, 900));
    assert_eq!(result.unwrap()["key"], "file:build/box-1/1");
    assert!(slept.is_empty());
    assert_eq!(fake.asked.borrow()[0], json!({}));
}

#[test]
fn take_with_host_and_wait_sends_both() {
    let fake = Fake::new(vec![Ok(slot_answer("file:build/box-1/1"))]);
    let take = Take {
        host: Some("box-1".into()),
        ..plain_take(true, 900)
    };
    run_take(&fake, &take).0.unwrap();
    assert_eq!(
        fake.asked.borrow()[0],
        json!({"host": "box-1", "wait": true})
    );
}

#[test]
fn a_full_fleet_without_wait_is_exit_5_and_does_not_leave_a_line_it_never_joined() {
    let fake = Fake::new(vec![Err(refused(409, "build_full"))]);
    let (result, _, _) = run_take(&fake, &plain_take(false, 900));
    let err = result.unwrap_err();
    assert!(matches!(err, CoorError::NoWork(_)), "{err:?}");
    assert_eq!(err.exit_code(), 5);
    assert_eq!(*fake.left.borrow(), 0);
}

#[test]
fn wait_asks_again_each_poll_until_the_slot_comes() {
    let fake = Fake::new(vec![
        queued(2),
        queued(1),
        Ok(slot_answer("file:build/box-1/1")),
    ]);
    let (result, slept, notes) = run_take(&fake, &plain_take(true, 900));
    assert_eq!(result.unwrap()["key"], "file:build/box-1/1");
    assert_eq!(slept, vec![POLL, POLL]);
    assert_eq!(
        notes,
        [
            "coor queue build: place 2 in the line",
            "coor queue build: place 1 in the line"
        ]
    );
    assert_eq!(*fake.left.borrow(), 0);
}

#[test]
fn wait_ends_at_the_timeout_leaves_the_line_and_is_exit_5() {
    let fake = Fake::new(vec![queued(1), queued(1), queued(1), queued(1)]);
    let (result, slept, _) = run_take(&fake, &plain_take(true, 10));
    let err = result.unwrap_err();
    assert!(matches!(err, CoorError::NoWork(_)), "{err:?}");
    assert_eq!(slept.len(), 2); // waits of 5 and 5 seconds, then the third ask is over the time
    assert_eq!(*fake.line_left.borrow(), 1);
}

#[test]
fn wait_keeps_asking_after_a_lost_answer_but_not_after_a_refusal() {
    let lost = CoorError::BrokerUnreachable("down".into());
    let fake = Fake::new(vec![
        queued(1),
        Err(lost),
        Ok(slot_answer("file:build/box-1/1")),
    ]);
    assert!(run_take(&fake, &plain_take(true, 900)).0.is_ok());
    let fake = Fake::new(vec![queued(1), Err(refused(403, "forbidden"))]);
    let err = run_take(&fake, &plain_take(true, 900)).0.unwrap_err();
    assert!(matches!(err, CoorError::Refused { .. }), "{err:?}");
    assert_eq!(*fake.line_left.borrow(), 1);
}

#[test]
fn bad_broker_data_is_a_protocol_error_and_frees_a_slot_that_it_cannot_read() {
    let fake = Fake::new(vec![Ok(json!({"key": "file:src/a.rs"}))]);
    let err = run_take(&fake, &plain_take(false, 900)).0.unwrap_err();
    assert!(matches!(err, CoorError::Protocol(_)), "{err:?}");
    assert_eq!(*fake.left.borrow(), 1);
    let fake = Fake::new(vec![Ok(json!({"queued": true, "position": 0}))]);
    assert!(run_take(&fake, &plain_take(true, 900)).0.is_err());
    // a queued answer to a take that did not wait
    let fake = Fake::new(vec![queued(1)]);
    assert!(run_take(&fake, &plain_take(false, 900)).0.is_err());
    assert_eq!(*fake.line_left.borrow(), 1);
}

fn read(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn the_result_file_follows_waiting_then_granted() {
    let path = temp("granted");
    let take = Take {
        result_file: Some(path.clone()),
        ..plain_take(true, 900)
    };
    // The fake cannot see the file between asks, so a sleep hook reads it.
    let seen = RefCell::new(Vec::new());
    let fake = Fake::new(vec![queued(3), Ok(slot_answer("file:build/box-1/2"))]);
    take_slot(
        &fake,
        &take,
        &|_| seen.borrow_mut().push(read(&path)),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(
        seen.into_inner(),
        vec![json!({"state": "waiting", "position": 3, "waited_s": 0})]
    );
    assert_eq!(
        read(&path),
        json!({"state": "granted", "key": "file:build/box-1/2", "host": "box-1", "slot": 2,
            "lease_id": "AbCdEfGh12345678", "expires_at": "2026-12-08T17:00:00Z"})
    );
    assert!(!path.with_extension("json.tmp").exists());
}

#[test]
fn the_result_file_says_timeout_and_refused() {
    let path = temp("timeout");
    let take = Take {
        result_file: Some(path.clone()),
        ..plain_take(true, 5)
    };
    run_take(&Fake::new(vec![queued(1), queued(1)]), &take)
        .0
        .unwrap_err();
    assert_eq!(read(&path), json!({"state": "timeout", "waited_s": 5}));
    let take = Take {
        wait: false,
        ..take
    };
    run_take(&Fake::new(vec![Err(refused(409, "build_full"))]), &take)
        .0
        .unwrap_err();
    assert_eq!(
        read(&path),
        json!({"state": "refused", "code": "build_full"})
    );
}

#[test]
fn a_result_file_that_cannot_be_written_frees_the_slot() {
    let path = temp("nodir")
        .parent()
        .unwrap()
        .join("missing")
        .join("r.json");
    let take = Take {
        result_file: Some(path),
        ..plain_take(false, 900)
    };
    let fake = Fake::new(vec![Ok(slot_answer("file:build/box-1/1"))]);
    let err = run_take(&fake, &take).0.unwrap_err();
    assert!(matches!(err, CoorError::Io(_)), "{err:?}");
    assert_eq!(*fake.left.borrow(), 1);
}

#[test]
fn text_of_a_slot_a_release_and_a_list() {
    let slot = slot_of(&slot_answer("file:build/box-1/1")).unwrap();
    assert_eq!(
        format_slot(&slot),
        "file:build/box-1/1 · host box-1 · slot 1 · lease AbCdEfGh12345678 · expires 2026-12-08T17:00:00Z\n"
    );
    assert_eq!(
        format_release(&json!({"released": "file:build/box-1/1", "left_queue": true})).unwrap(),
        "Released file:build/box-1/1.\nYou left the waiting line.\n"
    );
    assert_eq!(
        format_release(&json!({"released": null, "left_queue": false})).unwrap(),
        "You hold no build slot.\n"
    );
    assert!(format_release(&json!({"released": 1, "left_queue": false})).is_err());
    let list = json!({"hosts": [{"host": "box-1", "limit": 2, "max": 4, "used": 1, "stale": true,
        "slots": [{"n": 1, "holder": "w1", "expires_at": "2026-12-08T17:00:00Z"}]}],
        "waiting": [{"position": 1, "agent": "w2", "host": null}, {"position": 2, "agent": "w3", "host": "box-1"}]});
    assert_eq!(
        format_list(&list).unwrap(),
        "box-1 · 1/2 used (max 4) · stale\n  slot 1 · w1 · until 2026-12-08T17:00:00Z\nwaiting 1 · w2 · any host\nwaiting 2 · w3 · box-1\n"
    );
    // Issue #409: a broker that sends the age shows it; hours and minutes, and the hard limit.
    let aged = json!({"hosts": [{"host": "box-1", "limit": 2, "max": 4, "used": 1,
        "slots": [{"n": 1, "holder": "w1", "expires_at": "2026-12-08T17:00:00Z",
            "taken_at": "2026-12-08T14:00:00Z", "age_s": 7500, "hard_limit": "2026-12-08T17:00:00Z"}]}]});
    assert_eq!(
        format_list(&aged).unwrap(),
        "box-1 · 1/2 used (max 4)\n  slot 1 · w1 · until 2026-12-08T17:00:00Z · age 2h05m · limit 2026-12-08T17:00:00Z\n"
    );
    // Issue #677: a host with no limit shows no number that looks like one.
    let off = json!({"hosts": [{"host": "box-1", "mode": "off", "limit": 999, "max": 999, "used": 4, "slots": []},
        {"host": "box-2", "mode": "fixed", "limit": 2, "max": 2, "used": 0, "slots": []}]});
    assert_eq!(
        format_list(&off).unwrap(),
        "box-1 · 4 used (no limit)\nbox-2 · 0/2 used (max 2)\n"
    );
    assert!(format_list(&json!({"hosts": []}))
        .unwrap()
        .contains("No host"));
    assert!(format_list(&json!({"hosts": [{"host": "x"}]})).is_err());
    assert!(format_list(&json!({})).is_err());
}

#[test]
fn control_characters_from_the_broker_do_not_reach_the_terminal() {
    let list = json!({"hosts": [{"host": "bo\u{1b}x", "limit": 1, "max": 1, "used": 1, "slots":
        [{"n": 1, "holder": "w\u{7}1", "expires_at": "t"}]}]});
    let text = format_list(&list).unwrap();
    assert!(
        !text.chars().any(|c| c.is_control() && c != '\n'),
        "{text:?}"
    );
}

#[path = "queue_build_more_tests.rs"]
mod more;
