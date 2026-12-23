// Unit tests of `coor repo` for the rare cases of NeoTech/agent-swarm#578: a last line that no write can leave, an all-zero commit id, the close time of two PRs, and two prunes at the same time; AGENTS.md permits unwrap, expect and panic in tests.
use std::sync::mpsc;
use std::time::Duration;

use super::super::*;

/// A log with one good entry of `done` and this last line.
fn log_with(home: &Home, last: &[u8]) {
    std::fs::create_dir_all(&home.0).unwrap();
    let good = json!({"at": "2026-11-01T00:00:00Z", "repo": FORK, "branch": "done",
        "tip": sha('a'), "reason": "the head of merged PR #1"});
    let text = [format!("{good}\n").as_bytes(), last].concat();
    std::fs::write(home.0.join(LOG_FILE), text).unwrap();
}

/// `restore --apply` refuses the log at line 2 and restores nothing.
fn refused(hub: &Hub, home: &Home, what: &str) {
    let (code, text) = go(hub, home, &["restore", "--apply"]);
    let err = code.expect_err(&text);
    assert_eq!(err.exit_code(), 2, "{what}");
    let line = "line 2 is not a log entry";
    assert!(err.to_string().contains(line), "{what}: {err}");
    assert!(!hub.has("done"), "{what}");
    assert_eq!(hub.updates(), 0, "{what}");
}

#[test]
fn a_last_line_whose_value_cannot_start_a_text_is_refused() {
    let (hub, home) = (Hub::default(), Home::new("literal"));
    for value in ["n", "nul", "t", "tru", "f", "-", "[", "{", "[\"a"] {
        for name in ["at", "branch", "tip", "reason"] {
            let last = format!("{{\"repo\":\"{FORK}\",\"{name}\":{value}");
            log_with(&home, last.as_bytes());
            refused(&hub, &home, &last);
        }
    }
}

#[test]
fn a_cut_character_in_the_tip_is_refused_and_in_a_name_it_is_a_cut_write() {
    let (hub, home) = (Hub::default(), Home::new("cutbyte"));
    log_with(&home, b"{\"branch\":\"done\",\"tip\":\"bb\xc3");
    let (code, text) = go(&hub, &home, &["restore", "--apply"]);
    // The log is then a file that is not UTF-8.
    assert!(matches!(code, Err(CoorError::Io(_))), "{code:?} {text}");
    assert_eq!(hub.updates(), 0);
    log_with(&home, b"{\"branch\":\"d\xc3");
    let (code, text) = go(&hub, &home, &["restore"]);
    assert_eq!(code, Ok(0), "{text}");
    assert!(text.contains("note: line 2 of the log is cut"), "{text}");
}

#[test]
fn an_all_zero_commit_id_is_refused() {
    let (hub, home) = (Hub::default(), Home::new("zeros"));
    for (len, end) in [(40, "\n"), (64, "\n"), (40, ""), (64, "")] {
        let last = json!({"at": "2026-11-02T00:00:00Z", "repo": FORK, "branch": "done",
            "tip": "0".repeat(len), "reason": "x"});
        log_with(&home, format!("{last}{end}").as_bytes());
        refused(&hub, &home, &format!("{len} zeros"));
    }
    let cut = format!("{{\"branch\":\"done\",\"tip\":\"{}", "0".repeat(64));
    log_with(&home, cut.as_bytes());
    refused(&hub, &home, "64 zeros with no end");
}

/// PR 11 was opened after PR 10 and closed before it. GitHub lists it first.
#[test]
fn closed_days_reads_the_pr_that_closed_last() {
    let mut early = pr(11, "CLOSED", "feat", 'a');
    let mut late = pr(10, "CLOSED", "feat", 'a');
    early["closedAt"] = crate::merge_audit::format_time(NOW - 40 * 86_400).into();
    late["closedAt"] = crate::merge_audit::format_time(NOW - 3_600).into();
    let (hub, home) = (
        Hub::default().with("feat", 'a', vec![early, late]),
        Home::new("closeorder"),
    );
    let (code, text) = go(&hub, &home, &["prune", "--apply", "--closed-days", "30"]);
    assert_eq!(code, Ok(0), "{text}");
    let line = "keep     feat aaaaaaaaaaaa PR #10 closed without a merge, not more than 30 days";
    assert!(text.contains(line), "{text}");
    assert!(hub.has("feat"));
}

/// The first run reads the tip `a`. Then the branch moves to `b`, the head of
/// a second merged PR, and a second run starts to delete it. The entry of the
/// real delete (`b`) must be the newest one.
#[test]
fn two_prunes_with_one_log_do_not_log_an_old_tip_last() {
    let home = Home::new("twoprunes");
    two_prunes(&home, &home.0.join(LOG_FILE));
}

/// Review of PR 610: the second run gives the same log by a different path.
#[cfg(unix)]
#[test]
fn two_prunes_with_two_paths_to_one_log_do_not_log_an_old_tip_last() {
    let home = Home::new("twopaths");
    std::fs::create_dir_all(&home.0).unwrap();
    let log = home.0.join(LOG_FILE);
    // The log does not exist when the first run starts.
    let link = home.0.join("symlink.jsonl");
    std::os::unix::fs::symlink(&log, &link).unwrap();
    two_prunes(&home, &link);
    std::fs::write(&log, "").unwrap();
    let hard = home.0.join("hardlink.jsonl");
    std::fs::hard_link(&log, &hard).unwrap();
    two_prunes(&home, &hard);
}

/// The first run uses the log of `home`, the second run uses `second_log`.
fn two_prunes(home: &Home, second_log: &std::path::Path) {
    let prs = vec![pr(2, "MERGED", "done", 'b'), pr(1, "MERGED", "done", 'a')];
    let hub = Hub::default().with("done", 'a', prs);
    let second_log = second_log.to_str().unwrap();
    let (start, started) = mpsc::channel();
    let (finish, finished) = mpsc::channel();
    let finished = Mutex::new(finished);
    std::thread::scope(|scope| {
        let hub = &hub;
        let second = scope.spawn(move || {
            started.recv().unwrap();
            let done = go(hub, home, &["prune", "--apply", "--log", second_log]);
            // The first run can be gone: then nobody waits for this.
            let _ = finish.send(());
            done
        });
        let gh = |args: &[String]| {
            let answer = hub.call(args);
            if args.iter().any(|a| a.contains("qualifiedName")) {
                hub.refs.lock().unwrap().insert("done".into(), sha('b'));
                start.send(()).unwrap();
                // Without the lock the second run ends in this time.
                let wait = Duration::from_secs(1);
                let _ = finished.lock().unwrap().recv_timeout(wait);
            }
            answer
        };
        let args = words(&["prune", "--apply", "--fork", FORK, "--home"]);
        let args = [args, words(&[home.0.to_str().unwrap()])].concat();
        let mut out = Vec::new();
        let code = run_with(&args, &|_| None, &mut out, &gh, NOW);
        let text = String::from_utf8(out).unwrap();
        assert_eq!(code, Ok(1), "GitHub refuses the old tip: {text}");
        let (code, text) = second.join().unwrap();
        assert_eq!(code, Ok(0), "{text}");
        assert!(text.contains("deleted  done bbbbbbbbbbbb"), "{text}");
    });
    let (code, text) = go(&hub, home, &["restore", "--apply"]);
    assert_eq!(code, Ok(0), "{text}");
    assert_eq!(hub.refs.lock().unwrap()["done"], sha('b'), "{text}");
}
