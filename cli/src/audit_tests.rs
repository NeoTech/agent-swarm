//! Tests of `coor admin audit`: options, route, output lines, the more note and the admin secret error (NeoTech/agent-swarm#155, NeoTech/agent-swarm#164).
use super::*;
use serde_json::json;

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| word.to_string()).collect()
}

fn options(words: &[&str]) -> Options {
    parse(&args(words)).unwrap().unwrap().1
}

#[test]
fn filters_go_into_the_route() {
    assert_eq!(route(&options(&[])), "audit");
    assert_eq!(
        route(&options(&[
            "--since",
            "7d",
            "--agent=m5-worker-1",
            "--op",
            "token_revoke"
        ])),
        "audit?since=7d&agent=m5-worker-1&op=token_revoke"
    );
    assert_eq!(
        route(&options(&["--since", "2026-12-01T10:00Z"])),
        "audit?since=2026-12-01T10:00Z"
    );
    assert_eq!(
        route(&options(&["--op", "command", "--limit", "20"])),
        "audit?op=command&limit=20"
    );
    assert_eq!(route(&options(&["--limit=5000"])), "audit?limit=5000");
    assert!(options(&["--json"]).json);
    assert!(parse(&args(&["--help"])).unwrap().is_none());
    let (flags, _) = parse(&args(&["--channel", "example/repo"]))
        .unwrap()
        .unwrap();
    assert_eq!(flags.channel.as_deref(), Some("example/repo"));
}

#[test]
fn bad_filters_are_refused_before_any_request() {
    for words in [
        vec!["--since", "0d"],
        vec!["--since", "7w"],
        vec!["--since", "123456d"],
        vec!["--since", "yesterday"],
        vec!["--since", "2026-12-01T10:00"],
        vec!["--since", "2026-12-01 10:00Z"],
        vec!["--since", "2026-02-31"],
        vec!["--since", "2025-02-29"],
        vec!["--since", "2026-00-10"],
        vec!["--since", "2026-12-01T24:00Z"],
        vec!["--since", "2026-12-01T10:60Z"],
        vec!["--since", "2026-12-01T10:00:60Z"],
        vec!["--agent", "Bad/Agent"],
        vec!["--agent", "all"],
        vec!["--op", "delete"],
        vec!["--op", "token_issue", "--op", "token_revoke"],
        vec!["--json=yes"],
        vec!["--limit", "0"],
        vec!["--limit", "05"],
        vec!["--limit", "5001"],
        vec!["--limit", "-1"],
        vec!["--limit", "all"],
        vec!["--limit", "5", "--limit", "6"],
        vec!["extra"],
        vec!["--since"],
    ] {
        assert!(parse(&args(&words)).is_err(), "{words:?}");
    }
    for since in [
        "30m",
        "12h",
        "99999d",
        "70d",
        "1667h",
        "2028-02-29",
        "2026-12-01T23:59:59Z",
        "2026-12-01",
        "2026-12-01T10:00Z",
        "2026-12-01T10:00:05Z",
        "2026-12-01T10:00:05.1Z",
        "2026-12-01T10:00:05.123Z",
    ] {
        assert!(parse(&args(&["--since", since])).is_ok(), "{since}");
    }
}

#[test]
fn each_entry_is_one_line_without_the_token_of_the_caller() {
    let token = Token::new("coor1.0123456789abcdef.secret-part").unwrap();
    let entry = json!({
        "when": "2026-12-01T10:00:00.000Z",
        "what": "token_revoke",
        "who": "admin secret",
        "target": "token 0123456789abcdef: 1 revoked",
        "why": "seen coor1.0123456789abcdef.secret-part\tin\na log",
    });
    let text = line(&entry, false, &token).unwrap();
    assert_eq!(
        text,
        "2026-12-01T10:00:00.000Z\ttoken_revoke\tadmin secret\ttoken 0123456789abcdef: 1 revoked\tseen <token> in a log\n"
    );
    let json_text = line(&entry, true, &token).unwrap();
    assert!(!json_text.contains("secret-part"));
    assert_eq!(json_text.matches('\n').count(), 1);
    assert!(line(&json!("text"), false, &token).is_err());
    let missing = line(&json!({"what": "command"}), false, &token).unwrap();
    assert_eq!(missing, "\tcommand\t\t\t\n");
}

#[test]
fn a_token_across_the_300_character_cut_leaves_no_part() {
    let token = Token::new("coor1.0123456789abcdef.secret-part").unwrap();
    // The token starts at character 290; `one_line` keeps 300 characters.
    for field in ["who", "target", "why"] {
        let mut entry = json!({"when": "2026-12-01T10:00:00.000Z", "what": "command"});
        entry[field] = json!(format!(
            "{}coor1.0123456789abcdef.secret-part",
            "x".repeat(290)
        ));
        let text = line(&entry, false, &token).unwrap();
        assert!(!text.contains("coor1."), "{field}: {text}");
        assert!(text.contains("<token>"), "{field}: {text}");
    }
}

#[test]
fn a_note_says_when_the_broker_left_out_lines() {
    assert_eq!(more_note(&json!({"entries": [], "more": false}), 0), None);
    assert_eq!(more_note(&json!({"entries": []}), 0), None);
    let note = more_note(&json!({"entries": [], "more": true}), 1000).unwrap();
    assert!(note.contains("the 1000 shown"), "{note}");
    assert!(note.contains("--limit"), "{note}");
    assert!(note.contains("for a security check, use --op"), "{note}");
}

#[test]
fn a_first_line_over_4_mib_gives_one_note_that_does_not_contradict() {
    let answer = json!({"entries": [], "more": true});
    assert!(!says_no_match(&answer, 0, false), "lines match");
    let note = more_note(&answer, 0).unwrap();
    assert!(!note.contains("0 shown"), "{note}");
    assert!(note.contains("larger than the 4 MiB"), "{note}");
    assert!(note.contains("for a security check, use --op"), "{note}");
    let none = json!({"entries": [], "more": false});
    assert!(says_no_match(&none, 0, false));
    assert!(!says_no_match(&none, 0, true), "--json prints no text line");
    assert!(!says_no_match(&none, 2, false));
}

#[test]
fn only_the_admin_secret_gives_an_error_that_names_the_roles() {
    const SECRET: &str = "coor-admin-0123456789abcdef0123456789abcdef";
    let home = std::env::temp_dir().join(format!("coor-audit-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let path = home.join("credentials");
    let _ = std::fs::remove_file(&path);
    // An owner-only file on each platform: mode 0600 on Unix, a private DACL on Windows.
    let mut file = crate::secret_permissions::open_new_private(&path).unwrap();
    std::io::Write::write_all(
        &mut file,
        format!("admin_secret = \"{SECRET}\"\n").as_bytes(),
    )
    .unwrap();
    drop(file);
    let home_text = home.to_string_lossy().into_owned();
    let env = |_: &str| None;
    let mut out = Vec::new();
    let err = run(
        &args(&[
            "--home",
            &home_text,
            "--channel",
            "example/repo",
            "--worker-url",
            "https://coor.example.invalid",
        ]),
        &env,
        &mut out,
    )
    .unwrap_err()
    .to_string();
    std::fs::remove_dir_all(&home).unwrap();
    assert!(
        err.contains("admin secret cannot read the audit history"),
        "{err}"
    );
    assert!(err.contains("admin, channel-admin or coordinator"), "{err}");
    assert!(!err.contains("is not valid"), "{err}");
    // Never Leak: the error names the secret, never its value or a part of it.
    assert!(!err.contains(SECRET), "the error shows the admin secret");
    assert!(
        !err.contains("0123456789abcdef"),
        "the error shows a part of the admin secret"
    );
    assert!(out.is_empty());
}

#[test]
fn jq_is_kept_out_of_the_route_and_a_bad_one_is_a_usage_error() {
    let parsed = options(&["--jq", ".what", "--op", "command"]);
    assert_eq!(parsed.jq.as_deref(), Some(".what"));
    assert_eq!(route(&parsed), "audit?op=command");
    for bad in [
        vec!["--jq", ".["],
        vec!["--jq"],
        vec!["--jq", ".", "--jq", "."],
    ] {
        let err = parse(&args(&bad)).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{bad:?}");
    }
}
