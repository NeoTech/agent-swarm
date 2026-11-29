//! `coor next` and the three signs of a live contributor claim, against a fake GitHub CLI: an old claim comment with an open pull request or a new branch commit holds the issue; rule of NeoTech/Camcraft AGENTS.md "A claim must be live" (the finding of the review of NeoTech/agent-swarm#38).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The fake GitHub CLI is a shell script: the tests that use it run on Unix only.
#![cfg_attr(not(unix), allow(unused_imports, dead_code))]

mod common;

use std::path::Path;

use common::run::{coor, coor_command, finish, Run};
use common::Broker;
use serde_json::{json, Value};

fn issue(number: u64, labels: &[&str], comments: Value) -> Value {
    json!({"number": number, "createdAt": "2026-10-01T00:00:00Z", "labels": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>(), "comments": comments, "title": "ISSUE-TITLE-TEXT"})
}

/// Issue 104 is first by the Pick order. `sam` claimed it with a comment in 2020 and wrote no later comment.
fn issues() -> String {
    let old_claim = json!([{"author": {"login": "sam"}, "authorAssociation": "NONE", "body": "/claim", "createdAt": "2020-01-01T00:00:00Z"}]);
    json!([
        issue(104, &["bug", "P1"], old_claim),
        issue(105, &["bug", "P2"], json!([]))
    ])
    .to_string()
}

fn branches(name: &str, at: &str) -> String {
    json!({"data": {"user": {"repositories": {"totalCount": 1, "nodes": [
        {"pushedAt": at, "parent": {"nameWithOwner": "NeoTech/Camcraft"}, "refs": {"totalCount": 1, "nodes": [{"name": name, "target": {"committedDate": at}}]}},
    ]}}}})
    .to_string()
}

fn first_of_dry_run(run: &Run) -> u64 {
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let shown: Value = serde_json::from_str(run.stdout.trim()).unwrap();
    shown["candidates"][0]["issue"].as_u64().unwrap()
}

#[cfg(unix)]
fn fake_gh(home: &Path, prs: &str, branch_answer: Option<&str>) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let file = |name: &str, text: &str| {
        let path = home.join(name);
        std::fs::write(&path, text).unwrap();
        path.display().to_string()
    };
    let (issues, prs) = (file("gh-issues.json", &issues()), file("gh-prs.json", prs));
    let api = match branch_answer {
        Some(text) => format!("cat '{}'", file("gh-branches.json", text)),
        None => "echo 'HTTP 502: bad gateway' >&2; exit 1".to_string(),
    };
    let calls = home.join("gh-calls.txt");
    let _ = std::fs::remove_file(&calls);
    let body = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{calls}'\nenv >> '{calls}.env'\ncase \"$1 $2\" in\n'issue list') cat '{issues}';;\n'pr list') cat '{prs}';;\n'api graphql') {api};;\n*) exit 9;;\nesac\n",
        calls = calls.display()
    );
    let script = home.join("fake-gh");
    std::fs::write(&script, body).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    script
}

#[cfg(unix)]
#[test]
fn an_old_claim_with_an_open_pull_request_or_a_new_branch_commit_holds_the_issue() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let calls = || std::fs::read_to_string(home.join("gh-calls.txt")).unwrap();
    let dry = |script: &Path| {
        finish(
            coor_command(&home, &["next", "--dry-run"])
                .env("COOR_GH", script)
                .spawn()
                .unwrap(),
        )
    };
    let no_pr = "[]";
    let pr_of_sam = json!([{"author": {"login": "sam"}, "headRefName": "fix-the-thing", "title": "fix", "body": "PR-BODY-TEXT\nFixes #104"}]).to_string();
    let pr_of_kim = json!([{"author": {"login": "kim"}, "headRefName": "issue/104-x", "title": "fix", "body": "Fixes #104"}]).to_string();

    // Sign 1: an open pull request of the claimant for the issue. The branches are not read.
    let run = dry(&fake_gh(&home, &pr_of_sam, None));
    assert_eq!((first_of_dry_run(&run), run.stderr.as_str()), (105, ""));
    assert_eq!(calls().lines().count(), 2, "{}", calls());
    assert!(calls()
        .lines()
        .nth(1)
        .unwrap()
        .starts_with("pr list --repo NeoTech/Camcraft --state open"));
    assert!(!run.stdout.contains("PR-BODY-TEXT"));

    // Sign 2: a commit in the last 48 hours on the branch of the claimant for the issue.
    let run = dry(&fake_gh(
        &home,
        &pr_of_kim,
        Some(&branches("issue/104-fix", "2999-01-01T00:00:00Z")),
    ));
    assert_eq!((first_of_dry_run(&run), run.stderr.as_str()), (105, ""));
    let seen = calls();
    assert!(
        seen.lines()
            .nth(2)
            .unwrap()
            .starts_with("api graphql -f query=")
            && seen.trim_end().ends_with("-f login=sam -f number=104"),
        "{seen}"
    );

    // None of the three signs: the pull request of a different person, an old commit, a branch of a different issue.
    for answer in [
        branches("issue/104-fix", "2020-01-02T00:00:00Z"),
        branches("issue/1040-fix", "2999-01-01T00:00:00Z"),
    ] {
        let run = dry(&fake_gh(&home, &pr_of_kim, Some(&answer)));
        assert_eq!(
            (first_of_dry_run(&run), run.stderr.as_str()),
            (104, ""),
            "the claim is stale"
        );
    }

    // The branches cannot be read: the issue is held (the safe side), and the notes say so.
    let run = dry(&fake_gh(&home, no_pr, None));
    assert_eq!(first_of_dry_run(&run), 105);
    assert_eq!(run.stderr.lines().count(), 2, "{}", run.stderr);
    assert!(
        run.stderr
            .contains("1 issue(s) with an old claim comment are held")
            && run.stderr.contains("they are held and not given"),
        "{}",
        run.stderr
    );

    // A real run: the lease is that of 105, and the issue of the contributor gets no lease.
    let script = fake_gh(&home, &pr_of_sam, None);
    let run = finish(
        coor_command(&home, &["next"])
            .env("COOR_GH", &script)
            .spawn()
            .unwrap(),
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stdout.contains("\"issue:105\""), "{}", run.stdout);
    assert!(!broker
        .state
        .leases
        .table
        .lock()
        .unwrap()
        .contains_key("issue:104"));
    // The open pull request holds no lane slot ("from the claim until its PR is open").
    assert_eq!(
        broker.state.posts.lock().unwrap()[0]["used"],
        json!({"bug": 0})
    );
    // The coor token is not in the arguments or the environment of a child.
    let env = std::fs::read_to_string(home.join("gh-calls.txt.env")).unwrap();
    assert!(!calls().contains(broker.token()) && !env.contains(broker.token()));
}

#[test]
fn with_an_issue_file_an_old_claim_is_held_and_a_release_comment_frees_it() {
    let broker = Broker::start();
    let home = broker.agent_home("m5-worker-1");
    let path = home.join("issues.json");
    std::fs::write(&path, issues()).unwrap();
    let file = path.to_string_lossy().into_owned();
    // No pull request and no branch is read with --issues: the old claim is held, with one note.
    let run = coor(&home, &["next", "--dry-run", "--issues", &file]);
    assert_eq!(first_of_dry_run(&run), 105);
    assert_eq!(run.stderr.lines().count(), 1, "{}", run.stderr);
    assert!(
        run.stderr
            .contains("1 issue(s) have a claim comment older than the live window"),
        "{}",
        run.stderr
    );
    // A person who can set labels releases the stale claim: the issue is free again.
    let mut set: Value = serde_json::from_str(&issues()).unwrap();
    let release = json!({"author": {"login": "boss"}, "authorAssociation": "OWNER", "body": "claim by @sam released (stale: no open PR, branch commit or comment from the claimant for 48 h) - issue is free again", "createdAt": "2026-11-01T00:00:00Z"});
    set[0]["comments"].as_array_mut().unwrap().push(release);
    std::fs::write(&path, set.to_string()).unwrap();
    let run = coor(&home, &["next", "--dry-run", "--issues", &file]);
    assert_eq!((first_of_dry_run(&run), run.stderr.as_str()), (104, ""));
}
