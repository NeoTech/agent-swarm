//! Unit tests of the start limit of `--help-wanted --take` and of `--started <PR>` (NeoTech/agent-swarm#589).

use std::cell::RefCell;

use serde_json::{json, Value};

use super::tests::pr_item;
use super::*;
use crate::digest::parse;
use crate::digest_help_broker::{
    confirm_start, require_listed, run_started, start_for, START_WITHIN_S,
};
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

/// Review of PR #620: a `200` with the key alone, or with the start limit
/// still set, is no confirmation: the lease can still end at the limit.
#[test]
fn a_confirmation_needs_the_full_lease_with_no_start_limit() {
    let kept = Recorder::new(|payload| {
        let mut answer = lease(payload)?;
        answer["start_limit"] = json!("2026-12-23T08:10:00Z");
        Ok(answer)
    });
    let err = confirm_start(&kept, 42).expect_err("limit kept");
    assert!(matches!(err, CoorError::Protocol(_)), "{err}");
    assert!(err.to_string().contains("do not start"), "{err}");
    let key_only = Recorder::new(|_| Ok(json!({"key": "file:pr/42"})));
    assert!(matches!(
        confirm_start(&key_only, 42),
        Err(CoorError::Protocol(_))
    ));
    // A null limit is the same as no limit.
    let cleared = Recorder::new(|payload| {
        let mut answer = lease(payload)?;
        answer["start_limit"] = Value::Null;
        Ok(answer)
    });
    confirm_start(&cleared, 42).expect("confirmed");
}

/// Review of PR #620 (round 3): a `200` with an empty lease id or a bad
/// expiry is no lease that the broker holds.
#[test]
fn a_confirmation_needs_a_lease_id_and_a_valid_expiry() {
    for (id, expires) in [
        ("", "2026-12-23T08:10:00Z"),
        ("own-lease-1", ""),
        ("own-lease-1", "soon"),
    ] {
        let broker = Recorder::new(move |_| {
            Ok(json!({"key": "file:pr/42", "lease_id": id, "expires_at": expires}))
        });
        let err = confirm_start(&broker, 42).expect_err("not a lease");
        assert!(
            matches!(err, CoorError::Protocol(_)),
            "{id:?} {expires:?}: {err}"
        );
        assert!(err.to_string().contains("do not start"), "{err}");
    }
}

/// Review of PR #620 (round 3): a broker from before the feature list does
/// not know `started` and would answer 400 (exit 1). It is exit 3.
#[test]
fn started_needs_a_broker_that_lists_the_feature() {
    require_listed(&json!({"version": "0.9.0", "features": ["take-start"]})).expect("listed");
    for health in [
        json!({"version": "0.9.0"}),
        json!({"version": "0.9.0", "features": ["audit"]}),
    ] {
        let err = require_listed(&health).expect_err("not listed");
        assert_eq!(err.exit_code(), 3, "{health}");
        assert_eq!(
            err.to_string(),
            "broker v0.9.0 has no 'take-start': skipped"
        );
    }
}

/// Review of PR #620: `--started` with a `--repo` that is not the channel
/// would confirm the lease of the PR with the same number in the channel
/// repository. It is refused before any broker call (the address does not
/// answer), as `--take` and `--refuse` are.
#[test]
fn started_refuses_a_repo_that_is_not_the_channel() {
    let s = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    let home = std::env::temp_dir().join(format!("coor-started-repo-{}", std::process::id()));
    std::fs::create_dir_all(&home).expect("home");
    let home_text = home.to_string_lossy().into_owned();
    let mut words = vec!["--help-wanted", "--started", "42", "--home", &home_text];
    words.extend(["--channel", "org/a", "--agent-id", "a1"]);
    words.extend(["--worker-url", "https://coor.example.invalid"]);
    let other = parse(&s(&[&words[..], &["--repo", "org/b"]].concat())).expect("args");
    let err = run_started(&other, 42, &|_| None).expect_err("other repo");
    std::fs::remove_dir_all(&home).ok();
    assert!(matches!(err, CoorError::Usage(_)), "{err}");
    assert!(err.to_string().contains("--repo is org/b"), "{err}");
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
        &["--help-wanted", "--started", "42", "--skip", "7"],
        &[
            "--help-wanted",
            "--started",
            "42",
            "--refuse",
            "42",
            "--reason",
            "x",
        ],
    ] {
        assert!(
            matches!(parse(&s(words)), Err(CoorError::Usage(_))),
            "{words:?}"
        );
    }
}
