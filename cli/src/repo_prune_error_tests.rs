// Unit tests of `coor repo` (NeoTech/agent-swarm#530) for bad command lines, a bad log and bad GitHub answers; AGENTS.md permits unwrap, expect and panic in tests.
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
