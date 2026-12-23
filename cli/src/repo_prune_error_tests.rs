// Unit tests of `coor repo` (NeoTech/agent-swarm#530) for bad command lines, a bad log, token-shaped branches, bad GitHub answers and rulesets (#548); AGENTS.md permits unwrap, expect and panic in tests.
use super::*;

#[path = "repo_prune_rare_tests.rs"]
mod rare;

#[test]
fn bad_command_lines_are_usage_errors() {
    for bad in [
        &["prune"][..],
        &["--fork", "a/b"],
        &["prune", "restore", "--fork", "a/b"],
        &["prune", "--fork", "a/b", "--fork", "c/d"],
        &["prune", "--fork", "a/b", "--closed-days", "-1"],
        &["prune", "--fork", "a/b", "--protect", ""],
        &["prune", "--fork", "a/b", "--branch", "x"],
        &["restore", "--fork", "a/b", "--closed-days", "3"],
        &["prune", "--fork", "a/b", "--apply=no"],
        &["prune", "--fork", "a/b", "--force"],
    ] {
        assert_eq!(parse(&words(bad)).unwrap_err().exit_code(), 2, "{bad:?}");
    }
    assert_eq!(parse(&[]), Ok(None));
    assert_eq!(parse(&words(&["prune", "--help"])), Ok(None));
}

/// Reviews of PR 544: a delete that goes into a damaged log cannot come back
/// with `restore`. So `prune` refuses the log before the first GitHub call.
#[test]
fn a_log_that_restore_cannot_read_stops_the_prune_before_a_delete() {
    let (hub, home) = (hub(), Home::new("badlog"));
    std::fs::create_dir_all(&home.0).unwrap();
    let log = home.0.join(LOG_FILE);
    for bad in ["{", "{\"at\":", "{\"at\":\n", "{\"branch\":\"x\"}\n"] {
        std::fs::write(&log, bad).unwrap();
        for args in [&["prune", "--apply"][..], &["prune"]] {
            let (code, text) = go(&hub, &home, args);
            let err = code.unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
            assert!(err.to_string().contains("line 1 is not a log entry"));
            assert_eq!(text, "", "no list of the fork");
        }
        assert_eq!(std::fs::read_to_string(&log).unwrap(), bad);
    }
    // Not UTF-8, and a log path that is a folder.
    std::fs::write(&log, [0xff, b'\n']).unwrap();
    let (code, _) = go(&hub, &home, &["prune", "--apply"]);
    assert!(matches!(code, Err(CoorError::Io(_))), "{code:?}");
    let folder = home.0.to_str().unwrap();
    let (code, _) = go(&hub, &home, &["prune", "--apply", "--log", folder]);
    assert!(matches!(code, Err(CoorError::Io(_))), "{code:?}");
    assert!(hub.has("done"));
    assert_eq!(hub.updates(), 0);
}

/// NeoTech/agent-swarm#564: a cut last line does not block the entries before
/// it, also when the cut is inside a character. A bad line inside the log does.
#[test]
fn restore_uses_the_entries_before_a_cut_last_line() {
    let (hub, home) = (hub(), Home::new("cutline"));
    let (code, text) = go(&hub, &home, &["prune", "--apply"]);
    assert_eq!(code, Ok(0), "{text}");
    let log = home.0.join(LOG_FILE);
    let good = std::fs::read(&log).unwrap();
    for cut in [&b"{"[..], b"{\"at\":\"2026", b"{\"branch\":\"\xc3"] {
        std::fs::write(&log, [&good[..], cut].concat()).unwrap();
        let (code, text) = go(&hub, &home, &["restore"]);
        assert_eq!(code, Ok(0), "{text}");
        assert!(text.contains("note: line 2 of the log is cut"), "{text}");
        assert!(text.contains("1 to restore"), "{text}");
        // The same bytes with a line end are not a cut write.
        std::fs::write(&log, [&good[..], cut, b"\n"].concat()).unwrap();
        assert!(go(&hub, &home, &["restore"]).0.is_err());
    }
}

/// Review of PR 544 at b067c390: a last entry that is complete or already
/// wrong is not a cut write, also with no line end. An older tip of the same
/// branch must not come back in its place.
#[test]
fn a_bad_last_entry_with_no_line_end_is_not_a_cut_write() {
    let (hub, home) = (hub(), Home::new("badlast"));
    let (code, text) = go(&hub, &home, &["prune", "--apply"]);
    assert_eq!(code, Ok(0), "{text}");
    let log = home.0.join(LOG_FILE);
    let good = std::fs::read_to_string(&log).unwrap();
    let mut last: serde_json::Value = serde_json::from_str(&good).unwrap();
    last["tip"] = "bad".into();
    let bad_tip = last.to_string();
    last["tip"] = "a".repeat(40).into();
    last["branch"] = "".into();
    let no_branch = last.to_string();
    let updates = hub.updates();
    for bad in [
        bad_tip.as_str(),
        no_branch.as_str(),
        "{\"at\":\"\",\"repo\":\"\",\"branch\":\"x\",\"tip\":\"bad\",\"rea",
        // The tip has no end, but it is already not a commit id.
        "{\"repo\":\"fleet/tool\",\"branch\":\"done\",\"tip\":\"xyz",
        "{\"tip\":\"aa\\",
        "{\"tip\":\"aa\\u00",
        "{\"branch\":\"x\"}",
        "{\"at\":5",
        "{}",
        "bad",
        "{\"at\":\"\"} {",
    ] {
        std::fs::write(&log, format!("{good}{bad}")).unwrap();
        let (code, text) = go(&hub, &home, &["restore", "--apply"]);
        let err = code.expect_err(&text);
        assert_eq!(err.exit_code(), 2, "{bad}");
        assert!(err.to_string().contains("line 2 is not a log entry"));
        assert_eq!(hub.updates(), updates, "nothing comes back: {bad}");
    }
    // A byte that is never part of a character is not a cut one.
    std::fs::write(&log, [good.as_bytes(), b"{\"at\":\"\xff"].concat()).unwrap();
    assert!(go(&hub, &home, &["restore", "--apply"]).0.is_err());
    assert_eq!(hub.updates(), updates);
}

/// Each place where a write of `append` can stop is a cut line.
#[test]
fn a_write_that_stops_at_any_byte_keeps_the_entries_before_it() {
    let home = Home::new("anycut");
    std::fs::create_dir_all(&home.0).unwrap();
    let log = home.0.join(LOG_FILE);
    let entry = |branch: &str| crate::repo_prune_log::Entry {
        at: "2026-12-21T00:00:00Z".into(),
        repo: FORK.into(),
        branch: branch.into(),
        tip: "a".repeat(40),
        reason: "the head of \"PR\" \u{1}".into(),
    };
    crate::repo_prune_log::append(&log, &entry("one")).unwrap();
    let start = std::fs::read(&log).unwrap().len();
    crate::repo_prune_log::append(&log, &entry("tw\u{f6}")).unwrap();
    let full = std::fs::read(&log).unwrap();
    // The last byte is the line end: without it the entry is complete.
    for end in start + 1..full.len() - 1 {
        std::fs::write(&log, &full[..end]).unwrap();
        let read = crate::repo_prune_log::newest(&log, FORK).unwrap();
        assert_eq!(read.cut_line, Some(2), "cut at {end}");
        assert_eq!(read.branches.len(), 1, "cut at {end}");
    }
    std::fs::write(&log, &full[..full.len() - 1]).unwrap();
    let read = crate::repo_prune_log::newest(&log, FORK).unwrap();
    assert_eq!((read.cut_line, read.branches.len()), (None, 2));
}

#[test]
fn a_bad_log_or_a_bad_answer_is_a_clean_error() {
    let (hub, home) = (hub(), Home::new("bad"));
    let (code, _) = go(&hub, &home, &["restore"]);
    assert!(matches!(code, Err(CoorError::Io(_))));
    std::fs::create_dir_all(&home.0).unwrap();
    std::fs::write(home.0.join(LOG_FILE), "{\"branch\":\"x\"}\n").unwrap();
    let (code, _) = go(&hub, &home, &["restore"]);
    assert!(code.unwrap_err().to_string().contains("line 1"));
    for answer in ["", "[]", "{}", "{\"data\":{\"repository\":null}}"] {
        let gh = |args: &[String]| Ok(if args[0] == "pr" { "[]" } else { answer }.to_string());
        assert!(read_fork(FORK, &gh).is_err(), "{answer}");
        assert!(read_branch(FORK, "x", &gh).is_err(), "{answer}");
    }
}

/// Codex review of PR 544: a second run can damage the log after the first
/// check. The entry must not go after a line that `restore` refuses.
#[test]
fn a_log_that_another_run_damages_stops_the_prune_before_the_delete() {
    let (hub, home) = (hub(), Home::new("tworuns"));
    std::fs::create_dir_all(&home.0).unwrap();
    let log = home.0.join(LOG_FILE);
    let old = json!({"at": "2026-11-01T00:00:00Z", "repo": FORK, "branch": "old",
        "tip": sha('e'), "reason": "the head of merged PR #8"});
    let damaged = format!("{old}\n{{\"at\":\"2026");
    std::fs::write(&log, format!("{old}\n")).unwrap();
    let gh = |args: &[String]| {
        // The second read of the branch: the other run stops in a write.
        if args.iter().any(|a| a.contains("qualifiedName")) {
            std::fs::write(&log, &damaged).unwrap();
        }
        hub.call(args)
    };
    let mut out = Vec::new();
    let args = words(&["prune", "--apply", "--fork", FORK, "--home"]);
    let args = [args, words(&[home.0.to_str().unwrap()])].concat();
    let err = run_with(&args, &|_| None, &mut out, &gh, NOW).unwrap_err();
    assert!(err.to_string().contains("line 2 is not a log entry"));
    assert!(matches!(err, CoorError::Io(_)), "{err:?}");
    assert_eq!(hub.updates(), 0, "no branch goes");
    assert_eq!(std::fs::read_to_string(&log).unwrap(), damaged);
    let (code, text) = go(&hub, &home, &["restore"]);
    assert_eq!(code, Ok(0), "{text}");
    assert!(text.contains("1 to restore"), "{text}");
}

/// Codex review of PR 570: a token that is a branch name must not go into the
/// output or the log. The log cannot bring such a branch back, so it stays.
#[test]
fn a_token_shaped_branch_stays_and_is_not_printed_or_logged() {
    let token = format!("ghp_{}", "x".repeat(36));
    let hub = hub().with(&token, 'a', vec![pr(7, "MERGED", &token, 'a')]);
    let home = Home::new("tokenprune");
    for args in [&["prune"][..], &["prune", "--apply"]] {
        let (code, text) = go(&hub, &home, args);
        assert_eq!(code, Ok(0), "{text}");
        assert!(!text.contains(&token), "{text}");
        assert!(text.contains("keep     <redacted> aaaaaaaaaaaa"), "{text}");
    }
    assert!(hub.has(&token));
    let log = home.0.join(LOG_FILE);
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("\"done\"") && !text.contains(&token));
    // A log of an older version can have the name. `restore` works with it
    // and does not print it, also not from an error text of GitHub.
    let old = json!({"at": "2026-11-01T00:00:00Z", "repo": FORK, "branch": token,
        "tip": sha('e'), "reason": "the head of merged PR #8"});
    std::fs::write(&log, format!("{old}\n")).unwrap();
    hub.refs.lock().unwrap().remove(&token);
    let mut out = Vec::new();
    let args = words(&["restore", "--fork", FORK, "--home"]);
    let args = [args, words(&[home.0.to_str().unwrap()])].concat();
    let gh = |_: &[String]| Err(CoorError::Transport(format!("gh: no ref {token}")));
    assert_eq!(run_with(&args, &|_| None, &mut out, &gh, NOW), Ok(1));
    let failed = String::from_utf8(out).unwrap();
    let (code, text) = go(&hub, &home, &["restore", "--apply"]);
    assert_eq!(code, Ok(0), "{text}");
    assert!(hub.has(&token));
    assert!(
        !format!("{failed}{text}").contains(&token),
        "{failed}{text}"
    );
}

/// NeoTech/agent-swarm#548: a merged branch that an active ruleset covers
/// stays, also when the ruleset comes between the list and the delete.
#[test]
fn a_branch_in_an_active_ruleset_stays() {
    let (hub, home) = (hub(), Home::new("ruleset"));
    hub.rulesets.lock().unwrap().push("done".into());
    for args in [&["prune"][..], &["prune", "--apply"]] {
        let (code, text) = go(&hub, &home, args);
        assert_eq!(code, Ok(0), "{text}");
        let line = "keep     done aaaaaaaaaaaa in an active ruleset on GitHub";
        assert!(text.contains(line), "{text}");
    }
    hub.rulesets.lock().unwrap().clear();
    let gh = |args: &[String]| {
        if let Some(query) = args.iter().find(|a| a.starts_with("query=query")) {
            assert!(query.contains("rules(first: 1) { totalCount }"), "{query}");
            if query.contains("qualifiedName") {
                hub.rulesets.lock().unwrap().push("done".into());
            }
        }
        hub.call(args)
    };
    let mut out = Vec::new();
    let args = words(&["prune", "--apply", "--fork", FORK, "--home"]);
    let args = [args, words(&[home.0.to_str().unwrap()])].concat();
    let code = run_with(&args, &|_| None, &mut out, &gh, NOW);
    let text = String::from_utf8(out).unwrap();
    assert_eq!(code, Ok(0), "{text}");
    let line = "skipped  done aaaaaaaaaaaa in an active ruleset on GitHub";
    assert!(text.contains(line), "{text}");
    assert!(hub.has("done"));
    assert_eq!(hub.updates(), 0);
}

/// Without the ruleset count the command cannot know if a branch is covered.
#[test]
fn an_answer_without_the_ruleset_count_is_an_error() {
    let hub = hub();
    let gh = |args: &[String]| {
        let answer = hub.call(args)?;
        Ok(answer.replace("\"rules\"", "\"other\""))
    };
    for err in [
        read_fork(FORK, &gh).unwrap_err(),
        read_branch(FORK, "done", &gh).unwrap_err(),
    ] {
        assert!(err.to_string().contains("no ruleset count"), "{err}");
    }
}
