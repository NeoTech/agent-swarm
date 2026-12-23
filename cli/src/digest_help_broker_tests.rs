//! Unit tests of the start limit of `--help-wanted --take` and of `--started <PR>` (NeoTech/agent-swarm#589).

use std::cell::RefCell;

use serde_json::{json, Value};

use super::tests::pr_item;
use super::*;
use crate::digest::parse;
use crate::digest_help_broker::{confirm_start, start_for, START_WITHIN_S};
use crate::features::Support;

/// The answer of a fake take.
type Answer = Box<dyn Fn(&Value) -> Result<Value, CoorError>>;

/// A broker that records each take payload and answers with `answer`.
struct Recorder {
    posts: RefCell<Vec<Value>>,
    answer: Answer,
}

impl Recorder {
    fn new(answer: impl Fn(&Value) -> Result<Value, CoorError> + 'static) -> Self {
        Recorder {
            posts: RefCell::new(Vec::new()),
            answer: Box::new(answer),
        }
    }
}

impl LeaseBroker for Recorder {
    fn leases(&self) -> Result<Value, CoorError> {
        let last = self.posts.borrow().last().map(|p| (self.answer)(p));
        Ok(json!({"leases": last.and_then(Result::ok).into_iter().collect::<Vec<_>>()}))
    }
    fn take(&self, payload: &Value) -> Result<Value, CoorError> {
        self.posts.borrow_mut().push(payload.clone());
        (self.answer)(payload)
    }
    fn release(&self, key: &str, _lease_id: &str) -> Result<Value, CoorError> {
        panic!("no release expected: {key}")
    }
}

fn lease(payload: &Value) -> Result<Value, CoorError> {
    let mut lease = payload.clone();
    lease["lease_id"] = json!("own-lease-1");
    lease["expires_at"] = json!("2026-12-23T08:10:00Z");
    Ok(lease)
}

fn refused(status: u16, code: &str) -> CoorError {
    CoorError::Refused {
        status,
        code: code.into(),
        message: "agent-b holds file:pr/42".into(),
    }
}

fn entry(number: u64) -> WantedEntry {
    WantedEntry {
        pr: pr_item(number, "qsmits", Some("q1-w")),
        kind: HelpKind::Review,
        priority: Some(2),
        priority_label: Some("P3".into()),
        counted: vec![],
        needed: 1,
        idle_secs: 7200,
        reason: String::new(),
        front: Default::default(),
    }
}

#[test]
fn take_sends_the_start_limit_only_to_a_broker_with_the_feature() {
    let broker = Recorder::new(lease);
    take_first(&broker, &[entry(42)], Some(START_WITHIN_S)).expect("take");
    take_first(&broker, &[entry(42)], None).expect("take");
    let posts = broker.posts.borrow();
    assert_eq!(posts[0]["start_within_s"], json!(600));
    // An older broker refuses an unknown field: the take of today has none.
    assert_eq!(
        posts[1],
        json!({"key": "file:pr/42", "kind": "file", "pr": 42})
    );
}

#[test]
fn only_a_broker_that_lists_the_feature_gets_a_start_limit() {
    assert_eq!(start_for(Support::Listed), Some(600));
    assert_eq!(start_for(Support::Missing), None);
    // A broker from before the feature list: the field would get a 400.
    assert_eq!(start_for(Support::Unknown), None);
}

#[test]
fn a_confirmation_sends_started_and_prints_the_lease() {
    let broker = Recorder::new(lease);
    let out = confirm_start(&broker, 42).expect("confirmed");
    assert_eq!(
        broker.posts.borrow()[0],
        json!({"key": "file:pr/42", "kind": "file", "pr": 42, "started": true})
    );
    let v: Value = serde_json::from_str(out.trim()).expect("json");
    assert_eq!(v["key"], json!("file:pr/42"));
}

#[test]
fn a_late_confirmation_or_a_take_of_a_different_agent_is_exit_4() {
    for (status, code) in [(404, "not_found"), (409, "lease_held")] {
        let broker = Recorder::new(move |_| Err(refused(status, code)));
        let err = confirm_start(&broker, 42).expect_err("refused");
        assert_eq!(err.exit_code(), 4, "{code}");
        assert!(err.to_string().contains("do not start"), "{err}");
    }
    // A different refusal is not read as "the take ended".
    let broker = Recorder::new(|_| Err(refused(400, "bad_request")));
    assert_eq!(
        confirm_start(&broker, 42).expect_err("refused").exit_code(),
        1
    );
    let broker = Recorder::new(|_| Ok(json!({"key": "file:pr/43"})));
    assert!(matches!(
        confirm_start(&broker, 42),
        Err(CoorError::Protocol(_))
    ));
}

#[test]
fn started_needs_help_wanted_and_a_pr_and_takes_no_list_option() {
    let s = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    let parsed = parse(&s(&["--help-wanted", "--started", "#42", "--home", "h"])).expect("args");
    assert_eq!(parsed.started, Some(42));
    for words in [
        &["--started", "42"][..],
        &["--help-wanted", "--started", "0"],
        &["--help-wanted", "--started", "x"],
        &["--help-wanted", "--started", "42", "--take"],
        &["--help-wanted", "--started", "42", "--json"],
        &["--help-wanted", "--started", "42", "--kind", "review"],
        &["--help-wanted", "--started", "42", "--agent", "a1"],
    ] {
        assert!(
            matches!(parse(&s(words)), Err(CoorError::Usage(_))),
            "{words:?}"
        );
    }
}
