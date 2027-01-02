//! Unit tests of the work check of `coor agent run` (NeoTech/agent-swarm#696): the setting, the last session, the count of the saved sessions and the help-wanted answer.

use super::*;

fn env(set: &[(&str, &str)]) -> AgentEnv {
    let mut env = AgentEnv::default();
    for (key, value) in set {
        env.set(key, value);
    }
    env
}

#[test]
fn the_setting_is_off_the_builtin_check_or_a_command() {
    let of = |value: &str| Check::of(&env(&[(keys::WORK_CHECK, value)]));
    assert_eq!(Check::of(&env(&[])), Check::Off);
    for off in ["", "  ", "off"] {
        assert_eq!(of(off), Check::Off, "{off:?}");
    }
    assert_eq!(of("builtin"), Check::Builtin);
    assert_eq!(
        of("/opt/check --all"),
        Check::Command(vec!["/opt/check".into(), "--all".into()])
    );
}

#[test]
fn the_report_names_the_check_and_a_bad_limit_is_a_problem() {
    let (text, bad) = report(&env(&[]));
    assert!(text.contains("not set") && !bad, "{text}");
    let (text, bad) = report(&env(&[
        (keys::WORK_CHECK, BUILTIN),
        (keys::WORK_CHECK_MAX_H, "12"),
    ]));
    assert!(
        text.contains("built-in") && text.contains("every 12 h") && !bad,
        "{text}"
    );
    for value in ["0", "-1", "two", "1.5"] {
        let (text, bad) = report(&env(&[(keys::WORK_CHECK_MAX_H, value)]));
        assert!(text.contains(value) && bad, "{text}");
    }
}

#[test]
fn the_last_session_gives_its_start_and_result() {
    let table = "19700101T000010Z\tgrok\t-\t0\t5\tRESULT: DONE x\n\
                 19700101T000020Z\tgrok\t-\t0\t5\tRESULT: IDLE no work\n";
    let last = last_session(table).unwrap();
    assert_eq!(
        (last.at, last.result.as_str()),
        (20, "RESULT: IDLE no work")
    );
    // A session with no RESULT line.
    let last = last_session("19700101T000030Z\tgrok\t-\t1\t5\t\n").unwrap();
    assert_eq!((last.at, last.result.as_str()), (30, ""));
    for bad in ["", "no stamp\tx\n"] {
        assert_eq!(last_session(bad), None, "{bad:?}");
    }
}

#[test]
fn the_saved_sessions_are_counted_and_read_again() {
    let path = std::env::temp_dir().join(format!("coor-saved-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut saved = Saved::read(&path);
    assert_eq!(saved, Saved::default());
    saved.add(10);
    saved.add(300);
    saved.write(&path).unwrap();
    assert_eq!(Saved::read(&path), saved);
    assert_eq!(
        saved.text(),
        "no work since 1970-01-01T00:00:10Z: sessions saved 2, in total 2"
    );
    std::fs::write(&path, "not json").unwrap();
    assert_eq!(Saved::read(&path), Saved::default());
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn the_help_wanted_answer_is_checked() {
    assert_eq!(first_candidate(r#"{"candidates": []}"#), Ok(None));
    assert_eq!(
        first_candidate(r#"{"candidates": [{"pr": 9}, {"pr": 2}]}"#),
        Ok(Some(9))
    );
    for bad in ["", "{}", r#"{"candidates": [{}]}"#] {
        assert!(first_candidate(bad).is_err(), "{bad}");
    }
}
