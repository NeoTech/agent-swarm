//! Tests of the stalled job rule of NeoTech/agent-swarm#420 on the host: the words, the record, the log progress and the table.
use super::*;
use std::time::Duration;

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coor-jobstall-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn at(seconds: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
}

fn parsed(text: &str) -> Action {
    parse(&words(text)).unwrap().unwrap().0
}

#[test]
fn start_takes_a_log_a_limit_or_both() {
    assert_eq!(
        parsed("start --name gate-1 --limit 60"),
        Action::Start {
            name: "gate-1".into(),
            log: None,
            stall_min: None,
            limit_min: Some(60)
        }
    );
    let Action::Start {
        log,
        stall_min,
        limit_min,
        ..
    } = parsed("start --name b --log out.log")
    else {
        panic!("not a start");
    };
    assert!(Path::new(log.as_deref().unwrap()).is_absolute());
    assert_eq!(
        stall_min,
        Some(DEFAULT_STALL_MIN),
        "a log gets the default stall limit"
    );
    assert_eq!(limit_min, None);
    let Action::Start {
        stall_min,
        limit_min,
        ..
    } = parsed("start --name b --log out.log --stall-after 5 --limit 1")
    else {
        panic!("not a start");
    };
    assert_eq!((stall_min, limit_min), (Some(5), Some(1)));
    assert_eq!(
        parsed("end gate-1"),
        Action::End {
            name: "gate-1".into()
        }
    );
    assert_eq!(parsed("list"), Action::List);
    assert!(parse(&words("start --help")).unwrap().is_none());
}

#[test]
fn start_refuses_a_bad_request() {
    for bad in [
        "start",
        "start --name b",
        "start --name b --stall-after 20",
        "start --name b --log out.log --stall-after 4",
        "start --name b --log out.log --stall-after 1441",
        "start --name b --limit 0",
        "start --name b --limit 10081",
        "start --name b --limit x",
        "start --name B --limit 5",
        "start --name -b --limit 5",
        "start --name a/b --limit 5",
        "start --name b --name c --limit 5",
        "start --name b --limit 5 extra",
        "end",
        "end a b",
        "end --name a",
        "list extra",
        "stop a",
    ] {
        assert!(parse(&words(bad)).is_err(), "{bad}");
    }
}

#[test]
fn the_start_body_has_no_path() {
    let body = start_body("b", Some(20), None);
    assert_eq!(
        body,
        json!({"op": "job_start", "name": "b", "stall_min": 20})
    );
    let body = start_body("b", None, Some(60));
    assert_eq!(
        body,
        json!({"op": "job_start", "name": "b", "limit_min": 60})
    );
}

#[test]
fn a_log_that_stops_growing_reports_a_growing_age_and_growth_resets_it() {
    let home = scratch("growth");
    let channel = Channel::parse("acme/widgets").unwrap();
    let dir = record_dir(&home, &channel, "worker-one");
    std::fs::create_dir_all(&dir).unwrap();
    let log = home.join("build.log");
    std::fs::write(&log, "line 1\n").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&log)
        .unwrap()
        .set_modified(at(1_000))
        .unwrap();
    watch::save(&record_path(&dir, "build-1"), log.to_str().unwrap()).unwrap();

    let mut jobs = JobWatch::default();
    let age = |bodies: Vec<Value>| {
        assert_eq!(bodies.len(), 1);
        assert_eq!(bodies[0]["op"], "job_progress");
        assert_eq!(bodies[0]["name"], "build-1");
        bodies[0]["age_s"].as_u64().unwrap()
    };
    // The first reading takes the mtime as the last progress.
    assert_eq!(age(jobs.reports(&dir, at(1_060))), 60);
    // The same size five minutes later: no growth, the age grows. No real sleep is used.
    assert_eq!(age(jobs.reports(&dir, at(1_360))), 360);
    assert_eq!(
        age(jobs.reports(&dir, at(2_200))),
        1_200,
        "20 minutes: the broker limit of a default job"
    );
    // The log grows: the age is 0 again.
    let mut file = std::fs::File::options().append(true).open(&log).unwrap();
    std::io::Write::write_all(&mut file, b"line 2\n").unwrap();
    assert_eq!(age(jobs.reports(&dir, at(2_260))), 0);
    assert_eq!(
        age(jobs.reports(&dir, at(2_320))),
        60,
        "and it counts again from the growth"
    );
}

#[test]
fn a_missing_log_and_a_missing_record_send_no_report() {
    let home = scratch("missing");
    let channel = Channel::parse("acme/widgets").unwrap();
    let dir = record_dir(&home, &channel, "worker-one");
    let mut jobs = JobWatch::default();
    assert!(jobs.reports(&dir, at(10)).is_empty(), "no folder");
    std::fs::create_dir_all(&dir).unwrap();
    watch::save(
        &record_path(&dir, "gone"),
        home.join("none.log").to_str().unwrap(),
    )
    .unwrap();
    std::fs::write(dir.join("Bad Name.txt"), "/x").unwrap();
    std::fs::write(dir.join("note.md"), "/x").unwrap();
    assert!(
        jobs.reports(&dir, at(10)).is_empty(),
        "a log that is not there, a bad name, a different file"
    );
}

#[test]
fn the_record_of_an_ended_job_drops_its_tracker() {
    let home = scratch("ended");
    let channel = Channel::parse("acme/widgets").unwrap();
    let dir = record_dir(&home, &channel, "worker-one");
    std::fs::create_dir_all(&dir).unwrap();
    let log = home.join("a.log");
    std::fs::write(&log, "x").unwrap();
    let record = record_path(&dir, "a");
    watch::save(&record, log.to_str().unwrap()).unwrap();
    let mut jobs = JobWatch::default();
    assert_eq!(jobs.reports(&dir, SystemTime::now()).len(), 1);
    watch::forget(&record).unwrap();
    assert!(jobs.reports(&dir, SystemTime::now()).is_empty());
    assert!(jobs.trackers.is_empty());
}

fn row(stalled: bool, reason: Option<&str>) -> JobRow {
    JobRow {
        owner: "worker-one".into(),
        name: "build-1".into(),
        started_at: "2026-12-17T10:00:00.000Z".into(),
        progress_at: None,
        stall_min: Some(20),
        limit_min: None,
        stalled,
        reason: reason.map(str::to_owned),
    }
}

#[test]
fn bad_job_data_is_an_error_and_not_an_empty_list() {
    let good = serde_json::to_value(row(false, None)).unwrap();
    assert_eq!(rows(&json!([good])).unwrap().len(), 1);
    assert!(rows(&json!([])).unwrap().is_empty());
    assert!(rows(&Value::Null).unwrap().is_empty(), "an older broker");
    let mut no_mark = good.clone();
    no_mark.as_object_mut().unwrap().remove("stalled");
    let mut bad_name = good.clone();
    bad_name["name"] = json!("Bad Name");
    for bad in [
        json!("none"),
        json!({}),
        json!([no_mark]),
        json!([good, bad_name]),
    ] {
        assert!(
            matches!(rows(&bad), Err(CoorError::Protocol(_))),
            "{bad} must be refused"
        );
    }
}

#[test]
fn a_stalled_job_shows_its_trigger_in_the_table() {
    assert_eq!(row(false, None).state(), "running");
    assert_eq!(row(true, Some("no_growth")).state(), "stalled (no growth)");
    assert_eq!(row(true, Some("over_time")).state(), "stalled (over time)");
    assert!(table(&[]).is_empty(), "no job, no table");
    let text = table(&[row(false, None), row(true, Some("over_time"))]);
    assert!(text.contains("OWNER"), "{text}");
    assert!(text.contains("worker-one  build-1  running"), "{text}");
    assert!(text.contains("stalled (over time)"), "{text}");
    assert!(row(true, Some("over_time")).valid());
    assert!(!row(true, None).valid(), "stalled without a reason");
    assert!(
        !row(false, Some("over_time")).valid(),
        "a reason without stalled"
    );
    assert!(!row(true, Some("other")).valid());
    let mut bad = row(false, None);
    bad.name = "Bad Name".into();
    assert!(!bad.valid());
}
