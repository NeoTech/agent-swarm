//! Tests of the `coor queue` argument parser and answer check (issues #82, #186, #188, #185 and #190).

use super::*;

fn args(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}
#[test]
fn exact_identity_is_required_and_settings_are_separate() {
    assert!(parse(&args(&["review", "check", "--pr", "7"])).is_err());
    assert!(parse(&args(&[
        "review",
        "enqueue",
        "--pr",
        "7",
        "--head",
        &"a".repeat(40),
        "--base",
        "main"
    ]))
    .is_err());
    let (flags, v, _) = parse(&args(&[
        "review",
        "check",
        "--pr",
        "7",
        "--head",
        &"a".repeat(40),
        "--base",
        "main",
        "--lease-id",
        "abcdefghijklmnop",
        "--home",
        "/tmp/queue-home",
    ]))
    .unwrap();
    assert_eq!(v["pr"], 7);
    assert!(flags.home.is_some());
    assert!(v.get("home").is_none());
}
#[test]
fn hold_takes_no_base() {
    let hold = ["merge", "hold", "--hold", "true", "--reason", "cut"];
    assert!(parse(&args(&hold)).is_ok());
    let mut with_base = hold.to_vec();
    with_base.extend(["--base", "main"]);
    assert!(
        parse(&args(&with_base)).is_err(),
        "the hold is channel-wide"
    );
}
#[test]
fn invalid_flags_and_heads_fail_before_settings_load() {
    for v in [
        vec!["merge", "next", "--priority", "fix-hold"],
        vec!["merge", "hold", "--hold", "yes", "--reason", "hold"],
        vec!["review", "list", "--pr", "1"],
        vec!["merge", "next", "--head", "bad"],
        vec![
            "merge",
            "rules",
            "--review-limit",
            "33",
            "--reason",
            "capacity",
        ],
    ] {
        assert!(parse(&args(&v)).is_err());
    }
}
#[test]
fn enqueue_takes_an_optional_branch_link() {
    let base = [
        "review",
        "enqueue",
        "--pr",
        "202",
        "--head",
        &"a".repeat(40),
        "--base",
        "main",
        "--host",
        "h",
    ];
    let (_, body, _) = parse(&args(&base)).unwrap();
    assert!(
        body.get("branch").is_none(),
        "no branch: the request of an old client"
    );
    let mut linked = base.to_vec();
    linked.extend(["--branch", "issue/188-link"]);
    let (_, body, _) = parse(&args(&linked)).unwrap();
    assert_eq!(body["branch"], "issue/188-link");
    let mut bad = base.to_vec();
    bad.extend(["--branch", "a..b"]);
    assert!(parse(&args(&bad)).is_err());
    let next = ["review", "next", "--branch", "issue/188-link"];
    assert!(parse(&args(&next)).is_err(), "only enqueue takes --branch");
}
#[test]
fn merge_enqueue_takes_repeatable_after() {
    let base = [
        "merge",
        "enqueue",
        "--pr",
        "20",
        "--head",
        &"a".repeat(40),
        "--base",
        "main",
    ];
    let (_, body, _) = parse(&args(&base)).unwrap();
    assert!(body.get("after").is_none(), "no --after: no field");
    let mut v = base.to_vec();
    v.extend(["--after", "10,11", "--after=12"]);
    assert_eq!(parse(&args(&v)).unwrap().1["after"], json!([10, 11, 12]));
    for extra in [["--after", "10,10"], ["--after", "x"], ["--after", "0"]] {
        let mut bad = base.to_vec();
        bad.extend(extra);
        assert!(parse(&args(&bad)).is_err(), "{extra:?}");
    }
    assert!(parse(&args(&["merge", "next", "--after", "1"])).is_err());
    let mut review = base.to_vec();
    review[0] = "review";
    review.extend(["--host", "h", "--after", "1"]);
    assert!(
        parse(&args(&review)).is_err(),
        "a review entry has no order"
    );
}
#[test]
fn review_release_takes_an_optional_verdict() {
    let head = "a".repeat(40);
    let base = [
        "review",
        "release",
        "--pr",
        "7",
        "--head",
        &head,
        "--base",
        "main",
        "--lease-id",
        "abcdefghijklmnop",
    ];
    let (_, body, _) = parse(&args(&base)).unwrap();
    assert!(
        body.get("verdict").is_none(),
        "no verdict: the request of an old client"
    );
    for verdict in ["clean", "changes"] {
        let mut v = base.to_vec();
        v.extend(["--verdict", verdict]);
        assert_eq!(parse(&args(&v)).unwrap().1["verdict"], verdict);
    }
    let mut bad = base.to_vec();
    bad.extend(["--verdict", "approved"]);
    assert!(parse(&args(&bad)).is_err(), "only clean or changes");
    let mut merge = base.to_vec();
    merge[0] = "merge";
    merge.extend(["--verdict", "clean"]);
    assert!(
        parse(&args(&merge)).is_err(),
        "only a review gives a verdict"
    );
    let mut check = base.to_vec();
    check[1] = "check";
    check.extend(["--verdict", "clean"]);
    assert!(
        parse(&args(&check)).is_err(),
        "only release takes --verdict"
    );
}
#[test]
fn rules_take_the_clean_review_rule() {
    let rule = |value: &str| {
        parse(&args(&[
            "merge",
            "rules",
            "--require-clean-review",
            value,
            "--reason",
            "gate",
        ]))
    };
    assert_eq!(rule("true").unwrap().1["require_clean_review"], json!(true));
    assert_eq!(
        rule("false").unwrap().1["require_clean_review"],
        json!(false)
    );
    assert!(rule("yes").is_err());
    assert!(parse(&args(&["merge", "next", "--require-clean-review", "true"])).is_err());
}
#[test]
fn main_result_and_main_clear_build_the_wire_operations() {
    let head = "c".repeat(40);
    let report = [
        "merge",
        "main-result",
        "--base",
        "main",
        "--head",
        &head,
        "--run",
        "41",
        "--result",
        "red",
    ];
    let (_, body, _) = parse(&args(&report)).unwrap();
    assert_eq!(
        body,
        json!({"op": "main_result", "kind": "merge", "base": "main", "head": head, "run": 41, "result": "red"})
    );
    let clear = ["merge", "main-clear", "--base", "main", "--reason", "flaky"];
    assert_eq!(parse(&args(&clear)).unwrap().1["op"], "main_clear");
    assert!(parse(&args(&clear)).unwrap().1.get("reset").is_none());
    let mut reset = clear.to_vec();
    reset.push("--reset");
    assert_eq!(parse(&args(&reset)).unwrap().1["reset"], true);
    assert!(parse(&args(&[&report[..], &["--reset"]].concat())).is_err());
    let mut review = report.to_vec();
    review[0] = "review";
    let bad: [&[&str]; 7] = [
        &report[..8],
        &review,
        &[
            "merge",
            "main-result",
            "--base",
            "main",
            "--head",
            &head,
            "--run",
            "0",
            "--result",
            "red",
        ],
        &[
            "merge",
            "main-result",
            "--base",
            "main",
            "--head",
            &head,
            "--run",
            "1",
            "--result",
            "blue",
        ],
        &[
            "merge",
            "main-result",
            "--base",
            "main",
            "--head",
            "abc",
            "--run",
            "1",
            "--result",
            "red",
        ],
        &["merge", "main-clear", "--base", "main"],
        &[
            "merge",
            "main-clear",
            "--base",
            "main",
            "--reason",
            "x",
            "--pr",
            "1",
        ],
    ];
    for words in bad {
        assert!(parse(&args(words)).is_err(), "{words:?}");
    }
}
#[test]
fn exit_codes_refuse_posting_without_ownership() {
    for code in ["not_holder", "lease_held", "stale_head"] {
        assert_eq!(
            map_error(CoorError::Refused {
                status: 409,
                code: code.into(),
                message: "refused".into()
            })
            .exit_code(),
            4
        );
    }
}
#[test]
fn help_needs_no_home_or_credential() {
    let help = run(&args(&["--help"]), &|_| None).unwrap();
    assert!(help.contains("--lease-id"));
    assert!(help.contains("--verdict"));
    assert!(help.contains("--require-clean-review"));
}
#[test]
fn rules_take_the_lease_churn_rules() {
    let rules = |extra: &[&str]| {
        let mut v = vec!["review", "rules", "--reason", "churn"];
        v.extend_from_slice(extra);
        parse(&args(&v))
    };
    let body = rules(&[
        "--churn-cycles",
        "4",
        "--churn-window-min",
        "60",
        "--churn-short-min",
        "10",
    ])
    .unwrap()
    .1;
    assert_eq!(body["churn_cycles"], json!(4));
    assert_eq!(body["churn_window_min"], json!(60));
    assert_eq!(body["churn_short_min"], json!(10));
    for bad in [
        ["--churn-cycles", "33"],
        ["--churn-window-min", "1441"],
        ["--churn-short-min", "0"],
    ] {
        assert!(rules(&bad).is_err(), "{bad:?}");
    }
    assert!(parse(&args(&["merge", "next", "--churn-cycles", "3"])).is_err());
}
#[test]
fn rules_take_the_entry_limit_of_each_kind() {
    let rules = |extra: &[&str]| {
        let mut v = vec!["review", "rules", "--reason", "fleet of 40"];
        v.extend_from_slice(extra);
        parse(&args(&v))
    };
    let body = rules(&["--review-queue-max", "40", "--merge-queue-max", "12"])
        .unwrap()
        .1;
    assert_eq!(body["review_queue_max"], json!(40));
    assert_eq!(body["merge_queue_max"], json!(12));
    assert!(rules(&["--review-queue-max", "100"]).is_ok());
    for bad in [["--review-queue-max", "101"], ["--merge-queue-max", "0"]] {
        assert!(rules(&bad).is_err(), "{bad:?}");
    }
    assert!(parse(&args(&["merge", "next", "--merge-queue-max", "3"])).is_err());
    assert!(USAGE.contains("--review-queue-max"));
}
#[test]
fn an_admin_cancel_names_the_agent_and_a_reason() {
    let head = "a".repeat(40);
    let cancel = |extra: &[&str]| {
        let mut v = vec![
            "review", "cancel", "--pr", "5593", "--head", &head, "--base", "main",
        ];
        v.extend_from_slice(extra);
        parse(&args(&v))
    };
    let body = cancel(&["--agent", "uma-mk", "--reason", "agent stopped"])
        .unwrap()
        .1;
    assert_eq!(body["op"], json!("cancel"));
    assert_eq!(body["agent"], json!("uma-mk"));
    assert_eq!(body["reason"], json!("agent stopped"));
    let own = cancel(&[]).unwrap().1;
    assert!(own.get("agent").is_none() && own.get("reason").is_none());
    assert!(
        cancel(&["--agent", "uma-mk"]).is_err(),
        "--agent needs --reason"
    );
    assert!(
        cancel(&["--reason", "why"]).is_err(),
        "--reason needs --agent"
    );
    assert!(cancel(&["--agent", "Bad Agent", "--reason", "x"]).is_err());
    assert!(parse(&args(&["review", "next", "--agent", "uma-mk"])).is_err());
    assert!(USAGE.contains("--agent <id>"));
}
#[test]
fn the_queue_usage_names_each_train_step() {
    let line = "coor queue merge train <show|built|started|result|confirm|land|done|stop>";
    assert!(USAGE.contains(line), "{USAGE}");
    assert!(crate::queue_train::TRAIN_USAGE.contains("train confirm"));
}
