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
                "body": "Agent: q1 · qsmits", "files": [], "statusCheckRollup": [],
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
}
