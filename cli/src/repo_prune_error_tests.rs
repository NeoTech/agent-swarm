// Unit tests of `coor repo` (NeoTech/agent-swarm#530) for bad command lines, a bad log, bad GitHub answers and rulesets (#548); AGENTS.md permits unwrap, expect and panic in tests.
use super::*;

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
