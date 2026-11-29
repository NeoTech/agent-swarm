//! `coor next` against the local mock broker and a fake GitHub issue list: the Pick order, skip of leased and claimed issues, lane limits, the race of agents, the retry key and the failure paths; behaviour from NeoTech/agent-swarm#9 and docs/protocol.md (section 14).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::{Path, PathBuf};

use common::run::{coor, coor_command, finish, Run};
use common::Broker;
use serde_json::{json, Value};

fn issue(number: u64, day: u32, labels: &[&str]) -> Value {
    json!({"number": number, "createdAt": format!("2026-10-{day:02}T00:00:00Z"), "labels": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>(), "comments": [], "title": "ISSUE-TITLE-TEXT"})
}

/// The fake GitHub list. The hand Pick by AGENTS.md "Issue Law" gives:
/// bug lane 104, 101, 103, 102, 110, 105 and enhancement lane 203, 202, 201.
/// With a free slot in each lane, the lower priority number comes first:
/// 203 (P6) comes before 105 (P7).
fn fixed_set() -> Vec<Value> {
    vec![
        issue(101, 5, &["bug", "P1", "source:agent", "effort:high"]),
        issue(102, 2, &["bug", "P2", "effort:high"]),
        issue(103, 9, &["bug", "P1", "source:agent", "effort:max"]),
        issue(104, 20, &["bug", "P1", "effort:high"]),
        issue(105, 1, &["P7", "source:agent", "effort:low"]),
        issue(106, 1, &["bug", "P1", "claimed"]),
        issue(107, 1, &["bug", "P1", "blocked"]),
        issue(108, 1, &["bug", "P1", "in-review"]),
        issue(109, 1, &["bug", "P1", "needs-research"]),
        issue(110, 3, &["bug", "enhancement", "P3", "effort:medium"]),
        issue(111, 1, &["bug", "P?"]),
        issue(
            201,
            4,
            &["enhancement", "P4", "source:agent", "effort:medium"],
        ),
        issue(202, 8, &["enhancement", "P8", "effort:max"]),
        issue(203, 9, &["enhancement", "P6", "effort:high"]),
        issue(204, 1, &["enhancement", "P4", "claimed"]),
    ]
}

const HAND_PICK: [u64; 9] = [104, 101, 103, 102, 110, 203, 105, 202, 201];

fn write(home: &Path, name: &str, text: &str) -> String {
    let path: PathBuf = home.join(name);
    std::fs::write(&path, text).unwrap();
    path.to_string_lossy().into_owned()
}

fn issues_file(home: &Path, set: &[Value]) -> String {
    write(home, "issues.json", &Value::Array(set.to_vec()).to_string())
}

/// The built-in Pick order with no lane limit, to see the whole order.
fn rules_without_limits(home: &Path) -> String {
    write(
        home,
        "pick-order.toml",
        &coor::pick_rules::DEFAULT_RULES.replace("limit = 2", ""),
    )
}

fn line(stdout: &str) -> Value {
    assert_eq!(stdout.lines().count(), 1, "one JSON line: {stdout:?}");
    serde_json::from_str(stdout.trim()).unwrap()
}

fn issue_of(run: &Run) -> u64 {
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    line(&run.stdout)["key"]
        .as_str()
        .unwrap()
        .strip_prefix("issue:")
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn next_gives_the_issue_of_the_hand_pick_and_takes_its_lease() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let file = issues_file(&home, &fixed_set());
    let run = coor(&home, &["next", "--issues", &file]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stderr, "");
    let lease = line(&run.stdout);
    assert_eq!(
        (
            lease["key"].as_str(),
            lease["holder"].as_str(),
            lease["kind"].as_str(),
            lease["lane"].as_str()
        ),
        (
            Some("issue:104"),
            Some("m5-worker-1"),
            Some("work"),
            Some("bug")
        )
    );
    assert_eq!(broker.state.leases.table.lock().unwrap().len(), 1);
    let lines = broker.state.request_lines.lock().unwrap().clone();
    assert_eq!(
        lines,
        vec![
            "GET /v1/channels/NeoTech/Camcraft/leases HTTP/1.1",
            "POST /v1/channels/NeoTech/Camcraft/next HTTP/1.1"
        ]
    );
    // The broker gets issue numbers, lane names, limits and the retry key. It gets no issue text, time or holder.
    let posts = broker.state.posts.lock().unwrap().clone();
    assert_eq!(posts.len(), 1);
    let mut fields: Vec<&String> = posts[0].as_object().unwrap().keys().collect();
    fields.sort();
    assert_eq!(fields, ["candidates", "limits", "nonce", "used"]);
    let sent: Vec<u64> = posts[0]["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["issue"].as_u64().unwrap())
        .collect();
    assert_eq!(sent, HAND_PICK);
    assert_eq!(
        posts[0]["candidates"][0],
        json!({"issue": 104, "lane": "bug"})
    );
    assert_eq!(posts[0]["limits"], json!({"bug": 2, "enhancement": 2}));
    assert_eq!(
        posts[0]["used"],
        json!({"bug": 1, "enhancement": 1}),
        "the claimed issues 106 and 204 hold one slot each"
    );
    assert!(!posts[0].to_string().contains("ISSUE-TITLE-TEXT"));
    assert!(!run.stdout.contains(broker.token()) && !run.stdout.contains("ISSUE-TITLE-TEXT"));
}

#[test]
fn each_call_gives_the_next_issue_of_the_pick_order_and_then_exit_5() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let file = issues_file(&home, &fixed_set());
    let rules = rules_without_limits(&home);
    let mut given = Vec::new();
    for _ in 0..HAND_PICK.len() {
        given.push(issue_of(&coor(
            &home,
            &["next", "--issues", &file, "--rules", &rules],
        )));
    }
    assert_eq!(
        given, HAND_PICK,
        "the same issues as the hand Pick, in the same order"
    );
    let empty = coor(&home, &["next", "--issues", &file, "--rules", &rules]);
    assert_eq!((empty.code, empty.stdout.as_str()), (Some(5), ""));
    assert_eq!(empty.stderr.lines().count(), 1);
    assert!(
        empty.stderr.contains("no issue is free"),
        "{}",
        empty.stderr
    );
    // The skipped issues never got a lease.
    let table = broker.state.leases.table.lock().unwrap();
    for skipped in [106, 107, 108, 109, 111, 204] {
        assert!(
            !table.contains_key(&format!("issue:{skipped}")),
            "{skipped}"
        );
    }
}

#[test]
fn the_lane_limit_of_two_holds_with_the_claims_of_github() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let file = issues_file(&home, &fixed_set());
    // Bug lane: 106 is `claimed` on GitHub, so one slot is free. The same for the enhancement lane (204).
    assert_eq!(issue_of(&coor(&home, &["next", "--issues", &file])), 104);
    assert_eq!(
        issue_of(&coor(&home, &["next", "--issues", &file])),
        203,
        "the bug lane is full: the first enhancement"
    );
    let full = coor(&home, &["next", "--issues", &file]);
    assert_eq!((full.code, full.stdout.as_str()), (Some(5), ""));
    assert!(
        full.stderr.contains("in a lane that is full"),
        "{}",
        full.stderr
    );
    // A release frees the slot.
    assert_eq!(coor(&home, &["lease", "release", "104"]).code, Some(0));
    assert_eq!(
        issue_of(&coor(&home, &["next", "--issues", &file, "--lane", "bug"])),
        104
    );
    let lane = coor(&home, &["next", "--issues", &file, "--lane", "enhancement"]);
    assert_eq!(lane.code, Some(5));
}

#[test]
fn a_leased_issue_is_skipped_and_the_options_select() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let other = broker.agent_home("m5-worker-2");
    let file = issues_file(&home, &fixed_set());
    let rules = rules_without_limits(&home);
    assert_eq!(coor(&other, &["lease", "take", "104"]).code, Some(0));
    assert_eq!(
        coor(&home, &["lease", "take", "103", "--kind", "research"]).code,
        Some(0)
    );
    assert_eq!(
        issue_of(&coor(
            &home,
            &["next", "--issues", &file, "--rules", &rules]
        )),
        101
    );
    assert_eq!(
        issue_of(&coor(
            &home,
            &[
                "next",
                "--issues",
                &file,
                "--rules",
                &rules,
                "--lane",
                "enhancement"
            ]
        )),
        203
    );
    assert_eq!(
        issue_of(&coor(
            &home,
            &["next", "--issues", &file, "--rules", &rules, "--effort", "max"]
        )),
        202
    );
    assert_eq!(
        issue_of(&coor(
            &home,
            &[
                "next",
                "--issues",
                &file,
                "--rules",
                &rules,
                "--effort=low",
                "--lane=bug"
            ]
        )),
        105
    );
    // With the limits: the plain work lease of 104 holds a bug slot, with the claim of 106.
    let limited = coor(&other, &["next", "--issues", &file, "--lane", "bug"]);
    assert_eq!(limited.code, Some(5), "{}", limited.stdout);
}

#[test]
fn eight_agents_ask_at_the_same_time_and_no_two_get_the_same_issue() {
    let broker = Broker::start();
    let homes: Vec<PathBuf> = (1..=8)
        .map(|n| broker.agent_home(&format!("m5-worker-{n}")))
        .collect();
    let file = issues_file(&homes[0], &fixed_set());
    let rules = rules_without_limits(&homes[0]);
    let children: Vec<_> = homes
        .iter()
        .map(|home| {
            coor_command(home, &["next", "--issues", &file, "--rules", &rules])
                .spawn()
                .unwrap()
        })
        .collect();
    let runs: Vec<Run> = children.into_iter().map(finish).collect();
    let mut given: Vec<u64> = runs.iter().map(issue_of).collect();
    given.sort();
    let mut first_eight = HAND_PICK[..8].to_vec();
    first_eight.sort();
    assert_eq!(
        given, first_eight,
        "eight different issues: the first eight of the Pick order"
    );
    for run in &runs {
        let lease = line(&run.stdout);
        let table = broker.state.leases.table.lock().unwrap();
        assert_eq!(
            table[lease["key"].as_str().unwrap()]["holder"],
            lease["holder"],
            "the printed lease is the lease of the broker"
        );
    }
    // With the lane limits, the same race gives one bug and one enhancement.
    let second = Broker::start();
    let homes: Vec<PathBuf> = (1..=6)
        .map(|n| second.agent_home(&format!("m5-worker-{n}")))
        .collect();
    let file = issues_file(&homes[0], &fixed_set());
    let children: Vec<_> = homes
        .iter()
        .map(|home| {
            coor_command(home, &["next", "--issues", &file])
                .spawn()
                .unwrap()
        })
        .collect();
    let runs: Vec<Run> = children.into_iter().map(finish).collect();
    let mut codes: Vec<_> = runs.iter().map(|run| run.code).collect();
    codes.sort();
    assert_eq!(
        codes,
        vec![Some(0), Some(0), Some(5), Some(5), Some(5), Some(5)]
    );
    let mut won: Vec<u64> = runs
        .iter()
        .filter(|run| run.code == Some(0))
        .map(issue_of)
        .collect();
    won.sort();
    assert_eq!(won, vec![104, 203]);
    assert!(runs
        .iter()
        .filter(|run| run.code == Some(5))
        .all(|run| run.stdout.is_empty()));
}

#[test]
fn a_claim_comment_of_a_contributor_holds_the_issue() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let mut set = fixed_set();
    // A claim comment far in the future is always newer than 48 hours.
    set[3]["comments"] = json!([{"author": {"login": "sam"}, "authorAssociation": "NONE", "body": "/claim", "createdAt": "2999-01-01T00:00:00Z"}]);
    // The claim comment of a collaborator is not the record: the label is.
    set[0]["comments"] = json!([{"author": {"login": "kim"}, "authorAssociation": "COLLABORATOR", "body": "claimed: old text", "createdAt": "2999-01-01T00:00:00Z"}]);
    let file = issues_file(&home, &set);
    let rules = rules_without_limits(&home);
    assert_eq!(
        issue_of(&coor(
            &home,
            &["next", "--issues", &file, "--rules", &rules]
        )),
        101
    );
    assert_eq!(
        issue_of(&coor(
            &home,
            &["next", "--issues", &file, "--rules", &rules]
        )),
        103
    );
    assert!(!broker
        .state
        .leases
        .table
        .lock()
        .unwrap()
        .contains_key("issue:104"));
}

#[test]
fn a_lost_answer_is_tried_again_with_the_same_key_and_gives_one_lease() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let file = issues_file(&home, &fixed_set());
    let rules = rules_without_limits(&home);
    // One lost answer: coor sends the request again with the same retry key.
    broker
        .state
        .drop_posts
        .store(1, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        issue_of(&coor(
            &home,
            &["next", "--issues", &file, "--rules", &rules]
        )),
        104
    );
    assert_eq!(
        broker.state.leases.table.lock().unwrap().len(),
        1,
        "the retry made no second lease"
    );
    let posts = broker.state.posts.lock().unwrap().clone();
    assert_eq!(posts.len(), 2);
    assert_eq!(posts[0]["nonce"], posts[1]["nonce"]);
    // Each attempt lost: exit code 1, no lease on stdout, and the retry key on stderr.
    broker
        .state
        .drop_posts
        .store(3, std::sync::atomic::Ordering::SeqCst);
    let lost = coor(&home, &["next", "--issues", &file, "--rules", &rules]);
    assert_eq!((lost.code, lost.stdout.as_str()), (Some(1), ""));
    assert_eq!(lost.stderr.lines().count(), 1);
    let key = lost
        .stderr
        .split("--nonce ")
        .nth(1)
        .and_then(|rest| rest.split(',').next())
        .unwrap()
        .to_string();
    assert_eq!(
        broker.state.leases.table.lock().unwrap().len(),
        2,
        "the broker gave a lease that the caller did not see"
    );
    // The same command with the key finds that lease. It does not take a third issue.
    let found = coor(
        &home,
        &[
            "next", "--issues", &file, "--rules", &rules, "--nonce", &key,
        ],
    );
    assert_eq!(issue_of(&found), 101);
    assert_eq!(broker.state.leases.table.lock().unwrap().len(), 2);
    assert!(!lost.stderr.contains(broker.token()));
}

#[test]
fn a_broker_that_is_down_gives_exit_1_and_no_issue_and_a_dry_run_needs_no_broker() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let file = issues_file(&home, &fixed_set());
    let dead = common::free_addr();
    let url = format!("http://{dead}");
    let down = coor(&home, &["next", "--issues", &file, "--worker-url", &url]);
    assert_eq!(
        (down.code, down.stdout.as_str()),
        (Some(1), ""),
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
