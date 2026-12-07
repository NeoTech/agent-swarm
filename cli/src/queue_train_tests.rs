//! Tests of the merge train CLI (NeoTech/agent-swarm#349): the queue options, the train steps and the answer check.

use super::*;

fn args(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}
const LEASE: &str = "abcdefghijklmnop";
fn sha(c: char) -> String {
    c.to_string().repeat(40)
}

#[test]
fn rules_take_the_train_switch_and_limits_within_bounds() {
    let rule = |extra: &[&str]| {
        let mut v = vec!["merge", "rules", "--reason", "trains"];
        v.extend(extra);
        crate::queue_parse::parse(&args(&v)).map(|(_, body, _)| body)
    };
    let body = rule(&[
        "--train",
        "true",
        "--train-max",
        "8",
        "--train-split",
        "prefixes",
        "--train-start-min",
        "10",
        "--train-timeout-min",
        "240",
        "--train-job-min",
        "225",
        "--train-solo-paths",
        ".github/,scripts/ci/",
    ])
    .unwrap();
    assert_eq!(body["train"], json!(true));
    assert_eq!(body["train_max"], json!(8));
    assert_eq!(body["train_split"], json!("prefixes"));
    assert_eq!(body["train_start_min"], json!(10));
    assert_eq!(body["train_timeout_min"], json!(240));
    assert_eq!(body["train_job_min"], json!(225));
    assert_eq!(body["train_solo_paths"], json!([".github/", "scripts/ci/"]));
    assert_eq!(rule(&["--train", "false"]).unwrap()["train"], json!(false));
    for bad in [
        ["--train-max", "1"],
        ["--train-max", "9"],
        ["--train-split", "halves"],
        ["--train-start-min", "9"],
        ["--train-timeout-min", "241"],
        ["--train-job-min", "4"],
        ["--train-job-min", "226"],
        ["--train-solo-paths", "a,a"],
        ["--train-solo-paths", "../x"],
        ["--train-solo-paths", "/abs"],
        ["--train-solo-paths", "a b"],
        ["--train", "7"],
    ] {
        assert!(rule(&bad).is_err(), "{bad:?}");
    }
    let many: Vec<String> = (0..21).map(|n| format!("p{n}/")).collect();
    assert!(rule(&["--train-solo-paths", &many.join(",")]).is_err());
    assert!(rule(&["--train-solo-paths", &many[..20].join(",")]).is_ok());
    let review = ["review", "rules", "--reason", "x", "--train", "true"];
    assert!(crate::queue_parse::parse(&args(&review)).is_err());
}

#[test]
fn solo_on_enqueue_and_the_solo_operation() {
    let head = sha('a');
    let id = ["--pr", "5", "--head", head.as_str(), "--base", "main"];
    let parse = |v: Vec<&str>| crate::queue_parse::parse(&args(&v)).map(|(_, b, _)| b);
    let mut enqueue = vec!["merge", "enqueue", "--solo"];
    enqueue.extend(id);
    assert_eq!(parse(enqueue.clone()).unwrap()["solo"], json!(true));
    let mut plain = vec!["merge", "enqueue"];
    plain.extend(id);
    assert!(
        parse(plain).unwrap().get("solo").is_none(),
        "no flag: no field"
    );
    let mut review = vec!["review", "enqueue", "--solo", "--host", "h"];
    review.extend(id);
    assert!(parse(review).is_err(), "only a merge entry is solo");
    let mut set = vec!["merge", "solo"];
    set.extend(id);
    let body = parse(set.clone()).unwrap();
    assert_eq!(
        (body["op"].clone(), body["solo"].clone()),
        (json!("solo"), json!(true))
    );
    let mut clear = set.clone();
    clear.extend(["--clear", "--reason", "not a gate change"]);
    let body = parse(clear).unwrap();
    assert_eq!(body["solo"], json!(false));
    assert_eq!(body["reason"], json!("not a gate change"));
    let mut no_reason = set.clone();
    no_reason.push("--clear");
    assert!(parse(no_reason).is_err(), "a clear says why");
    let mut set_reason = set.clone();
    set_reason.extend(["--reason", "x"]);
    assert!(parse(set_reason).is_err());
    assert!(parse(vec!["merge", "solo", "--pr", "5"]).is_err());
}

#[test]
fn check_takes_an_optional_train_id() {
    let head = sha('a');
    let v = [
        "merge",
        "check",
        "--pr",
        "5",
        "--head",
        &head,
        "--base",
        "main",
        "--lease-id",
        LEASE,
        "--train",
        "3",
    ];
    let (_, body, _) = crate::queue_parse::parse(&args(&v)).unwrap();
    assert_eq!(body["train"], json!(3));
    let mut bad = v.to_vec();
    bad[10] = "true";
    assert!(crate::queue_parse::parse(&args(&bad)).is_err());
}

fn view(id: u64, state: &str) -> Value {
    json!({"id": id, "base": "main", "state": state, "lease_id": LEASE, "agent": "merger",
        "members": [{"pr": 5, "head": sha('a')}, {"pr": 6, "head": sha('b')}]})
}

#[test]
fn a_train_answer_of_next_and_check_is_checked() {
    let next = json!({"op": "next", "kind": "merge", "base": "main"});
    for state in ["building", "testing", "split", "red", "green", "landing"] {
        assert!(crate::queue::check_answer(&json!({"train": view(4, state)}), &next).is_ok());
    }
    let check = json!({"op": "check", "kind": "merge", "pr": 5, "head": sha('a'), "base": "main",
        "lease_id": LEASE, "train": 4});
    assert!(crate::queue::check_answer(&json!({"train": view(4, "green")}), &check).is_ok());
    assert!(crate::queue::check_answer(&json!({"train": view(5, "green")}), &check).is_err());
    let mut bad = view(4, "green");
    bad["state"] = json!("flying");
    assert!(crate::queue::check_answer(&json!({"train": bad}), &next).is_err());
    let mut bad = view(4, "green");
    bad["lease_id"] = json!("short");
    assert!(crate::queue::check_answer(&json!({"train": bad}), &next).is_err());
    // The last land of the full set leaves no member until `train done` (review of PR 371).
    let mut empty = view(4, "landing");
    empty["members"] = json!([]);
    assert!(crate::queue::check_answer(&json!({"train": empty}), &next).is_ok());
    let mut bad = view(4, "green");
    bad["members"] = Value::Array(vec![json!({"pr": 1, "head": sha('a')}); 9]);
    assert!(crate::queue::check_answer(&json!({"train": bad}), &next).is_err());
    let mut bad = view(4, "green");
    bad["members"][0]["head"] = json!("xyz");
    assert!(crate::queue::check_answer(&json!({"train": bad}), &next).is_err());
    let review = json!({"op": "next", "kind": "review"});
    assert!(crate::queue::check_answer(&json!({"train": view(4, "green")}), &review).is_err());
}

#[test]
fn each_train_step_builds_its_wire_body() {
    let (c, b, m) = (sha('c'), sha('b'), sha('d'));
    let body = |v: &[&str]| parse(&args(v)).map(|a| Value::Object(a.body));
    assert_eq!(
        body(&[
            "built",
            "--base",
            "main",
            "--train",
            "3",
            "--lease-id",
            LEASE,
            "--base-head",
            &b,
            "--candidate",
            &c,
            "--prs",
            "5,6,7"
        ])
        .unwrap(),
        json!({"op": "train_built", "kind": "merge", "base": "main", "train": 3, "lease_id": LEASE,
            "base_head": b, "candidate": c, "prs": [5, 6, 7]})
    );
    assert_eq!(
        body(&[
            "started",
            "--base",
            "main",
            "--train",
            "3",
            "--candidate",
            &c,
            "--run",
            "41"
        ])
        .unwrap(),
        json!({"op": "train_started", "kind": "merge", "base": "main", "train": 3, "candidate": c, "run": 41})
    );
    assert_eq!(
        body(&[
            "result",
            "--base",
            "main",
            "--train",
            "3",
            "--candidate",
            &c,
            "--run",
            "41",
            "--result",
            "red"
        ])
        .unwrap()["result"],
        json!("red")
    );
    assert_eq!(
        body(&[
            "confirm",
            "--base",
            "main",
            "--train",
            "3",
            "--lease-id",
            LEASE,
            "--candidate",
            &c,
            "--run",
            "41"
        ])
        .unwrap(),
        json!({"op": "train_confirm", "kind": "merge", "base": "main", "train": 3, "lease_id": LEASE,
            "candidate": c, "run": 41})
    );
    let done = parse(&args(&[
        "done",
        "--base",
        "main",
        "--train",
        "3",
        "--lease-id",
        LEASE,
        "--main-head",
        &m,
        "--candidate",
        &c,
    ]))
    .unwrap();
    assert_eq!(done.candidate.as_deref(), Some(c.as_str()));
    assert!(
        done.body.get("candidate").is_none(),
        "the broker gets tree_match, not the candidate"
    );
    let land = parse(&args(&[
        "land",
        "--base",
        "main",
        "--train",
        "3",
        "--lease-id",
        LEASE,
        "--pr",
        "5",
        "--head",
        &b,
        "--repo",
        "example/repo",
    ]))
    .unwrap();
    assert_eq!(land.repo.as_deref(), Some("example/repo"));
    assert!(land.body.get("repo").is_none());
    assert_eq!(
        body(&[
            "stop",
            "--base",
            "main",
            "--train",
            "3",
            "--reason",
            "head moved: #5"
        ])
        .unwrap(),
        json!({"op": "train_stop", "kind": "merge", "base": "main", "train": 3, "reason": "head moved: #5"})
    );
    assert_eq!(
        body(&["show"]).unwrap(),
        json!({"op": "list", "kind": "merge"})
    );
    for bad in [
        vec!["fly"],
        vec![
            "started",
            "--base",
            "main",
            "--train",
            "3",
            "--candidate",
            &c,
        ],
        vec![
            "started",
            "--base",
            "main",
            "--train",
            "3",
            "--candidate",
            "abc",
            "--run",
            "1",
        ],
        vec![
            "result",
            "--base",
            "main",
            "--train",
            "3",
            "--candidate",
            &c,
            "--run",
            "1",
            "--result",
            "blue",
        ],
        vec![
            "built",
            "--base",
            "main",
            "--train",
            "3",
            "--lease-id",
            LEASE,
            "--base-head",
            &b,
            "--candidate",
            &c,
            "--prs",
            "1,2,3,4,5,6,7,8,9",
        ],
        vec![
            "built",
            "--base",
            "main",
            "--train",
            "3",
            "--lease-id",
            LEASE,
            "--base-head",
            &b,
            "--candidate",
            &c,
            "--prs",
            "1,1",
        ],
        vec!["stop", "--base", "main", "--train", "0", "--reason", "x"],
        vec![
            "stop", "--base", "main", "--train", "3", "--reason", "x", "--pr", "5",
        ],
        vec![
            "land",
            "--base",
            "main",
            "--train",
            "3",
            "--lease-id",
            "bad",
            "--pr",
            "5",
            "--head",
            &b,
        ],
    ] {
        assert!(parse(&args(&bad)).is_err(), "{bad:?}");
    }
    assert!(parse(&args(&["--help"])).unwrap().help);
}
