//! Tests of one pass of `coor bridge github` (NeoTech/agent-swarm#202) against a fake `gh` and a fake broker: the steps, the dry run, and a refused step that does not stop the pass.

use super::*;

/// A fake `gh` and a fake broker that record each call.
struct Fake {
    issues: Value,
    prs: Value,
    leases: Value,
    /// The answer of the branch read for each login (`gh api graphql`).
    branches: Vec<(&'static str, Value)>,
    answers: RefCell<Vec<Result<Value, CoorError>>>,
    gh_calls: RefCell<Vec<Vec<String>>>,
    posts: RefCell<Vec<Value>>,
}

impl Fake {
    fn pass(&self, dry_run: bool) -> Result<Vec<String>, CoorError> {
        let (lines, result) = self.run(dry_run);
        result.map(|()| lines)
    }

    /// The output lines, also those before an error, and the result.
    fn run(&self, dry_run: bool) -> (Vec<String>, Result<(), CoorError>) {
        let gh = |args: Vec<String>| -> Result<String, CoorError> {
            self.gh_calls.borrow_mut().push(args.clone());
            match args[0].as_str() {
                "issue" => Ok(self.issues.to_string()),
                "pr" => Ok(self.prs.to_string()),
                _ => self
                    .branches
                    .iter()
                    .find(|(login, _)| args.contains(&format!("login={login}")))
                    .map(|(_, answer)| answer.to_string())
                    .ok_or_else(|| CoorError::Transport("no branch read in this test".into())),
            }
        };
        let list = || Ok(self.leases.clone());
        let post = |body: &Value| {
            self.posts.borrow_mut().push(body.clone());
            let mut answers = self.answers.borrow_mut();
            // No answer in the list, or null: the broker keeps the request (a take answers with the lease and its link).
            let answer = if answers.is_empty() {
                Ok(Value::Null)
            } else {
                answers.remove(0)
            };
            match answer {
                Ok(Value::Null) => Ok(echo(body)),
                other => other,
            }
        };
        let ends = Ends {
            gh: &gh,
            list: &list,
            post: &post,
        };
        let mut lines = Vec::new();
        let result = pass("a/b", &rules(), &[], now(), dry_run, &ends, &mut lines);
        (lines, result)
    }
}

/// The answer of a broker that keeps the request: the lease with the fields of the request, without `op`.
fn echo(body: &Value) -> Value {
    let mut lease = body.clone();
    if let Some(fields) = lease.as_object_mut() {
        fields.remove("op");
        fields.retain(|_, value| !value.is_null());
    }
    lease
}

fn fake(answers: Vec<Result<Value, CoorError>>) -> Fake {
    Fake {
        issues: json!([
            issue(7, vec![comment("sam", "NONE", "/claim", ONE_DAY_AGO)]),
            issue(8, vec![comment("kim", "NONE", "/claim", ONE_DAY_AGO)]),
        ]),
        prs: json!([pr(70, "sam", "sam/fix-7", "Fixes #7")]),
        leases: json!({"leases": [{"key": "issue:9", "holder": "github:lee"}]}),
        branches: Vec::new(),
        answers: RefCell::new(answers),
        gh_calls: RefCell::new(Vec::new()),
        posts: RefCell::new(Vec::new()),
    }
}

#[test]
fn one_pass_with_a_fake_gh_and_broker_releases_then_takes() {
    let fake = fake(vec![]);
    let lines = fake.pass(false).unwrap();
    let posts = fake.posts.borrow();
    assert_eq!(
        *posts,
        vec![
            json!({"op": "release", "key": "issue:9", "holder": "github:lee", "reason": "the issue is closed"}),
            json!({"op": "take", "key": "issue:7", "holder": "github:sam", "pr": 70, "branch": "sam/fix-7"}),
            json!({"op": "take", "key": "issue:8", "holder": "github:kim", "pr": null, "branch": null}),
        ]
    );
    assert_eq!(
        lines.last().unwrap(),
        "bridge github a/b: 2 live claims, 2 held, 1 released, 0 refused"
    );
    // Two reads of GitHub: the issues and the pull requests. No argument names a token.
    let calls = fake.gh_calls.borrow();
    assert_eq!(
        (calls[0][0].as_str(), calls[1][0].as_str()),
        ("issue", "pr")
    );
    assert!(calls[1].last().unwrap().starts_with("number,"));
    assert!(!calls
        .iter()
        .flatten()
        .any(|w| w.to_lowercase().contains("token")));
}

#[test]
fn a_dry_run_changes_nothing_and_a_held_issue_is_reported_not_fought() {
    let fake1 = fake(vec![]);
    let lines = fake1.pass(true).unwrap();
    assert!(fake1.posts.borrow().is_empty());
    assert!(lines.iter().filter(|l| l.starts_with("would ")).count() == 3);
    let held = CoorError::Refused {
        status: 409,
        code: "lease_held".into(),
        message: "m5-worker-1 holds issue:7 until 2026-12-01T12:15:00Z".into(),
    };
    let fake2 = fake(vec![Ok(Value::Null), Err(held)]);
    let lines = fake2.pass(false).unwrap();
    assert!(lines
        .iter()
        .any(|l| l.starts_with("hold issue:7")
            && l.contains("refused (lease_held: m5-worker-1 holds")));
    assert!(lines
        .last()
        .unwrap()
        .ends_with("1 held, 1 released, 1 refused"));
    // A broker that cannot be reached ends the pass with the error.
    let fake3 = fake(vec![Err(CoorError::BrokerUnreachable("down".into()))]);
    assert!(fake3.pass(false).unwrap_err().is_transient());
}

fn refused(status: u16, code: &str) -> CoorError {
    CoorError::Refused {
        status,
        code: code.into(),
        message: "the field \"branch\" must be a branch name".into(),
    }
}

#[test]
fn a_refused_step_is_reported_and_the_next_steps_run() {
    // The release of 9 works, the take of 7 gets a 400, the take of 8 must still run.
    let fake1 = fake(vec![Ok(Value::Null), Err(refused(400, "bad_request"))]);
    let lines = fake1.pass(false).unwrap();
    assert_eq!(fake1.posts.borrow().len(), 3, "each step ran");
    assert!(lines
        .iter()
        .any(|l| l.starts_with("hold issue:7") && l.contains("refused (bad_request: ")));
    assert!(lines
        .iter()
        .any(|l| l.starts_with("hold issue:8 for github:kim")));
    assert!(lines
        .last()
        .unwrap()
        .ends_with("1 held, 1 released, 1 refused"));
    // Only a bad token (401) or a wrong role (403 `forbidden`) stops: the run ends with it.
    for (status, code) in [(401, "unauthorized"), (403, "forbidden")] {
        let stopped = fake(vec![Err(refused(status, code))]);
        let err = stopped.pass(false).unwrap_err();
        assert!(stops_run(&err), "{status} {code}");
        assert_eq!(stopped.posts.borrow().len(), 1, "{status} {code}");
    }
    for (status, code) in [
        (400, "bad_request"),
        (403, "not_holder"),
        (403, "login_disabled"),
        (404, "not_found"),
        (409, "lease_held"),
        (409, "lease_limit"),
    ] {
        assert!(!stops_run(&refused(status, code)), "{status} {code}");
    }
}

#[test]
fn a_release_refused_with_not_holder_does_not_stop_the_pass() {
    // The holder of issue:9 changed after the list (another bridge run, a
    // forced release and a take, or expiry and `coor next`): the broker
    // answers 403 not_holder. The takes of 7 and 8 must still run.
    let lost = CoorError::Refused {
        status: 403,
        code: "not_holder".into(),
        message: "m5-worker-1 holds issue:9".into(),
    };
    let fake = fake(vec![Err(lost)]);
    let (lines, result) = fake.run(false);
    assert!(result.is_ok(), "{result:?}");
    let posts = fake.posts.borrow();
    assert_eq!(posts.len(), 3, "each step ran");
    assert_eq!(posts[0]["op"], "release");
    assert_eq!(
        (posts[1]["key"].as_str(), posts[2]["key"].as_str()),
        (Some("issue:7"), Some("issue:8"))
    );
    assert!(lines.iter().any(|l| l.starts_with("release issue:9")
        && l.contains("refused (not_holder: m5-worker-1 holds issue:9)")));
    assert!(lines
        .iter()
        .any(|l| l.starts_with("hold issue:7 for github:sam")));
    assert!(lines
        .iter()
        .any(|l| l.starts_with("hold issue:8 for github:kim")));
    assert!(lines
        .last()
        .unwrap()
        .ends_with("2 held, 0 released, 1 refused"));
}

#[test]
fn the_lines_of_the_steps_before_an_error_are_kept() {
    let fake = fake(vec![
        Ok(Value::Null),
        Ok(Value::Null),
        Err(CoorError::BrokerUnreachable("down".into())),
    ]);
    let (lines, result) = fake.run(false);
    assert!(result.unwrap_err().is_transient());
    assert_eq!(
        lines,
        vec![
            "release issue:9 of github:lee: the issue is closed",
            "hold issue:7 for github:sam: a comment in the last 48 h, pull request 70 (sam/fix-7)",
        ]
    );
}

#[test]
fn outside_values_that_the_broker_refuses_are_left_out_and_each_issue_is_held() {
    let mut fake = fake(vec![]);
    let claim = |n, login: &str| issue(n, vec![comment(login, "NONE", "/claim", ONE_DAY_AGO)]);
    fake.issues = json!([
        claim(3, "sam"),
        claim(4, "bob"),
        claim(5, "old-user-"),
        claim(9, "a--b"),
        claim(10, "bot[bot]")
    ]);
    // Git allows `bob/fix+4`; the broker does not take it as a branch.
    fake.prs = json!([pr(40, "bob", "bob/fix+4", "Fixes #4")]);
    fake.leases = json!({"leases": []});
    let lines = fake.pass(false).unwrap();
    assert_eq!(
        *fake.posts.borrow(),
        vec![
            json!({"op": "take", "key": "issue:3", "holder": "github:sam", "pr": null, "branch": null}),
            json!({"op": "take", "key": "issue:4", "holder": "github:bob", "pr": 40, "branch": null}),
            json!({"op": "take", "key": "issue:5", "holder": "github:old-user-", "pr": null, "branch": null}),
            json!({"op": "take", "key": "issue:9", "holder": "github:a--b", "pr": null, "branch": null}),
        ]
    );
    for post in fake.posts.borrow().iter() {
        let holder = post["holder"].as_str().unwrap();
        assert!(crate::bridge_rules::is_bridge_login(
            &holder["github:".len()..]
        ));
    }
    assert!(lines.contains(&"note: issue:4: the head branch of pull request 40 is not a branch name that the broker takes: the bridge asks for the lease without the branch".to_string()));
    assert!(lines.contains(
        &"note: issue:10: 1 claim(s) by a login that the broker does not take are not mirrored"
            .to_string()
    ));
    assert!(lines
        .last()
        .unwrap()
        .ends_with("4 live claims, 4 held, 0 released, 0 refused"));
}

/// The answer of a branch read: one fork of `a/b` with one branch and its last commit.
fn branch_answer(name: &str, at: &str) -> Value {
    json!({"data": {"user": {"repositories": {"totalCount": 1, "nodes": [
        {"pushedAt": at, "parent": {"nameWithOwner": "a/b"}, "refs": {"totalCount": 1, "nodes": [{"name": name, "target": {"committedDate": at}}]}},
    ]}}}})
}

#[test]
fn an_old_claim_is_taken_for_the_claimant_whose_own_branch_is_live() {
    // Review of v0.1.3 (#214, finding 2): alice claimed first and her branch
    // is stale; bob claimed later and his branch has a commit in the live window.
    let mut fake = fake(vec![]);
    fake.issues = json!([issue(
        7,
        vec![
            comment("alice", "NONE", "/claim", "2026-11-26T12:00:00Z"),
            comment("bob", "NONE", "/claim", THREE_DAYS_AGO),
        ]
    )]);
    fake.prs = json!([]);
    fake.leases = json!({"leases": []});
    fake.branches = vec![
        ("alice", branch_answer("issue/7-a", "2026-11-20T00:00:00Z")),
        ("bob", branch_answer("issue/7-b", ONE_DAY_AGO)),
    ];
    fake.pass(false).unwrap();
    assert_eq!(
        *fake.posts.borrow(),
        vec![
            json!({"op": "take", "key": "issue:7", "holder": "github:bob", "pr": null, "branch": null})
        ]
    );
}

#[test]
fn a_cut_pull_request_list_does_not_clear_a_stored_link() {
    // Review of v0.1.3 (#214, finding 11): GitHub gives GH_LIMIT pull requests,
    // and the pull request of sam is past the cut.
    let stored = json!({"leases": [
        {"key": "issue:7", "holder": "github:sam", "pr": 70, "branch": "sam/fix-7"},
        {"key": "issue:8", "holder": "github:kim"},
    ]});
    let mut cut = fake(vec![]);
    cut.prs = Value::Array(
        (0..GH_LIMIT as u64)
            .map(|n| pr(1000 + n, "other", &format!("other/{n}"), ""))
            .collect(),
    );
    cut.leases = stored.clone();
    let lines = cut.pass(false).unwrap();
    assert_eq!(
        *cut.posts.borrow(),
        vec![
            json!({"op": "take", "key": "issue:7", "holder": "github:sam", "pr": 70, "branch": "sam/fix-7"}),
            json!({"op": "take", "key": "issue:8", "holder": "github:kim", "pr": null, "branch": null}),
        ]
    );
    assert!(lines
        .iter()
        .any(|l| l.starts_with("note: GitHub gave 1000 pull requests")));
    // A full list proves that the pull request is gone: the same lease loses its link.
    let mut full = fake(vec![]);
    full.prs = json!([]);
    full.leases = stored;
    full.pass(false).unwrap();
    assert_eq!(
        full.posts.borrow()[0],
        json!({"op": "take", "key": "issue:7", "holder": "github:sam", "pr": null, "branch": null})
    );
}

#[test]
fn the_line_of_a_take_gives_the_link_that_the_broker_kept() {
    // NeoTech/agent-swarm#577: a different agent holds file:pr/70. The broker keeps the issue lease without the link.
    let dropped = json!({"key": "issue:7", "holder": "github:sam", "branch": "sam/fix-7"});
    let fake = fake(vec![Ok(Value::Null), Ok(dropped)]);
    let lines = fake.pass(false).unwrap();
    assert_eq!(
        lines[1],
        "hold issue:7 for github:sam: a comment in the last 48 h (the broker did not keep the link to pull request 70: a lease of a different agent has it)"
    );
    assert!(!lines.iter().any(|l| l.contains("pull request 70 (")));
}

#[test]
fn the_note_of_a_left_out_branch_does_not_claim_that_the_link_was_kept() {
    // NeoTech/agent-swarm#577 (review of PR #608): the branch `fix+7` is left out and a different agent holds file:pr/70.
    let mut fake = fake(vec![
        Ok(Value::Null),
        Ok(json!({"key": "issue:7", "holder": "github:sam"})),
    ]);
    fake.prs = json!([pr(70, "sam", "fix+7", "Fixes #7")]);
    let lines = fake.pass(false).unwrap();
    assert!(lines.contains(&"note: issue:7: the head branch of pull request 70 is not a branch name that the broker takes: the bridge asks for the lease without the branch".to_string()));
    assert!(lines.contains(&"hold issue:7 for github:sam: a comment in the last 48 h (the broker did not keep the link to pull request 70: a lease of a different agent has it)".to_string()));
    assert!(!lines
        .iter()
        .any(|l| l.contains("links the pull request only")));
}
