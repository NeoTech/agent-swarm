//! The work check of `coor agent run` (NeoTech/agent-swarm#696): no work starts no model, a message wakes the loop, a check that fails or is not sure starts the session, and a session starts after WORK_CHECK_MAX_H, against the local test broker, a fake GitHub CLI and fake tool programs.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use coor::agent::record::{add_session, now, stamp};
    use serde_json::{json, Value};

    use super::common::agent_run::{term, Agent};

    const HOUR: i64 = 3600;
    const IDLE: &str = "RESULT: IDLE no work";

    fn script(path: &Path, text: &str) {
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// An agent whose last session started `age` seconds ago with `result`.
    fn agent(extra: &[(&str, &str)], age: i64, result: &str) -> Agent {
        let agent = Agent::new("claude", extra);
        let at = stamp(now() - age);
        let row = [at.as_str(), "claude", "-", "0", "5", result];
        add_session(&agent.root().join("runs"), row).unwrap();
        agent
    }

    /// An agent with a command of the owner that ends with `code`.
    fn with_command(code: i32, extra: &[(&str, &str)], age: i64) -> Agent {
        let agent = agent(extra, age, IDLE);
        let check = agent.bin.join("owner-check");
        script(
            &check,
            &format!("#!/bin/sh\necho \"$1 $(pwd) $COOR_HOME\" >> \"$FAKE_DIR/checks\"\necho why >&2\nexit {code}\n"),
        );
        agent.set_env(&[("WORK_CHECK", &format!("{} --all", check.display()))]);
        agent
    }

    /// An agent with the built-in check, and a GitHub with no work in it.
    fn with_builtin(result: &str) -> Agent {
        let agent = agent(&[("WORK_CHECK", "builtin")], 60, result);
        script(
            &agent.bin.join("fake-gh"),
            r#"#!/bin/sh
case "$*" in
  *digest.toml*) echo "HTTP 404" >&2; exit 1 ;;
  "api user"*) echo bot ;;
  "pr list"*"@me"*) cat "$FAKE_DIR/own" ;;
  "pr list"*) cat "$FAKE_DIR/prs" ;;
  "issue list"*) cat "$FAKE_DIR/issues" ;;
  *"/collaborators"*) echo qsmits ;;
  *) true ;;
esac
"#,
        );
        for list in ["own", "prs", "issues"] {
            github(&agent, list, &json!([]));
        }
        agent
    }

    /// Set one list of the fake GitHub.
    fn github(agent: &Agent, list: &str, value: &Value) {
        std::fs::write(agent.fake.join(list), value.to_string()).unwrap();
    }

    /// The loop starts its session, and the log has `why`.
    fn starts(agent: &Agent, why: &str) {
        let ran = agent.run(&["--rounds", "1"], "ok");
        let log = agent.log();
        assert_eq!(ran.code, Some(0), "{}\n{log}", ran.stderr);
        assert!(log.contains(why), "no '{why}' in:\n{log}");
        assert_eq!(agent.calls().len(), 1, "{log}");
        assert!(!log.contains("no work since"), "{log}");
        agent.assert_no_token(&[&ran.stdout, &ran.stderr]);
    }

    fn end(agent: &Agent, mut child: super::common::tied::Started) {
        term(&child);
        assert!(child.wait().unwrap().success(), "{}", agent.log());
        agent.assert_no_token(&[]);
    }

    #[test]
    fn no_work_starts_no_model_and_the_status_counts_the_saved_sessions() {
        let agent = with_command(20, &[], 60);
        let child = agent.spawn(&[], "ok");
        agent.wait_log("sessions saved 2, in total 2; next check in 1 s", 20);
        end(&agent, child);
        assert!(agent.calls().is_empty(), "{}", agent.log());
        assert_eq!(agent.sessions().len(), 1);
        // The command runs in the clone, with its argument and the folder of the agent.
        let root = agent.root();
        let want = format!(
            "--all {} {}",
            root.join("Camcraft").display(),
            root.join("coor").display()
        );
        let checks = std::fs::read_to_string(agent.fake.join("checks")).unwrap();
        assert_eq!(checks.lines().next(), Some(want.as_str()));
        let statuses = agent.f.broker.state.statuses.lock().unwrap().clone();
        let shown = |s: &Value| {
            let text = s["text"].as_str().unwrap_or("");
            s["state"] == "sleeping"
                && s["until"].is_string()
                && text.starts_with("no work since 20")
                && text.contains("sessions saved 2")
        };
        assert!(statuses.iter().any(shown), "{statuses:?}");

        // A restart of the loop keeps the count.
        let child = agent.spawn(&[], "ok");
        agent.wait_log("sessions saved 3, in total 3", 20);
        end(&agent, child);
    }

    #[test]
    fn a_message_ends_the_wait_and_starts_a_session() {
        let agent = with_command(20, &[("IDLE_SLEEP_S", "300")], 60);
        let child = agent.spawn(&[], "ok");
        agent.wait_log("next check in 300 s", 20);
        agent.f.broker.push_raw(json!({
            "v": 1, "channel": "NeoTech/Camcraft", "ts": "2099-01-01T00:00:00.000Z",
            "kind": "msg", "from": "lead", "to": "sender-from-token", "body": "REQ review 7"
        }));
        let start = Instant::now();
        agent.wait_log("work check: a message waits", 20);
        agent.wait_log("session end", 20);
        assert!(start.elapsed() < Duration::from_secs(40));
        end(&agent, child);
        let call = &agent.calls()[0];
        assert!(call.contains("inbox.d/"), "{call}");
        let saved = std::fs::read_to_string(agent.root().join("work-check.json")).unwrap();
        let saved: Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(saved, json!({"since": null, "row": 0, "total": 1}));
    }

    #[test]
    fn a_check_that_found_work_fails_or_cannot_run_starts_the_session() {
        starts(
            &with_command(0, &[], 60),
            "work check: the command found work",
        );
        starts(
            &with_command(3, &[], 60),
            "work check not sure, a session starts: the command gave exit 3: why",
        );
        let agent = with_command(20, &[], 60);
        std::fs::remove_file(agent.bin.join("owner-check")).unwrap();
        starts(&agent, "work check not sure, a session starts: ");
    }

    #[test]
    fn a_session_starts_after_the_longest_time_with_no_check() {
        let limit = [("WORK_CHECK_MAX_H", "2")];
        for (extra, age, why) in [
            (&limit[..], 2 * HOUR, "no session started in the last 2 h"),
            (&[][..], 6 * HOUR, "no session started in the last 6 h"),
            // A clock that went back is not sure.
            (&[][..], -HOUR, "no session started in the last 6 h"),
        ] {
            let agent = with_command(20, extra, age);
            starts(&agent, why);
            assert!(!agent.fake.join("checks").exists());
        }
        // No session is on record: the first round of an agent.
        let agent = with_command(20, &[], 60);
        std::fs::remove_file(agent.root().join("runs/sessions.tsv")).unwrap();
        starts(&agent, "no earlier session is on record");
    }

    #[test]
    fn the_builtin_check_finds_no_work_in_an_empty_repository() {
        let agent = with_builtin(IDLE);
        let child = agent.spawn(&[], "ok");
        agent.wait_log("work check: no work since", 60);
        end(&agent, child);
        assert!(agent.calls().is_empty(), "{}", agent.log());
    }

    #[test]
    fn the_builtin_check_finds_an_own_pr_an_issue_and_a_review() {
        let agent = with_builtin(IDLE);
        let own = json!([{
            "number": 7, "body": "Agent: sender-from-token · bot", "labels": [],
            "mergeable": "CONFLICTING", "reviewDecision": "", "statusCheckRollup": [],
            "reviews": [], "comments": []
        }]);
        github(&agent, "own", &own);
        starts(&agent, "work check: PR #7 conflicts with its base");

        let agent = with_builtin(IDLE);
        let issues = json!([{
            "number": 8, "labels": [{"name": "P3"}, {"name": "bug"}],
            "createdAt": "2026-12-20T05:00:00Z", "comments": []
        }]);
        github(&agent, "issues", &issues);
        starts(&agent, "work check: an issue is free");

        let agent = with_builtin(IDLE);
        let prs = json!([{
            "number": 51, "title": "fix: first review", "author": {"login": "qsmits"},
            "isDraft": false, "headRefOid": "c0bc61782fc91c55a11a77ee46ed5677c60872e4",
            "headRefName": "issue/100-rev", "mergeable": "MERGEABLE", "labels": [{"name": "P3"}],
            "createdAt": "2026-12-20T05:00:00Z", "updatedAt": "2026-12-20T06:00:00Z",
            "body": "Agent: q1 · qsmits", "files": [], "statusCheckRollup": [],
            "closingIssuesReferences": [], "commits": []
        }]);
        github(&agent, "prs", &prs);
        starts(&agent, "work check: PR #51 waits for a review or an audit");
    }

    #[test]
    fn the_builtin_check_is_not_sure_after_other_ends_and_failed_reads() {
        // The session can have left work that no list shows.
        for result in ["RESULT: DONE #4", "RESULT: STOPPED", ""] {
            let agent = with_builtin(result);
            starts(&agent, "the last session did not end with RESULT: IDLE");
        }
        for (list, why) in [
            ("own", "the PR list is not valid"),
            ("issues", "coor next --dry-run gave exit"),
            ("prs", "coor digest --help-wanted gave exit"),
        ] {
            let agent = with_builtin(IDLE);
            std::fs::write(agent.fake.join(list), "not json").unwrap();
            starts(&agent, why);
        }
    }

    #[test]
    fn the_default_has_no_check_and_init_reports_the_setting() {
        let agent = agent(&[], 60, IDLE);
        let ran = agent.run(&["--rounds", "1"], "ok");
        assert_eq!(ran.code, Some(0), "{}", agent.log());
        assert_eq!(agent.calls().len(), 1);
        assert!(!agent.log().contains("work check"), "{}", agent.log());
        let check = agent.f.init(&["bot", "--check"], None);
        assert!(
            check.stdout.contains("setting: WORK_CHECK not set"),
            "{}",
            check.stdout
        );
        agent.set_env(&[("WORK_CHECK", "builtin"), ("WORK_CHECK_MAX_H", "0")]);
        let check = agent.f.init(&["bot", "--check"], None);
        assert_eq!(check.code, Some(1), "{}", check.stdout);
        assert!(
            check.stdout.contains("setting: WORK_CHECK_MAX_H 0 is not"),
            "{}",
            check.stdout
        );
    }
}
