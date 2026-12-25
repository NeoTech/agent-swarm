//! `coor next` failure paths: a down broker, bad input and the GitHub CLI fallback; behaviour from NeoTech/agent-swarm#9 and docs/protocol.md (section 14).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The last test uses a fake GitHub CLI (a shell script) and runs on Unix only.
#![cfg_attr(not(unix), allow(unused_imports, dead_code))]

mod common;

use common::next_fixtures::{fixed_set, issue, issue_of, issues_file, line, write, HAND_PICK};
use common::run::{coor, coor_command, finish};
use common::Broker;
use serde_json::json;

#[test]
fn a_broker_that_is_down_gives_exit_6_and_no_issue_and_a_dry_run_needs_no_broker() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let file = issues_file(&home, &fixed_set());
    let dead = common::free_addr();
    let url = format!("http://{dead}");
    common::run::credentials_for(&home, &url);
    let down = coor(&home, &["next", "--issues", &file, "--worker-url", &url]);
    assert_eq!(
        (down.code, down.stdout.as_str()),
        (Some(6), ""),
        "{}",
        down.stderr
    );
    assert_eq!(down.stderr.lines().count(), 1);
    // The fallback: the order by the issue list only. It takes no lease.
    let dry = coor(
        &home,
        &["next", "--issues", &file, "--worker-url", &url, "--dry-run"],
    );
    assert_eq!(dry.code, Some(0), "{}", dry.stderr);
    let shown = line(&dry.stdout);
    assert_eq!(shown["dry_run"], true);
    let order: Vec<u64> = shown["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["issue"].as_u64().unwrap())
        .collect();
    assert_eq!(order, HAND_PICK);
    assert_eq!(
        shown["candidates"][0],
        json!({"issue": 104, "lane": "bug", "priority": "P1"})
    );
    assert_eq!(shown["used"], json!({"bug": 1, "enhancement": 1}));
    assert!(
        broker.state.request_lines.lock().unwrap().is_empty(),
        "a dry run calls no broker"
    );
    // A dry run reads no token: it works with no credentials file.
    std::fs::remove_file(home.join("credentials")).unwrap();
    assert_eq!(
        coor(
            &home,
            &[
                "next",
                "--issues",
                &file,
                "--dry-run",
                "--lane",
                "enhancement"
            ]
        )
        .code,
        Some(0)
    );
    assert_eq!(
        coor(&home, &["next", "--issues", &file]).code,
        Some(2),
        "a real run needs the token"
    );
}

#[test]
fn bad_input_is_a_clean_error_and_takes_no_lease() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let file = issues_file(&home, &fixed_set());
    let help = coor(&home, &["next", "--help"]);
    assert_eq!(help.code, Some(0));
    assert!(help.stdout.contains("Usage: coor next") && help.stdout.contains("COOR_WORKER_URL"));
    for (args, code) in [
        (vec!["next", "--issues", &file, "--lane", "docs"], 2),
        (vec!["next", "--issues", &file, "--budget", "5"], 2),
        (
            vec![
                "next",
                "--issues",
                &file,
                "--rules",
                "/nonexistent/coor/rules.toml",
            ],
            2,
        ),
        (vec!["next", "--issues", "/nonexistent/coor/issues.json"], 1),
    ] {
        let run = coor(&home, &args);
        assert_eq!(
            (run.code, run.stdout.as_str()),
            (Some(code), ""),
            "{args:?}: {}",
            run.stderr
        );
        assert_eq!(run.stderr.lines().count(), 1, "{args:?}");
    }
    for bad in ["", "{}", "[{\"number\": 7}]", "not json"] {
        let path = write(&home, "bad.json", bad);
        let run = coor(&home, &["next", "--issues", &path]);
        assert_eq!((run.code, run.stdout.as_str()), (Some(1), ""), "{bad}");
    }
    // An issue with no priority is not given, and one note says so.
    let untriaged = write(
        &home,
        "untriaged.json",
        &json!([issue(7, 1, &["bug"])]).to_string(),
    );
    let run = coor(&home, &["next", "--issues", &untriaged]);
    assert_eq!(run.code, Some(5));
    assert!(run.stderr.contains("no priority label"), "{}", run.stderr);
    assert!(broker.state.leases.table.lock().unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn without_issues_coor_runs_the_github_cli_and_gives_it_no_token() {
    use std::os::unix::fs::PermissionsExt;
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let file = issues_file(&home, &fixed_set());
    let args_file = home.join("gh-args.txt");
    let script = home.join("fake-gh");
    let body = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nenv > '{}.env'\ncat '{file}'\n",
        args_file.display(),
        args_file.display()
    );
    std::fs::write(&script, body).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    let run = finish(
        coor_command(&home, &["next"])
            .env("COOR_GH", &script)
            .spawn()
            .unwrap(),
    );
    assert_eq!(issue_of(&run), 104);
    let args: Vec<String> = std::fs::read_to_string(&args_file)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(
        args[..6],
        [
            "issue",
            "list",
            "--repo",
            "NeoTech/Camcraft",
            "--state",
            "open"
        ]
    );
    // The coor token is not in the arguments or the environment of the child.
    let seen = format!(
        "{}{}",
        args.join(" "),
        std::fs::read_to_string(format!("{}.env", args_file.display())).unwrap()
    );
    assert!(!seen.contains(broker.token()));
    // A failed GitHub call: exit code 1, no lease, one line with the first error line of the child.
    std::fs::write(
        &script,
        "#!/bin/sh\necho 'HTTP 502: bad gateway' >&2\nexit 1\n",
    )
    .unwrap();
    let before = broker.state.leases.table.lock().unwrap().len();
    let failed = finish(
        coor_command(&home, &["next"])
            .env("COOR_GH", &script)
            .spawn()
            .unwrap(),
    );
    assert_eq!((failed.code, failed.stdout.as_str()), (Some(1), ""));
    assert!(
        failed.stderr.contains("HTTP 502: bad gateway") && failed.stderr.lines().count() == 1,
        "{}",
        failed.stderr
    );
    assert_eq!(broker.state.leases.table.lock().unwrap().len(), before);
}
