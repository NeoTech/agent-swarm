//! Tests of the hand-off folder of the channel delivery (handoff.rs, NeoTech/agent-swarm#480): the event of a record, the positions, the cursor, the marks and the private modes; JSON Lines from jsonlines.org.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;

pub(crate) fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coor-480-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// A hand-off whose file refuses each write.
pub(crate) fn read_only(dir: &Path) -> Writer {
    let mut writer = Writer::create(dir).unwrap();
    writer.file = std::fs::File::open(dir.join(EVENTS)).unwrap();
    writer
}

fn direct(sent: i64, late: Option<&str>) -> Record {
    Record {
        kind: Kind::Direct,
        content: "stop work on #612".into(),
        from_agent: Some("boss".into()),
        seq: Some(7),
        ts: Some("2026-12-17T20:00:00Z".into()),
        sent: Some(sent),
        late: late.map(str::to_string),
    }
}

#[test]
fn a_fresh_direct_record_gives_its_body_and_the_envelope_meta() {
    let event = direct(1000, Some("NUDGE")).event(1000 + 60).unwrap();
    assert_eq!(event.content, "stop work on #612");
    assert_eq!(
        event.meta,
        [
            ("kind", "direct".to_string()),
            ("from_agent", "boss".to_string()),
            ("seq", "7".to_string()),
            ("ts", "2026-12-17T20:00:00Z".to_string()),
        ]
    );
    // Each meta key is letters, digits and `_` only (the channels reference).
    for (key, _) in &event.meta {
        assert!(key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    }
    assert!(!event.is_nudge());
}

#[test]
fn a_direct_record_older_than_15_minutes_is_a_nudge_with_no_text() {
    let event = direct(1000, Some("NUDGE read the log"))
        .event(1000 + 901)
        .unwrap();
    assert_eq!(event.content, "NUDGE read the log");
    assert_eq!(event.meta[0], ("kind", "nudge".to_string()));
    assert!(event.is_nudge());
    // Nudges off: nothing.
    assert_eq!(direct(1000, None).event(1000 + 901), None);
    // A direct record with no time fails closed: it is old.
    let no_time = Record {
        sent: None,
        ..direct(1000, None)
    };
    assert_eq!(no_time.event(1000), None);
}

#[test]
fn the_values_are_cleaned_again_and_empty_values_are_left_out() {
    let record = Record {
        kind: Kind::Direct,
        content: "a\u{1b}[2J\nb\u{200b}c".into(),
        from_agent: Some(String::new()),
        seq: None,
        ts: Some("\n".into()),
        sent: Some(5),
        late: None,
    };
    let event = record.event(5).unwrap();
    assert_eq!(event.content, "a [2J b c");
    assert_eq!(event.meta, [("kind", "direct".to_string())]);
    let empty = Record {
        content: " \t".into(),
        ..record
    };
    assert_eq!(empty.event(5), None);
}

#[test]
fn a_record_with_an_unknown_key_or_kind_is_refused() {
    let good = r#"{"kind":"notice","content":"x"}"#;
    assert!(serde_json::from_str::<Record>(good).is_ok());
    for bad in [
        r#"{"kind":"notice","content":"x","source":"evil"}"#,
        r#"{"kind":"order","content":"x"}"#,
        r#"{"content":"x"}"#,
        r#"[1]"#,
    ] {
        assert!(serde_json::from_str::<Record>(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_writer_gives_the_position_after_each_event_and_read_gives_full_lines() {
    let dir = temp("writer");
    let mut writer = Writer::create(&dir).unwrap();
    let one = writer.append(&direct(1, None)).unwrap();
    let two = writer.append(&direct(2, None)).unwrap();
    let lines = read(&dir, 0).unwrap();
    assert_eq!(lines.iter().map(|l| l.end).collect::<Vec<_>>(), [one, two]);
    assert_eq!(read(&dir, one).unwrap().len(), 1);
    assert!(read(&dir, two).unwrap().is_empty());
    // A part of a line waits for its line end.
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(dir.join(EVENTS))
        .unwrap();
    file.write_all(b"{\"kind\":").unwrap();
    assert!(read(&dir, two).unwrap().is_empty());
    // A new session with the same id starts with an empty folder.
    std::fs::write(dir.join(CURSOR), "99").unwrap();
    let writer = Writer::create(&dir).unwrap();
    assert_eq!(cursor(writer.dir()), 0);
    assert!(read(&dir, 0).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
    // No folder: no lines and closed.
    assert!(read(&dir, 0).unwrap().is_empty());
    assert!(closed(&dir));
}

#[test]
fn a_line_longer_than_the_limit_is_skipped() {
    let dir = temp("long");
    let _writer = Writer::create(&dir).unwrap();
    let long = format!("{}\n{{}}\n", "x".repeat(MAX_RECORD + 1));
    std::fs::write(dir.join(EVENTS), &long).unwrap();
    let lines = read(&dir, 0).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].bytes, None);
    assert_eq!(lines[1].bytes.as_deref(), Some(&b"{}"[..]));
    assert_eq!(lines[1].end, long.len() as u64);
}

#[test]
fn the_cursor_and_the_marks() {
    let dir = temp("marks");
    let _writer = Writer::create(&dir).unwrap();
    assert_eq!(cursor(&dir), 0);
    set_cursor(&dir, 42).unwrap();
    set_cursor(&dir, 4242).unwrap();
    assert_eq!(cursor(&dir), 4242);
    std::fs::write(dir.join(CURSOR), "bad").unwrap();
    assert_eq!(cursor(&dir), 0);
    assert!(!ready(&dir, 100));
    mark_ready(&dir, 100).unwrap();
    assert!(ready(&dir, 100 + STALE_S));
    assert!(!ready(&dir, 101 + STALE_S), "a stale mark is no server");
    unmark_ready(&dir);
    assert!(!ready(&dir, 100));
    assert!(!closed(&dir));
    close(&dir).unwrap();
    assert!(closed(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

// On every platform: Windows refused the truncation of the append handle
// that write_file had (os error 5).
#[test]
fn write_file_replaces_the_text_and_leaves_no_temporary_file() {
    let dir = temp("write-file");
    let writer = Writer::create(&dir).unwrap();
    let path = writer.write_file(MCP_CONFIG, "{\"first\": 1}").unwrap();
    assert_eq!(path, dir.join(MCP_CONFIG));
    writer.write_file(MCP_CONFIG, "{}").unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let tmp = dir.join(format!("{MCP_CONFIG}.tmp")).exists();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(text, "{}");
    assert!(!tmp);
}

#[cfg(unix)]
#[test]
fn the_folder_and_its_files_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let dir = temp("private");
    let writer = Writer::create(&dir).unwrap();
    let config = writer.write_file(MCP_CONFIG, "{}").unwrap();
    set_cursor(&dir, 1).unwrap();
    mark_ready(&dir, 1).unwrap();
    close(&dir).unwrap();
    let modes = [
        mode(&dir),
        mode(&dir.join(EVENTS)),
        mode(&config),
        mode(&dir.join(CURSOR)),
        mode(&dir.join(READY)),
        mode(&dir.join(CLOSED)),
    ];
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(modes, [0o700, 0o600, 0o600, 0o600, 0o600, 0o600]);
}

#[test]
fn a_session_id_is_digits_then_a_random_part() {
    // The form of a coor wrap before #513 stays valid.
    assert!(session_ok("1234"));
    assert!(session_ok("1234-0123456789abcdef"));
    for bad in [
        "",
        "12a",
        "../x",
        "-1",
        &"1".repeat(21),
        "-0123456789abcdef",
        "1234-",
        "1234-0123456789abcde",
        "1234-0123456789abcdef0",
        "1234-0123456789ABCDEF",
        "1234-0123456789abcdeg",
        "1234-01234567-9abcdef",
        "1234-../456789abcdef",
    ] {
        assert!(!session_ok(bad), "{bad}");
    }
}

#[test]
fn each_new_session_of_one_process_is_valid_and_different() {
    let pid = std::process::id().to_string();
    let a = new_session().unwrap();
    let b = new_session().unwrap();
    assert!(session_ok(&a), "{a}");
    assert!(session_ok(&b), "{b}");
    assert_eq!(a.split_once('-').unwrap().0, pid);
    assert_eq!(b.split_once('-').unwrap().0, pid);
    assert_ne!(a, b, "the same process id gives a different session");
}
