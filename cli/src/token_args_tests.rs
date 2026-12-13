//! Unit tests of the `coor token` words in `token_args.rs`.

use super::*;

fn parse(list: &[&str]) -> Result<TokenArgs, CoorError> {
    parse_token(&list.iter().map(|w| w.to_string()).collect::<Vec<_>>())
}

#[test]
fn issue_options() {
    let args = parse(&[
        "issue",
        "m5-worker-2",
        "--role",
        "worker",
        "--out=/x/cred",
        "--channel",
        "a/b",
    ])
    .unwrap();
    assert_eq!(
        args.action,
        TokenAction::Issue {
            agent: "m5-worker-2".into(),
            role: Some("worker".into()),
            owner: None,
            out: "/x/cred".into(),
            ttl_days: None,
            limits: vec![]
        }
    );
    // Least privilege: no --role means that the broker gives the role reader.
    let plain = parse(&[
        "issue",
        "fork-agent",
        "--out",
        "f",
        "--reason",
        "an outside agent",
    ])
    .unwrap();
    assert_eq!(
        plain.action,
        TokenAction::Issue {
            agent: "fork-agent".into(),
            role: None,
            owner: None,
            out: "f".into(),
            ttl_days: None,
            limits: vec![]
        }
    );
    assert_eq!(plain.reason.as_deref(), Some("an outside agent"));
    assert_eq!(
        with_reason(serde_json::json!({"all": true}), Some("x")),
        serde_json::json!({"all": true, "reason": "x"})
    );
    assert_eq!(
        with_reason(serde_json::json!({"all": true}), None),
        serde_json::json!({"all": true})
    );
    assert_eq!(args.overrides.channel.as_deref(), Some("a/b"));
    let args = parse(&[
        "issue",
        "a",
        "--role",
        "sender",
        "--out",
        "f",
        "--ttl-days",
        "7",
        "--rate",
        "3",
        "--streams=1",
        "--rate",
        "5",
        "--body-bytes",
        "100",
        "--leases",
        "0",
    ])
    .unwrap();
    let TokenAction::Issue {
        ttl_days, limits, ..
    } = args.action
    else {
        panic!("not issue")
    };
    assert_eq!(ttl_days, Some(7));
    assert_eq!(
        limits,
        vec![
            ("streams", 1),
            ("messages_per_minute", 5),
            ("body_bytes", 100),
            ("leases", 0)
        ]
    );
}

#[test]
fn list_and_revoke() {
    assert_eq!(parse(&["list"]).unwrap().action, TokenAction::List);
    assert_eq!(parse(&["--help"]).unwrap().action, TokenAction::Help);
    assert_eq!(
        parse(&["revoke", "0123456789abcdef"]).unwrap().action,
        TokenAction::Revoke(RevokeTarget::Token("0123456789abcdef".into()))
    );
    assert_eq!(
        parse(&["revoke", "--agent", "m5-worker-2"]).unwrap().action,
        TokenAction::Revoke(RevokeTarget::Agent("m5-worker-2".into()))
    );
    let all = parse(&["revoke", "--all", "--confirm", "NeoTech/Camcraft"]).unwrap();
    assert_eq!(all.action, TokenAction::Revoke(RevokeTarget::All));
    assert_eq!(all.confirm.as_deref(), Some("NeoTech/Camcraft"));
}

#[test]
fn bad_words_are_usage_errors() {
    for bad in [
        vec![],
        vec!["make"],
        vec!["issue"],
        vec!["issue", "a"],
        vec!["issue", "a", "--role", "worker"],
        vec!["issue", "a", "--out", "f", "--reason", ""],
        vec!["issue", "a", "--out", "f", "--reason", "two\nlines"],
        vec!["list", "--reason", "x"],
        vec!["issue", "a", "--role", "root", "--out", "f"],
        vec!["issue", "a", "--role", "lease", "--out", "f"],
        vec!["issue", "Bad Agent", "--role", "worker", "--out", "f"],
        vec!["issue", "a", "b", "--role", "worker", "--out", "f"],
        vec![
            "issue", "a", "--role", "worker", "--out", "f", "--rate", "x",
        ],
        vec![
            "issue",
            "a",
            "--role",
            "worker",
            "--out",
            "f",
            "--ttl-days",
            "-1",
        ],
        vec![
            "issue", "a", "--role", "worker", "--out", "f", "--token", "x",
        ],
        vec![
            "issue", "a", "--role", "worker", "--out", "f", "--agent", "b",
        ],
        vec!["list", "x"],
        vec!["list", "--role", "worker"],
        vec!["revoke"],
        vec!["revoke", "m5-worker-2"],
        vec!["revoke", "0123456789ABCDEF"],
        vec!["revoke", "0123456789abcdef", "--agent", "a"],
        vec!["revoke", "--agent", "A B"],
        vec!["revoke", "--all"],
        vec!["revoke", "--all=yes", "--confirm", "a/b"],
        vec!["revoke", "--agent", "a", "--confirm", "a/b"],
        vec!["revoke", "--all", "--agent", "a", "--confirm", "a/b"],
        vec!["revoke", "0123456789abcdef", "--out", "f"],
    ] {
        let err = parse(&bad).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{bad:?}");
    }
}

#[test]
fn console_sessions_list_and_revoke_by_github_login() {
    assert_eq!(
        parse(&["list", "--console"]).unwrap().action,
        TokenAction::ListConsole
    );
    let revoke = parse(&[
        "revoke",
        "--console-login",
        "ExampleUser",
        "--reason",
        "laptop lost",
    ])
    .unwrap();
    assert_eq!(
        revoke.action,
        TokenAction::Revoke(RevokeTarget::ConsoleLogin("ExampleUser".into()))
    );
    assert_eq!(revoke.reason.as_deref(), Some("laptop lost"));
    for bad in [
        vec!["revoke", "--console"],
        vec!["issue", "a", "--out", "f", "--console"],
        vec!["list", "--console-login", "ExampleUser"],
        vec!["revoke", "--console-login", "bad login"],
        vec![
            "revoke",
            "--console-login",
            "ExampleUser",
            "--all",
            "--confirm",
            "a/b",
        ],
        vec![
            "revoke",
            "--console-login",
            "ExampleUser",
            "--agent",
            "worker-one",
        ],
        vec![
            "revoke",
            "0123456789abcdef",
            "--console-login",
            "ExampleUser",
        ],
    ] {
        assert!(parse(&bad).is_err(), "{bad:?}");
    }
}

#[test]
fn interactive_issue_allows_missing_values_and_other_verbs_refuse_it() {
    let args = parse(&["issue", "--interactive"]).unwrap();
    assert!(args.interactive);
    assert_eq!(
        args.action,
        TokenAction::Issue {
            agent: String::new(),
            role: None,
            owner: None,
            out: String::new(),
            ttl_days: None,
            limits: vec![]
        }
    );
    for missing in [vec!["issue"], vec!["issue", "a"]] {
        assert!(parse(&missing)
            .unwrap_err()
            .to_string()
            .contains("--interactive"));
    }
    for bad in [
        vec!["list", "--interactive"],
        vec!["revoke", "--all", "--confirm", "a/b", "--interactive"],
        vec!["issue", "--interactive=yes"],
    ] {
        assert_eq!(parse(&bad).unwrap_err().exit_code(), 2, "{bad:?}");
    }
}
