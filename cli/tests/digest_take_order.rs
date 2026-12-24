//! `coor digest --help-wanted --take` with the disk cache against the local mock broker and a fake GitHub CLI that knows GraphQL: no GitHub request follows the take (NeoTech/agent-swarm#634).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use super::common::run::{coor_command, finish};
    use super::common::Broker;
    use serde_json::{json, Value};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";

    /// Each call is one line of `gh.log`.
    fn fake_gh(home: &Path) -> PathBuf {
        let empty = json!({"totalCount": 0, "nodes": []});
        let pr = json!({
            "number": 51, "title": "fix: first review", "state": "OPEN", "isDraft": false,
            "headRefOid": HEAD, "headRefName": "issue/100-rev", "baseRefName": "main",
            "mergeable": "MERGEABLE", "createdAt": "2026-12-20T05:00:00Z",
            "updatedAt": "2026-12-20T06:00:00Z", "body": "Agent: q1 · qsmits",
            "author": {"__typename": "User", "login": "qsmits"},
            "labels": {"nodes": [{"name": "P3"}]}, "files": {"nodes": [{"path": "docs/a.md"}]},
            "closingIssuesReferences": {"nodes": []}, "commits": {"nodes": []},
            "talk": empty, "judged": empty,
        });
        let list = json!({"data": {"repository": {"pullRequests": {
            "pageInfo": {"hasNextPage": false, "endCursor": null}, "nodes": [pr.clone()]}}}});
        let one = json!({"data": {"repository": {"n51": pr}}});
        std::fs::write(home.join("list.json"), list.to_string()).unwrap();
        std::fs::write(home.join("one.json"), one.to_string()).unwrap();
        let body = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 1
cmd="$(echo "$*" | tr '\n' ' ')"
echo "$cmd" >> gh.log
head() { printf 'HTTP/2.0 200 OK\r\n\r\n'; }
case "$cmd" in
  *digest.toml*) echo 'HTTP 404' >&2; exit 1;;
  *"pullRequests(states:OPEN"*) head; cat list.json;;
  *"{number author"*) echo 'HTTP 502' >&2; exit 1;;
  *"n51:pullRequest("*) head; cat one.json;;
  *v3.diff*) head; printf 'diff --git a/docs/a.md b/docs/a.md\n+++ b/docs/a.md\n+text\n';;
  */collaborators*) head; printf 'mkinney\nqsmits\nNeoTech\n';;
  "issue list "*) echo '[]';;
  *) head;;
esac
"#;
        let script = home.join("fake-gh");
        std::fs::write(&script, body).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        script
    }

    /// Review of PR 636: the check of the heads for the cache came after the
    /// take. A tool that stopped the slow command left a lease that the agent
    /// did not know.
    #[test]
    fn no_github_request_follows_the_take() {
        let broker = Broker::start();
        let home = broker.agent_home("uma-agy");
        let script = fake_gh(&home);
        let log = home.join("gh.log");
        // The first list of the leases is before the reads of GitHub, the
        // second one is the check directly after the take.
        let at_take = Arc::new(Mutex::new(None));
        let (state, seen, file) = (broker.state.clone(), at_take.clone(), log.clone());
        *broker.state.leases.on_list.lock().unwrap() = Some(Box::new(move || {
            *state.leases.on_list.lock().unwrap() = Some(Box::new(move || {
                *seen.lock().unwrap() = Some(std::fs::read_to_string(&file).unwrap());
            }));
        }));
        let run = finish(
            coor_command(&home, &["digest", "--help-wanted", "--take"])
                .env("COOR_GH", &script)
                .spawn()
                .unwrap(),
        );
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        let lease: Value = serde_json::from_str(run.stdout.trim()).unwrap();
        assert_eq!(lease["key"], json!("file:pr/51"));
        let calls = at_take.lock().unwrap().clone().expect("a take");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), calls);
        // The run read a new diff and checked its head, and the live check of
        // the PR is the last request before the take.
        let has = |text: &str| calls.lines().any(|line| line.contains(text));
        assert!(has("v3.diff"), "{calls}");
        assert!(has("{headRefOid baseRefName}"), "{calls}");
        let last = calls.lines().last().unwrap();
        assert!(last.contains("{number title state"), "{last}");
    }
}
