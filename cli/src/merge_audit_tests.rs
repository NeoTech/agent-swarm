//! Unit tests of the merge audit (#187): option parsing, the PR list, queue events and the verdict. No network.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use crate::http::ReplayPage;
use serde_json::json;
use std::cell::RefCell;

fn words(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const T0: i64 = 1_796_000_000;

fn merge(pr: u64, at: i64) -> Merge {
    Merge {
        pr,
        head: HEAD.into(),
        merged_at: at,
        merged_by: Some("sam".into()),
    }
}

fn record(event: &str, pr: u64, head: &str, at: i64) -> QueueRecord {
    QueueRecord {
        event: event.into(),
        pr,
        head: head.into(),
        base: "main".into(),
        at,
    }
}

#[test]
fn options_have_defaults_and_refuse_bad_values() {
    let a = parse(&words(&[])).unwrap();
    assert_eq!(
        (a.base.as_str(), a.since_secs, a.post, a.repo),
        ("main", 86_400, false, None)
    );
    let a = parse(&words(&[
        "--repo",
        "o/r",
        "--base",
        "release/1",
        "--since",
        "7d",
        "--post",
    ]))
    .unwrap();
    assert_eq!(a.repo.as_ref().map(Channel::as_str), Some("o/r"));
    assert_eq!(
        (a.base.as_str(), a.since_secs, a.post),
        ("release/1", 7 * 86_400, true)
    );
    for bad in [
        vec!["--since", "15d"],
        vec!["--since", "0m"],
        vec!["--since", "h"],
        vec!["--since", "3w"],
        vec!["--repo", "noslash"],
        vec!["--repo", "a/b/c"],
        vec!["--base", "-x"],
        vec!["--post=yes"],
        vec!["--post", "--post"],
        vec!["extra"],
        vec!["--pr", "7"],
    ] {
        assert!(parse(&words(&bad)).is_err(), "{bad:?}");
    }
    assert_eq!(parse_since("90m"), Some(5400));
    assert_eq!(parse_since("14d"), Some(MAX_SINCE_SECS));
    // The last character has two bytes: a clean refusal, not a panic (#652).
    for bad in ["5é", "é", "5日", ""] {
        assert_eq!(parse_since(bad), None, "{bad:?}");
    }
}

#[test]
fn times_round_trip_and_the_gh_call_has_no_token() {
    for secs in [0, 951_782_400, T0, 4_102_444_799] {
        assert_eq!(parse_time(&format_time(secs)), Some(secs));
    }
    assert_eq!(format_time(951_782_400), "2000-02-29T00:00:00Z");
    let args = gh_args("o/r", "main", 951_782_400);
    assert_eq!(args[..2], ["pr", "list"]);
    assert!(args.contains(&"merged:>=2000-02-29T00:00:00Z".to_string()));
    assert!(args.contains(&"merged".to_string()) && args.contains(&"main".to_string()));
    assert!(!args.iter().any(|w| w.to_lowercase().contains("token")));
}

#[test]
fn the_pr_list_keeps_the_base_and_the_window_and_refuses_bad_entries() {
    let text = json!([
        {"number": 3, "headRefOid": HEAD, "baseRefName": "main", "mergedAt": format_time(T0 + 60), "mergedBy": {"login": "kim"}},
        {"number": 2, "headRefOid": HEAD, "baseRefName": "main", "mergedAt": format_time(T0), "mergedBy": null},
        {"number": 4, "headRefOid": HEAD, "baseRefName": "other", "mergedAt": format_time(T0)},
        {"number": 5, "headRefOid": HEAD, "baseRefName": "main", "mergedAt": format_time(T0 - 1)}
    ])
    .to_string();
    let merges = parse_merges(&text, "main", T0).unwrap();
    assert_eq!(merges.iter().map(|m| m.pr).collect::<Vec<_>>(), [2, 3]);
    assert_eq!(merges[0].merged_by, None);
    assert_eq!(merges[1].merged_by.as_deref(), Some("kim"));
    for bad in [
        "{}",
        "not json",
        r#"[{"number": 1}]"#,
        r#"[{"mergedAt": "2026-01-01T00:00:00Z"}]"#,
    ] {
        assert!(parse_merges(bad, "main", 0).is_err(), "{bad}");
    }
}

#[test]
fn only_merge_events_of_the_broker_are_queue_records() {
    let event = |from: &str, kind: &str, name: &str| {
        json!({"kind": kind, "from": from, "event": name, "ts": "2026-11-29T10:15:02.120Z",
               "body": json!({"kind": "merge", "pr": 9, "head": HEAD, "base": "main"}).to_string()})
    };
    let found = queue_record(&event("broker", "event", "queue_taken")).unwrap();
    assert_eq!(
        (found.pr, found.base.as_str(), found.event.as_str()),
        (9, "main", "queue_taken")
    );
    assert!(queue_record(&event("sam", "event", "queue_taken")).is_none());
    assert!(queue_record(&event("broker", "msg", "queue_taken")).is_none());
    assert!(queue_record(&event("broker", "event", "merge_hold")).is_none());
    let mut review = event("broker", "event", "queue_taken");
    review["body"] =
        json!(json!({"kind": "review", "pr": 9, "head": HEAD, "base": "main"}).to_string());
    assert!(queue_record(&review).is_none());
    let mut broken = event("broker", "event", "queue_taken");
    broken["body"] = json!("{not json");
    assert!(queue_record(&broken).is_none());
}

#[test]
fn each_verdict_has_its_case() {
    let m = merge(7, T0);
    let other = "f".repeat(40);
    let v = |records: &[QueueRecord]| verdict(&m, "main", records, None);
    assert_eq!(
        v(&[record("queue_taken", 7, HEAD, T0 - 120)]),
        Verdict::Queued
    );
    assert_eq!(
        v(&[record("queue_released", 7, HEAD, T0 + 30)]),
        Verdict::Queued
    );
    assert_eq!(v(&[]), Verdict::NoEntry);
    assert_eq!(v(&[record("queue_taken", 8, HEAD, T0)]), Verdict::NoEntry);
    // A lease from long before the merge does not cover it.
    assert_eq!(
        v(&[record("queue_taken", 7, HEAD, T0 - LEAD_SECS - 1)]),
        Verdict::NoEntry
    );
    assert_eq!(
        v(&[record("queue_enqueued", 7, HEAD, T0 - 60)]),
        Verdict::NotTaken
    );
    assert_eq!(
        v(&[record("queue_taken", 7, &other, T0 - 60)]),
        Verdict::OtherHead
    );
    let mut wrong_base = record("queue_taken", 7, HEAD, T0);
    wrong_base.base = "dev".into();
    assert_eq!(v(&[wrong_base]), Verdict::NoEntry);
    assert_eq!(verdict(&m, "main", &[], Some(T0)), Verdict::NotCovered);
    assert_eq!(
        verdict(&m, "main", &[record("queue_taken", 7, HEAD, T0)], Some(T0)),
        Verdict::Queued
    );
}

#[test]
fn a_finding_says_outside_the_queue_and_has_a_stable_retry_key() {
    let line = finding_line("o/r", "main", &merge(7, T0), Verdict::NoEntry);
    assert!(
        line.starts_with("outside the queue: o/r#7 merged into main by sam at "),
        "{line}"
    );
    assert!(!line.contains("violation"));
    let mut unknown = merge(7, T0);
    unknown.merged_by = None;
    assert!(finding_line("o/r", "main", &unknown, Verdict::NotTaken).contains("an unknown account"));
    let nonce = finding_nonce(&merge(7, T0));
    assert_eq!(nonce, finding_nonce(&merge(7, T0)));
    assert!(crate::message::is_nonce(&nonce), "{nonce}");
    assert_ne!(nonce, finding_nonce(&merge(8, T0)));
}

fn log_message(seq: u64, at: i64, pr: u64) -> Value {
    json!({"seq": seq, "kind": "event", "from": "broker", "event": "queue_taken", "ts": format_time(at),
           "body": json!({"kind": "merge", "pr": pr, "head": HEAD, "base": "main"}).to_string()})
}

#[test]
fn the_log_read_skips_the_old_part_and_reads_to_the_end() {
    // One message each minute, 2000 messages; each is a merge lease of PR = seq.
    let log: Vec<Value> = (1..=2000)
        .map(|s| log_message(s, T0 + 60 * s as i64, s))
        .collect();
    let largest_page = RefCell::new(0u32);
    let read_from = RefCell::new(Vec::new());
    let replay = |after: u64, limit: u32| -> Result<ReplayPage, CoorError> {
        if limit > 1 {
            read_from.borrow_mut().push(after);
        }
        let largest = (*largest_page.borrow()).max(limit);
        *largest_page.borrow_mut() = largest;
        let messages = log
            .iter()
            .skip(after as usize)
            .take(limit as usize)
            .cloned()
            .collect();
        Ok(ReplayPage {
            messages,
            last_seq: 2000,
            inbox_after: None,
            gap: None,
        })
    };
    let (records, covered) = read_records(&replay, T0 + 60 * 1500, T0).unwrap();
    assert_eq!(covered, None);
    assert_eq!(records.first().map(|r| r.pr), Some(1500));
    assert_eq!(records.last().map(|r| r.pr), Some(2000));
    assert_eq!(records.len(), 501);
    assert_eq!(read_from.borrow().first(), Some(&1499));
    assert!(*largest_page.borrow() <= 500);
}

#[test]
fn a_purged_log_marks_coverage_and_a_stuck_log_is_an_error() {
    let replay = |_: u64, _: u32| -> Result<ReplayPage, CoorError> {
        Ok(ReplayPage {
            messages: vec![],
            last_seq: 50,
            inbox_after: None,
            gap: Some((1, 50)),
        })
    };
    let (records, covered) = read_records(&replay, T0, T0).unwrap();
    assert!(records.is_empty());
    assert_eq!(covered, Some(T0 - MAX_SINCE_SECS));
    let stuck = |_: u64, _: u32| -> Result<ReplayPage, CoorError> {
        Ok(ReplayPage {
            messages: vec![log_message(1, T0, 1)],
            last_seq: 1,
            inbox_after: None,
            gap: None,
        })
    };
    assert!(read_records(&stuck, T0, T0).is_err());
}
