//! `coor digest --help-wanted --take` against the local mock broker and a fake GitHub CLI (NeoTech/agent-swarm#529).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use super::common::run::{coor_command, finish};
    use super::common::Broker;
    use serde_json::{json, Value};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::Ordering;

    const HEAD: &str = "c0bc61782fc91c55a11a77ee46ed5677c60872e4";

    fn fake_gh(home: &Path, prs: &Value, rev_comment: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let prs_file = home.join("gh-prs.json");
        let rev_file = home.join("gh-rev52.json");
        std::fs::write(&prs_file, prs.to_string()).unwrap();
        std::fs::write(&rev_file, rev_comment).unwrap();
        let body = format!(
            "#!/bin/sh\ncmd=\"$*\"\ncase \"$cmd\" in\n  *digest.toml*) echo 'HTTP 404' >&2; exit 1;;\n  \"pr list \"*) cat '{}';;\n  */collaborators*) printf 'mkinney\\nqsmits\\nNeoTech\\n';;\n  \"issue list \"*) echo '[]';;\n  *issues/52/comments*) cat '{}';;\n  *) true;;\nesac\n",
            prs_file.display(),
            rev_file.display()
        );
        let script = home.join("fake-gh");
        std::fs::write(&script, body).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        script
    }

    #[test]
    fn two_agents_never_pick_the_same_pr_and_third_gets_exit_5() {
        let broker = Broker::start();
        let a1 = broker.agent_home("uma-agy");
        let a2 = broker.agent_home("m3-grok");
        let a3 = broker.agent_home("tank-codex");
        let prs = json!([
            {
                "number": 51, "title": "fix: first review", "author": {"login": "qsmits"},
                "isDraft": false, "headRefOid": HEAD, "headRefName": "issue/100-rev",
                "mergeable": "MERGEABLE", "labels": [{"name": "P3"}],
                "createdAt": "2026-12-20T05:00:00Z", "updatedAt": "2026-12-20T06:00:00Z",
                "body": "Agent: q1 · qsmits", "files": [], "statusCheckRollup": [],
                "closingIssuesReferences": [], "commits": []
            },
            {
                "number": 52, "title": "fix: needs audit", "author": {"login": "qsmits"},
                "isDraft": false, "headRefOid": HEAD, "headRefName": "issue/101-aud",
                "mergeable": "MERGEABLE", "labels": [{"name": "P2"}],
                "createdAt": "2026-12-20T04:00:00Z", "updatedAt": "2026-12-20T06:00:00Z",
                "body": "Agent: q1 · qsmits", "files": [{"path": "crates/post/src/a.rs"}], "statusCheckRollup": [],
                "closingIssuesReferences": [], "commits": []
            }
        ]);
        let rev52 = json!({
            "a": "mkinney", "u": "https://x/r52", "s": "COMMENTED", "t": "2026-12-20T06:30:00Z",
            "b": format!("<!-- pr-reviewer: {HEAD} -->\nAgent: m1-rev · mkinney\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT")
        })
        .to_string();
        let script = fake_gh(&a1, &prs, &rev52);

        let run_take = |home: &Path| {
            finish(
                coor_command(home, &["digest", "--help-wanted", "--take"])
                    .env("COOR_GH", &script)
                    .spawn()
                    .unwrap(),
            )
        };

        // A --repo that is not the channel is refused before any lease.
        let other = finish(
            coor_command(
                &a1,
                &["digest", "--help-wanted", "--take", "--repo", "Other/Repo"],
            )
            .env("COOR_GH", &script)
            .spawn()
            .unwrap(),
        );
        assert_ne!(other.code, Some(0), "{}", other.stdout);
        assert!(
            other.stderr.contains("--repo is Other/Repo"),
            "{}",
            other.stderr
        );
        assert_eq!(other.stdout, "");

        let r1 = run_take(&a1);
        assert_eq!(r1.code, Some(0), "{}", r1.stderr);
        let j1: Value = serde_json::from_str(r1.stdout.trim()).unwrap();
        assert_eq!(j1["key"], json!("file:pr/52"));
        assert_eq!(j1["pr"], json!(52));
        assert_eq!(j1["action"], json!("audit"));
        assert_eq!(j1["holder"], json!("uma-agy"));

        let r2 = run_take(&a2);
        assert_eq!(r2.code, Some(0), "{}", r2.stderr);
        let j2: Value = serde_json::from_str(r2.stdout.trim()).unwrap();
        assert_eq!(j2["key"], json!("file:pr/51"));
        assert_eq!(j2["pr"], json!(51));
        assert_eq!(j2["action"], json!("review"));
        assert_eq!(j2["holder"], json!("m3-grok"));

        let r3 = run_take(&a3);
        assert_eq!(r3.code, Some(5), "{}", r3.stderr);
        assert_eq!(r3.stdout, "");
        assert!(r3.stderr.contains("no PR needs help"), "{}", r3.stderr);
    }

    /// NeoTech/agent-swarm#566: an admin token could release the lease that a
    /// different agent got between a DELETE and its automatic retry.
    #[test]
    fn a_repeated_cleanup_does_not_release_the_new_lease_of_the_key() {
        let broker = Broker::start();
        let home = broker.agent_home("uma-agy");
        let leases = &broker.state.leases;
        *broker.state.identity_role.lock().unwrap() = Some("admin");
        // The first list is empty. The second one, after the take, has a claim on the PR.
        let first = broker.state.clone();
        *leases.on_list.lock().unwrap() = Some(Box::new(move || {
            let second = first.clone();
            *first.leases.on_list.lock().unwrap() = Some(Box::new(move || {
                let claim = json!({"key": "issue:51", "kind": "work", "holder": "m3-grok",
                    "lease_id": "claim-lease-0001"});
                let mut table = second.leases.table.lock().unwrap();
                table.insert("issue:51".into(), claim);
            }));
        }));
        // The release is done, its answer is lost, and a different agent takes the key.
        let lost = broker.state.clone();
        *leases.on_release.lock().unwrap() = Some(Box::new(move |table| {
            let new = json!({"key": "file:pr/51", "kind": "file", "holder": "tank-codex",
                "lease_id": "new-lease-000001", "pr": 51});
            table.insert("file:pr/51".into(), new);
            lost.leases.drop_answers.store(1, Ordering::SeqCst);
        }));
        let prs = json!([{
            "number": 51, "title": "fix: first review", "author": {"login": "qsmits"},
            "isDraft": false, "headRefOid": HEAD, "headRefName": "issue/100-rev",
            "mergeable": "MERGEABLE", "labels": [{"name": "P3"}],
            "createdAt": "2026-12-20T05:00:00Z", "updatedAt": "2026-12-20T06:00:00Z",
            "body": "Agent: q1 · qsmits", "files": [], "statusCheckRollup": [],
            "closingIssuesReferences": [], "commits": []
        }]);
        let script = fake_gh(&home, &prs, "");
        let run = finish(
            coor_command(&home, &["digest", "--help-wanted", "--take"])
                .env("COOR_GH", &script)
                .spawn()
                .unwrap(),
        );
        assert_eq!(run.code, Some(5), "{}{}", run.stdout, run.stderr);
        let calls = leases.calls.lock().unwrap().clone();
        let deletes = calls.iter().filter(|c| c.starts_with("DELETE")).count();
        assert_eq!(deletes, 2, "the release and its retry: {calls:?}");
        let table = leases.table.lock().unwrap();
        assert_eq!(table["file:pr/51"]["holder"], "tank-codex");
        assert_eq!(table["file:pr/51"]["lease_id"], "new-lease-000001");
    }

    /// NeoTech/agent-swarm#590: a refusal releases the own lease with the
    /// reason. The broker writes the one line of the release; coor sends no
    /// second line. The lease of a different agent stays, also with an admin
    /// token, and nothing is written.
    #[test]
    fn a_refusal_releases_the_own_lease_with_the_reason() {
        let broker = Broker::start();
        let own = broker.agent_home("uma-agy");
        let other = broker.agent_home("m3-grok");
        let lease = json!({"key": "file:pr/51", "kind": "file", "holder": "uma-agy",
            "lease_id": "own-lease-0000001", "pr": 51});
        let leases = &broker.state.leases;
        leases.log_releases.store(true, Ordering::SeqCst);
        let put = || {
            leases
                .table
                .lock()
                .unwrap()
                .insert("file:pr/51".into(), lease.clone());
        };
        put();
        let refuse = |home: &Path| {
            let args = [
                "digest",
                "--help-wanted",
                "--refuse",
                "51",
                "--reason",
                "I wrote a commit of it",
            ];
            finish(coor_command(home, &args).spawn().unwrap())
        };
        let bodies = || -> Vec<String> {
            let log = broker.state.log.lock().unwrap();
            log.iter()
                .filter_map(|m| m["body"].as_str().map(str::to_string))
                .collect()
        };
        let line = "uma-agy released file:pr/51 (I wrote a commit of it)";

        *broker.state.identity_role.lock().unwrap() = Some("admin");
        let foreign = refuse(&other);
        assert_eq!(
            foreign.code,
            Some(4),
            "{}{}",
            foreign.stdout,
            foreign.stderr
        );
        assert!(leases.table.lock().unwrap().contains_key("file:pr/51"));
        assert_eq!(bodies(), Vec::<String>::new());
        *broker.state.identity_role.lock().unwrap() = None;

        // The answer of the release is lost: the retry finds no lease.
        let lost = broker.state.clone();
        *leases.on_release.lock().unwrap() = Some(Box::new(move |_| {
            lost.leases.drop_answers.store(1, Ordering::SeqCst);
        }));
        let done = refuse(&own);
        assert_eq!(done.code, Some(0), "{}{}", done.stdout, done.stderr);
        let answer: Value = serde_json::from_str(done.stdout.trim()).unwrap();
        assert_eq!(answer["op"], "refuse");
        assert_eq!(answer["pr"], 51);
        assert!(leases.table.lock().unwrap().is_empty());
        assert_eq!(bodies(), [line]);

        let again = refuse(&own);
        assert_eq!(again.code, Some(4), "{}{}", again.stdout, again.stderr);
        assert_eq!(bodies().len(), 1);

        // A second run releases the lease after this run read it: this run
        // did not release it, so it fails and writes nothing.
        put();
        *leases.before_release.lock().unwrap() = Some(Box::new(|table| {
            table.remove("file:pr/51");
        }));
        let late = refuse(&own);
        assert_eq!(late.code, Some(4), "{}{}", late.stdout, late.stderr);
        assert!(late.stderr.contains("nothing to refuse"), "{}", late.stderr);
        assert_eq!(bodies().len(), 1);

        // Review of PR 615 at 34fa5eff: the first try gets 503 and does
        // nothing, a different run releases the lease, and the retry gets
        // 404. No line has the reason, so the refusal did not happen.
        put();
        leases.fail_releases.store(1, Ordering::SeqCst);
        *leases.before_release.lock().unwrap() = Some(Box::new(|table| {
            table.remove("file:pr/51");
        }));
        let unsaid = refuse(&own);
        assert_eq!(unsaid.code, Some(4), "{}{}", unsaid.stdout, unsaid.stderr);
        assert_eq!(bodies().len(), 1);

        // An older broker knows no lease_id: the refusal releases nothing,
        // and it does not fall back to a release by key.
        put();
        leases.no_lease_id.store(true, Ordering::SeqCst);
        let deletes = || {
            let calls = leases.calls.lock().unwrap();
            calls.iter().filter(|c| c.starts_with("DELETE")).count()
        };
        let sent = deletes();
        let old = refuse(&own);
        assert_ne!(old.code, Some(0), "{}{}", old.stdout, old.stderr);
        assert!(old.stderr.contains("update the broker"), "{}", old.stderr);
        assert!(leases.table.lock().unwrap().contains_key("file:pr/51"));
        assert_eq!(deletes(), sent + 1);
    }

    /// Review of PR 611: the note of a failed commit read went to a stderr
    /// that nobody reads. The run stopped with exit code 101 and no answer.
    #[test]
    fn a_closed_stderr_does_not_stop_a_run_with_a_note() {
        let broker = Broker::start();
        let home = broker.agent_home("uma-agy");
        let pr = |number: u64, mergeable: &str, updated: &str| {
            json!({
                "number": number, "title": "fix: a", "author": {"login": "qsmits"},
                "isDraft": false, "headRefOid": HEAD, "headRefName": format!("issue/{number}-a"),
                "mergeable": mergeable, "labels": [{"name": "P3"}],
                "createdAt": "2026-01-01T05:00:00Z", "updatedAt": updated,
                "body": "Agent: q1 · qsmits", "files": [], "statusCheckRollup": [],
                "closingIssuesReferences": [], "commits": []
            })
        };
        // PR 50 is idle for too long to be a takeover. It gives only the note.
        let prs = json!([
            pr(50, "CONFLICTING", "2026-01-01T06:00:00Z"),
            pr(51, "MERGEABLE", "2026-12-20T06:00:00Z")
        ]);
        let script = fake_gh(&home, &prs, "");
        let body = std::fs::read_to_string(&script).unwrap();
        let failing = "  *pulls/50/commits*) echo 'HTTP 502' >&2; exit 1;;\n  *) true;;";
        assert!(body.contains("  *) true;;"));
        std::fs::write(&script, body.replace("  *) true;;", failing)).unwrap();

        let base = ["digest", "--help-wanted"];
        for more in [&["--json"][..], &["--jq", "."], &["--take"]] {
            let args = [&base[..], more].concat();
            let start = |stderr: Option<std::io::PipeWriter>| {
                let mut command = coor_command(&home, &args);
                command.env("COOR_GH", &script);
                if let Some(stderr) = stderr {
                    command.stderr(stderr);
                }
                finish(command.spawn().unwrap())
            };
            let (reader, writer) = std::io::pipe().unwrap();
            drop(reader);
            let run = start(Some(writer));
            assert_eq!(run.code, Some(0), "{more:?} {}", run.stdout);
            let answer: Value = serde_json::from_str(run.stdout.trim()).unwrap();
            if more == ["--take"] {
                assert_eq!(answer["key"], json!("file:pr/51"));
            } else {
                assert_eq!(answer["candidates"][0]["pr"], json!(51), "{answer}");
                // The same run with a reader has the note.
                let run = start(None);
                let note = "coor digest: note: the commits of #50 could not be read";
                assert!(run.stderr.contains(note), "{}", run.stderr);
            }
        }
    }

    /// Remove `agent_id` from config.toml, so only the token names the agent.
    fn forget_agent_id(home: &Path) {
        let file = home.join("config.toml");
        let text = std::fs::read_to_string(&file).unwrap();
        let kept: String = text
            .lines()
            .filter(|line| !line.starts_with("agent_id"))
            .map(|line| format!("{line}\n"))
            .collect();
        assert_ne!(kept, text);
        std::fs::write(&file, kept).unwrap();
    }

    /// NeoTech/agent-swarm#562: with no configured agent id and no
    /// `--account`, the id of the token excludes the PR of the caller, which
    /// ranks first here. A token with no agent id takes no lease.
    #[test]
    fn take_without_an_agent_id_never_leases_the_pr_of_the_caller() {
        let broker = Broker::start();
        let known = broker.agent_home("uma-agy");
        // The mock broker answers the identity of this token with an empty id.
        let unknown = broker.agent_home("");
        forget_agent_id(&known);
        forget_agent_id(&unknown);
        let pr = |number: u64, label: &str, agent: &str| {
            json!({
                "number": number, "title": "fix: a", "author": {"login": "mkinney"},
                "isDraft": false, "headRefOid": HEAD, "headRefName": format!("issue/{number}-a"),
                "mergeable": "MERGEABLE", "labels": [{"name": label}],
                "createdAt": "2026-12-20T05:00:00Z", "updatedAt": "2026-12-20T06:00:00Z",
                "body": format!("Agent: {agent} · mkinney"), "files": [], "statusCheckRollup": [],
                "closingIssuesReferences": [], "commits": []
            })
        };
        let prs = json!([pr(61, "P1", "uma-agy"), pr(62, "P3", "m3-grok")]);
        let script = fake_gh(&known, &prs, "");
        let run_take = |home: &Path| {
            finish(
                coor_command(home, &["digest", "--help-wanted", "--take"])
                    .env("COOR_GH", &script)
                    .spawn()
                    .unwrap(),
            )
        };

        let refused = run_take(&unknown);
        assert_ne!(refused.code, Some(0), "{}", refused.stdout);
        assert_eq!(refused.stdout, "");
        assert!(
            refused.stderr.contains("does not know the caller"),
            "{}",
            refused.stderr
        );

        let taken = run_take(&known);
        assert_eq!(taken.code, Some(0), "{}", taken.stderr);
        let lease: Value = serde_json::from_str(taken.stdout.trim()).unwrap();
        assert_eq!(lease["key"], json!("file:pr/62"));
        assert_eq!(lease["holder"], json!("uma-agy"));
    }
}
