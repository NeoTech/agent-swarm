//! Tests of the free builds of NeoTech/agent-swarm#679: the text of `buildq --status`, the command of the user, and the setting.

use super::*;

/// The output of `buildq --status` in the README of NeoTech/buildq, with other numbers.
fn status(notes: &str, free: &str, runs: u64, waits: u64) -> String {
    let mut text = format!(
        "{notes}threads  9 of 16 in use, at most 6 for one build while others run or wait\n\
         memory   {free} available, a new build needs 3.1 GiB\n\
         pressure disk 1.2%, memory 0.0%; brake off (on at 20%, off below 5%)\n\
         running  {runs} of at most 4\n"
    );
    for pid in 0..runs {
        text += &format!("  pid {pid:<8} 0:02:10  threads 5  cargo test\n");
    }
    text += &format!("waiting  {waits}\n");
    for pid in 0..waits {
        text += &format!("  pid {pid:<8} 0:00:12  first  cargo check\n");
    }
    text
}

#[test]
fn buildq_gives_its_free_places() {
    for (text, free) in [
        (status("", "21.4 GiB", 0, 0), 4),
        (status("", "21.4 GiB", 3, 0), 1),
        // The limit went down while the builds ran.
        (status("", "21.4 GiB", 6, 0), 0),
        // A new build waits behind the first one.
        (status("", "21.4 GiB", 2, 1), 0),
        (status("", "2.9 GiB", 1, 0), 0),
        (status("", "unknown", 1, 0), 3),
        (
            status("PAUSED   no new build starts\n", "21.4 GiB", 1, 0),
            0,
        ),
        (
            status(
                "MISTAKE  in the config file: x; running builds keep their old values\n",
                "21.4 GiB",
                1,
                0,
            ),
            0,
        ),
        (status("note     an unknown name\n", "21.4 GiB", 1, 0), 3),
    ] {
        assert_eq!(parse_buildq(&text), Some(free), "{text}");
    }
}

#[test]
fn a_command_of_a_build_is_not_read_as_a_line_of_buildq() {
    let text = status("", "21.4 GiB", 1, 0).replace("cargo test", "running  9 of at most 9");
    assert_eq!(parse_buildq(&text), Some(3));
}

#[test]
fn an_unknown_text_of_buildq_is_no_number() {
    for text in [
        "",
        "running  2 of at most 4\n",
        "waiting  0\n",
        "running  two of at most 4\nwaiting  0\n",
        "running  2 of at most 4\nwaiting  none\n",
    ] {
        assert_eq!(parse_buildq(text), None, "{text}");
    }
}

#[test]
fn a_command_prints_one_whole_number() {
    for (text, number) in [
        ("3\n", Some(3)),
        (" 0 ", Some(0)),
        ("1000000", Some(MAX_FREE)),
        ("1000001", None),
        ("-1", None),
        ("2.5", None),
        ("3 free", None),
        ("", None),
    ] {
        assert_eq!(parse_number(text), number, "{text}");
    }
}

#[test]
fn a_command_that_cannot_run_is_an_error_with_its_name() {
    let missing = FreeBuilds::Command(vec!["coor-no-such-program-679".into()]);
    let err = missing.read().unwrap_err();
    assert!(
        err.starts_with("cannot run coor-no-such-program-679: "),
        "{err}"
    );
}

#[cfg(unix)]
#[test]
fn a_command_runs_with_its_words_and_a_time_limit() {
    let sh = |script: &str| FreeBuilds::Command(vec!["sh".into(), "-c".into(), script.into()]);
    assert_eq!(sh("echo 2").read(), Ok(2));
    let err = sh("echo 2; exit 3").read().unwrap_err();
    assert!(err.starts_with("sh failed: "), "{err}");
    let err = sh("echo many").read().unwrap_err();
    assert!(err.contains("did not print one whole number"), "{err}");
    let err = sh("sleep 30")
        .read_within(Duration::from_millis(100))
        .unwrap_err();
    assert!(err.contains("did not end within"), "{err}");
}

#[test]
fn the_setting_is_buildq_or_a_command() {
    let home = std::env::temp_dir().join(format!("coor-host-free-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let load = |text: &str| {
        std::fs::write(home.join("config.toml"), format!("[host]\n{text}")).unwrap();
        crate::host::load_config(&home)
    };
    assert_eq!(load("").unwrap().free_builds, None);
    assert_eq!(
        load("free_builds = \"buildq\"\n").unwrap().free_builds,
        Some(FreeBuilds::Queue(BUILDQ.into()))
    );
    assert_eq!(
        load("free_builds = [\"my-queue\", \"--free\"]\n")
            .unwrap()
            .free_builds,
        Some(FreeBuilds::Command(vec![
            "my-queue".into(),
            "--free".into()
        ]))
    );
    for bad in ["\"my-queue --free\"", "[]", "[\"\"]", "[1]", "3", "true"] {
        assert!(load(&format!("free_builds = {bad}\n")).is_err(), "{bad}");
    }
    let _ = std::fs::remove_dir_all(&home);
}
