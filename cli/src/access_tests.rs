//! Tests of the access request texts and of `coor admin access` (NeoTech/agent-swarm#336).

use super::*;

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| word.to_string()).collect()
}

fn action(words: &[&str]) -> Action {
    parse(&args(words)).unwrap().unwrap().1
}

#[test]
fn approve_needs_a_role_and_has_bounded_options() {
    assert_eq!(
        action(&["approve", "OutsideUser", "--role", "worker"]),
        Action::Approve {
            login: "OutsideUser".into(),
            role: "worker".into(),
            agents: 1,
            days: 90
        }
    );
    assert_eq!(
        action(&[
            "approve",
            "a-b",
            "--role",
            "sender",
            "--agents=3",
            "--expires",
            "30d"
        ]),
        Action::Approve {
            login: "a-b".into(),
            role: "sender".into(),
            agents: 3,
            days: 30
        }
    );
    assert_eq!(action(&["deny", "a-b"]), Action::Deny("a-b".into()));
    assert_eq!(action(&["revoke", "a-b"]), Action::Revoke("a-b".into()));
    assert_eq!(action(&["list", "--channel", "o/r"]), Action::List);
    for words in [
        vec!["approve"],
        vec!["approve", "-bad"],
        vec!["approve", "bad/login"],
        vec!["approve", "a"],
        vec!["approve", "a", "--role", "admin"],
        vec!["approve", "a", "--role", "console"],
        vec!["approve", "a", "--role", "reader", "--agents", "0"],
        vec!["approve", "a", "--role", "reader", "--agents", "17"],
        vec!["approve", "a", "--role", "reader", "--agents", "+2"],
        vec!["approve", "a", "--role", "reader", "--agents", "x"],
        vec!["approve", "a", "--role", "reader", "--expires", "0d"],
        vec!["approve", "a", "--role", "reader", "--expires", "366d"],
        vec!["approve", "a", "--role", "reader", "--expires", "90"],
        vec!["approve", "a", "--role", "reader", "--expires", "12h"],
        vec!["approve", "a", "--role", "worker", "--role", "sender"],
        vec!["deny", "a", "--role", "worker"],
        vec!["revoke", "a", "--expires", "1d"],
        vec!["list", "extra"],
        vec!["remove", "a"],
        vec!["deny", "a", "--unknown"],
    ] {
        assert!(parse(&args(&words)).is_err(), "{words:?}");
    }
    assert!(parse(&args(&["--help"])).unwrap().is_none());
    assert!(parse(&args(&[])).unwrap().is_none());
}

#[test]
fn a_pending_answer_names_the_approve_command_and_stays_short() {
    let text = pending_request(&json!({
        "access": "pending", "login": "OutsideUser", "role": "worker", "agent": "gh-777.w1"
    }))
    .unwrap();
    assert!(text.contains("coor admin access approve OutsideUser --role reader"));
    assert!(text.contains("no token"));
    // The error line of the CLI has at most 300 characters (error.rs): the end must stay.
    let line = CoorError::Refused {
        status: 202,
        code: "access_pending".into(),
        message: text,
    }
    .to_string();
    assert!(line.ends_with("then run this command again"), "{line}");
    for bad in [
        json!({"token": "x"}),
        json!({"access": "pending", "login": "bad/login", "role": "worker"}),
        json!({"access": "pending", "login": "a", "role": "admin"}),
        json!({"access": "approved", "login": "a", "role": "worker"}),
    ] {
        assert!(pending_request(&bad).is_none(), "{bad}");
    }
}

#[test]
fn only_known_access_codes_get_a_fixed_text() {
    let body =
        |code: &str| json!({"error": {"code": code, "message": "private broker data"}}).to_string();
    for (code, _) in REFUSALS {
        let (found, text) = refusal_text(&body(code)).unwrap();
        assert_eq!(found, code);
        assert!(!text.contains("private"));
    }
    assert!(refusal_text(&body("github_access")).is_none());
    assert!(refusal_text("not json").is_none());
}

#[test]
fn list_rows_are_checked_and_stay_on_one_line() {
    let row = json!({
        "login": "OutsideUser", "github_id": 777, "state": "approved", "role": "worker",
        "agent": "gh-777.w1", "requested_at": "2026-12-05T10:00:00.000Z",
        "decided_at": "2026-12-05T11:00:00.000Z", "decided_by": "admin\nsecret",
        "agents": 2, "expires_at": "2027-03-05T11:00:00.000Z"
    });
    assert_eq!(
        row_line(&row).unwrap(),
        "OutsideUser\t777\tapproved\tworker\t2\t2027-03-05T11:00:00.000Z\tgh-777.w1\tadminsecret\n"
    );
    let pending = json!({
        "login": "a", "github_id": 1, "state": "pending", "role": "sender", "agent": null,
        "decided_by": null, "agents": null, "expires_at": null
    });
    assert_eq!(
        row_line(&pending).unwrap(),
        "a\t1\tpending\tsender\t-\t-\t-\t-\n"
    );
    for (key, value) in [
        ("login", json!("bad/login")),
        ("github_id", json!(0)),
        ("state", json!("unknown")),
        ("role", json!("admin")),
        ("agents", json!(true)),
    ] {
        let mut bad = row.clone();
        bad[key] = value;
        assert!(row_line(&bad).is_none(), "{key}");
    }
}
