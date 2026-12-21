//! Tests of the session watch file of NeoTech/agent-swarm#387: the config, the record, the tracker and the monitor reading.
use super::*;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coor-watch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn at(seconds: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
}

#[test]
fn the_stall_limit_comes_from_the_config() {
    let home = scratch("config");
    assert_eq!(stall_minutes(&home).unwrap(), DEFAULT_STALL_MIN, "no file");
    let write = |text: &str| std::fs::write(home.join(settings::CONFIG_FILE), text).unwrap();
    write("worker_url = \"https://x.example\"\n");
    assert_eq!(stall_minutes(&home).unwrap(), 20, "no [watch] table");
    write("[watch]\nstall_minutes = 45\n");
    assert_eq!(stall_minutes(&home).unwrap(), 45);
    write("[watch]\nstall_minutes = 0\n");
    assert_eq!(stall_minutes(&home).unwrap(), 0, "0 turns the rule off");
    for bad in ["1", "4", "1441"] {
        write(&format!("[watch]\nstall_minutes = {bad}\n"));
        assert!(
            matches!(stall_minutes(&home), Err(CoorError::Config(_))),
            "{bad}"
        );
    }
    write("[watch]\nstall_minutes = 5\n");
    assert_eq!(stall_minutes(&home).unwrap(), 5, "the lowest limit");
    write("[watch]\nstall_minutes = 1441\n");
    assert!(matches!(stall_minutes(&home), Err(CoorError::Config(_))));
    write("[watch]\nstall_minutes = -1\n");
    assert!(matches!(stall_minutes(&home), Err(CoorError::Config(_))));
    write("[watch]\nstall = 5\n");
    assert!(matches!(stall_minutes(&home), Err(CoorError::Config(_))));
    // The settings loader accepts the [watch] table: the file stays valid for every command.
    write("[watch]\nstall_minutes = 5\n");
    let env = |_: &str| None;
    let flags = settings::Overrides {
        home: Some(home.to_string_lossy().into_owned()),
        worker_url: Some("https://x.example".into()),
        channel: Some("acme/widgets".into()),
        ..settings::Overrides::default()
    };
    assert!(settings::load(&flags, &env).is_ok());
}

#[test]
fn the_record_keeps_the_path_and_forgets_it() {
    let home = scratch("record");
    let channel = Channel::parse("acme/widgets").unwrap();
    let record = record_path(&home, &channel, "worker-one");
    assert!(load(&record).is_none(), "no record");
    save(&record, "/work/out.log").unwrap();
    assert_eq!(load(&record), Some(PathBuf::from("/work/out.log")));
    forget(&record).unwrap();
    assert!(load(&record).is_none());
    forget(&record).unwrap();
    // A damaged record is no watch.
    std::fs::write(&record, "\n").unwrap();
    assert!(load(&record).is_none());
    std::fs::write(&record, "a\u{7}b").unwrap();
    assert!(load(&record).is_none());
}

#[test]
fn a_watch_path_is_made_absolute_and_checked() {
    let path = absolute("out.log").unwrap();
    assert!(Path::new(&path).is_absolute(), "{path}");
    assert!(path.ends_with("out.log"));
    assert!(matches!(absolute(""), Err(CoorError::Usage(_))));
    assert!(matches!(absolute("a\nb"), Err(CoorError::Usage(_))));
    assert!(matches!(
        absolute(&"x".repeat(5000)),
        Err(CoorError::Usage(_))
    ));
}

#[test]
fn the_tracker_reads_growth_and_no_growth() {
    let path = Path::new("/work/out.log");
    let mut tracker = Tracker::default();
    // First reading: the mtime is the last progress.
    assert_eq!(
        tracker.observe(path, 100, Some(at(1_000)), at(1_300)),
        Duration::from_secs(300)
    );
    // The file does not grow: the age grows with the clock, whatever the mtime says (a touch is no progress).
    assert_eq!(
        tracker.observe(path, 100, Some(at(1_600)), at(1_900)),
        Duration::from_secs(900)
    );
    // The file grows: the progress is its mtime.
    assert_eq!(
        tracker.observe(path, 150, Some(at(2_000)), at(2_200)),
        Duration::from_secs(200)
    );
    // The file grows and has no mtime: the progress is now.
    assert_eq!(tracker.observe(path, 160, None, at(2_500)), Duration::ZERO);
    // A rotation to a smaller file is progress too.
    assert_eq!(
        tracker.observe(path, 10, Some(at(2_900)), at(3_000)),
        Duration::from_secs(100)
    );
}

#[test]
fn the_tracker_ignores_a_future_mtime_and_a_new_path() {
    let path = Path::new("/work/out.log");
    let mut tracker = Tracker::default();
    // An mtime in the future gives age 0, never a negative age.
    assert_eq!(
        tracker.observe(path, 5, Some(at(9_000)), at(1_000)),
        Duration::ZERO
    );
    // A different file starts again: its first reading is its own mtime.
    assert_eq!(
        tracker.observe(Path::new("/work/other.log"), 5, Some(at(100)), at(1_000)),
        Duration::from_secs(900)
    );
}

#[test]
fn the_monitor_reports_an_age_and_never_the_path() {
    let home = scratch("monitor");
    let channel = Channel::parse("acme/widgets").unwrap();
    let record = record_path(&home, &channel, "worker-one");
    let log = home.join("session.log");
    let mut watch = MonitorWatch::default();
    // No record: nothing to report.
    assert!(watch.report(&record, SystemTime::now()).is_none());
    // A record, but the file is missing: nothing to report (the broker keeps the old progress).
    save(&record, log.to_str().unwrap()).unwrap();
    assert!(watch.report(&record, SystemTime::now()).is_none());
    // A directory is not a file.
    save(&record, home.to_str().unwrap()).unwrap();
    assert!(watch.report(&record, SystemTime::now()).is_none());
    // The file exists: the body is `progress` with an age; no path, no size.
    save(&record, log.to_str().unwrap()).unwrap();
    std::fs::write(&log, "building\n").unwrap();
    let body = watch.report(&record, SystemTime::now()).unwrap();
    assert_eq!(body["op"], "progress");
    assert!(body["age_s"].as_u64().unwrap() < 60, "{body}");
    assert_eq!(body.as_object().unwrap().len(), 2, "{body}");
    assert!(!body.to_string().contains("session.log"));
    // Two minutes later the file did not grow: the age is at least two minutes.
    let later = SystemTime::now() + Duration::from_secs(120);
    let body = watch.report(&record, later).unwrap();
    assert!(body["age_s"].as_u64().unwrap() >= 119, "{body}");
    // The file grows: the age falls back.
    std::fs::write(&log, "building\nstill building\n").unwrap();
    let body = watch.report(&record, SystemTime::now()).unwrap();
    assert!(body["age_s"].as_u64().unwrap() <= 1, "{body}");
}

#[test]
fn only_a_missing_record_means_no_session() {
    // Issue #528: a record that cannot be read is not "no session".
    let home = scratch("exists");
    let record = home.join("watch-record.txt");
    assert_eq!(exists(&record), Ok(false), "missing");
    save(&record, "/tmp/session.log").unwrap();
    assert_eq!(exists(&record), Ok(true));
    std::fs::write(&record, "").unwrap();
    assert_eq!(
        exists(&record),
        Ok(true),
        "an empty record is still a record"
    );
    forget(&record).unwrap();
    // A folder at the path: the read fails on each system, and not with NotFound.
    std::fs::create_dir(&record).unwrap();
    assert!(exists(&record).is_err(), "{:?}", exists(&record));
}
