//! `coor queue merge audit` end to end (#187): a fake GitHub CLI and the local mock broker, no network and no real account.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use super::common::run::{coor_command, finish};
    use super::common::Broker;
    use coor::merge_audit::format_time;
    use serde_json::{json, Value};
    use std::path::{Path, PathBuf};

    const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

    fn now() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
    }

    fn fake_gh(home: &Path, prs: &Value) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let list = home.join("gh-prs.json");
        std::fs::write(&list, prs.to_string()).unwrap();
        let calls = home.join("gh-calls.txt");
        let body = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\ncase \"$1 $2\" in\n'pr list') cat '{}';;\n*) exit 9;;\nesac\n",
            calls.display(),
            list.display()
        );
        let script = home.join("fake-gh");
        std::fs::write(&script, body).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        script
    }

    fn event(broker: &Broker, name: &str, pr: u64, at: i64) {
        broker.push_raw(json!({
            "v": 1, "ts": format_time(at), "channel": "NeoTech/Camcraft", "from": "broker", "to": "all",
            "kind": "event", "event": name,
            "body": json!({"kind": "merge", "pr": pr, "head": HEAD, "base": "main", "actor": "w1"}).to_string()
        }));
    }

    fn merged(pr: u64, at: i64, by: &str) -> Value {
        json!({"number": pr, "headRefOid": HEAD, "baseRefName": "main", "mergedAt": format_time(at), "mergedBy": {"login": by}})
    }

    #[test]
    fn merges_without_a_merge_lease_are_reported_and_posted_one_time() {
        let broker = Broker::start();
        let home = broker.home("audit-agent");
        let t = now() - 3600;
        broker.push("w1", "all", "an old message");
        event(&broker, "queue_taken", 11, t - 120);
        event(&broker, "queue_released", 11, t + 10);
        event(&broker, "queue_enqueued", 12, t - 60);
        let script = fake_gh(
            &home,
            &json!([
                merged(11, t, "w1"),
                merged(12, t, "sam"),
                merged(13, t + 5, "kim")
            ]),
        );
        let audit = |extra: &[&str]| {
            let mut args = vec!["queue", "merge", "audit", "--since", "2h"];
            args.extend(extra);
            finish(
                coor_command(&home, &args)
                    .env("COOR_GH", &script)
                    .spawn()
                    .unwrap(),
            )
        };
        let first = audit(&["--post"]);
        assert_eq!(first.code, Some(0), "{}", first.stderr);
        let lines: Vec<&str> = first.stdout.lines().collect();
        assert_eq!(lines.len(), 4, "{}", first.stdout);
        assert!(
            lines[0].starts_with("outside the queue: NeoTech/Camcraft#12 merged into main by sam")
        );
        assert!(lines[0].ends_with("enqueued, but no merge lease was taken"));
        assert!(
            lines[1].starts_with("outside the queue: NeoTech/Camcraft#13 merged into main by kim")
        );
        assert!(lines[1].ends_with("no merge queue entry"));
        assert!(lines[2].contains(": 3 merges, 2 outside the queue, 0 not covered"));
        assert_eq!(lines[3], "posted 2 channel messages");
        assert!(!first.stdout.contains(broker.token()) && !first.stderr.contains(broker.token()));

        let calls = std::fs::read_to_string(home.join("gh-calls.txt")).unwrap();
        assert!(calls.starts_with(
            "pr list --repo NeoTech/Camcraft --state merged --base main --search merged:>="
        ));

        // A repeat run sends the same retry keys: the broker stores no second message.
        let second = audit(&["--post"]);
        assert_eq!(second.code, Some(0), "{}", second.stderr);
        let posts = broker.state.posts.lock().unwrap().clone();
        assert_eq!(posts.len(), 4);
        assert_eq!(posts[0]["nonce"], posts[2]["nonce"]);
        assert_eq!(posts[1]["nonce"], posts[3]["nonce"]);
        assert!(posts[0]["body"]
            .as_str()
            .unwrap()
            .starts_with("merge audit, report only: outside the queue:"));
        let stored = broker.state.log.lock().unwrap().len();
        assert_eq!(stored, 6, "2 findings stored one time each");

        // Without --post nothing is sent.
        let plain = audit(&["--repo", "NeoTech/Camcraft"]);
        assert_eq!(plain.code, Some(0), "{}", plain.stderr);
        assert_eq!(broker.state.posts.lock().unwrap().len(), 4);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_failing_github_cli_is_a_clean_error() {
        let broker = Broker::start();
        let home = broker.home("audit-agent");
        let script = home.join("fake-gh");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(
                &script,
                "#!/bin/sh\necho 'HTTP 502: bad gateway' >&2\nexit 1\n",
            )
            .unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let run = finish(
            coor_command(&home, &["queue", "merge", "audit"])
                .env("COOR_GH", &script)
                .spawn()
                .unwrap(),
        );
        assert_eq!(run.code, Some(1), "{}", run.stderr);
        assert!(run.stderr.contains("HTTP 502"), "{}", run.stderr);
        assert!(run.stdout.is_empty());
        std::fs::remove_dir_all(home).unwrap();
    }
}

#[test]
fn audit_help_needs_no_settings() {
    let home = std::env::temp_dir().join(format!("coor-audit-help-{}", std::process::id()));
    let run = common::run::coor(&home, &["queue", "merge", "audit", "--help"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stdout.contains("outside the queue"));
}
