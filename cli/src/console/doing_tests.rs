//! Tests of the TUI Doing line (issue #263): the same values and states as worker/test/web_console_doing.test.mjs.
use super::super::{
    github::{self, Cache, Fetch, Issue},
    model::Model,
    view,
};
use super::{items, line, numbers, Item, FILTERS};
use crossterm::event::KeyCode;
use ratatui::{backend::TestBackend, style::Color, Terminal};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const NOW: i64 = 1_798_848_000_000;

fn item(value: &'static str, number: Option<u64>) -> Item {
    Item { value, number }
}
fn open(labels: &[&str]) -> Option<Issue> {
    Some(Issue {
        closed: false,
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        ..Issue::default()
    })
}
fn lease(key: &str, kind: &str, pr: Option<u64>) -> Value {
    let mut lease = json!({"key": key, "holder": "one", "kind": kind, "expires_ms": NOW + 60_000});
    if let Some(pr) = pr {
        lease["pr"] = json!(pr);
    }
    lease
}
fn of(leases: &[Value], queue: &[Value], github: &dyn Fn(u64) -> Option<Issue>) -> Vec<Item> {
    items(
        "one",
        &leases.iter().collect::<Vec<_>>(),
        queue,
        NOW,
        github,
    )
}
fn none(_: u64) -> Option<Issue> {
    None
}

#[test]
fn each_value_follows_the_web_console_rules() {
    assert_eq!(of(&[], &[], &none), [item("idle", None)]);
    let file = lease("file:cli/src/x.rs", "work", None);
    assert_eq!(
        of(&[file], &[], &none),
        [item("idle", None)],
        "a file lease alone is not work"
    );
    let lock = lease("review", "work", Some(12));
    assert_eq!(
        of(&[lock], &[], &none),
        [item("review", Some(12))],
        "the old review lock"
    );
    let kinds = [
        lease("issue:7", "review", None),
        lease("issue:8", "fixup", Some(30)),
    ];
    assert_eq!(
        of(&kinds, &[], &none),
        [item("review", Some(7)), item("fixup", Some(30))]
    );
    let work = [lease("issue:5", "work", Some(40))];
    assert_eq!(
        of(&work, &[], &|n| (n == 40)
            .then(|| open(&["needs-rework"]))
            .flatten()),
        [item("fixup", Some(40))]
    );
    assert_eq!(
        of(&work, &[], &|_| open(&["conflicts"])),
        [item("fixup", Some(40))]
    );
    assert_eq!(of(&work, &[], &|_| open(&["P4"])), [item("issue", Some(5))]);
    let closed = |_| {
        Some(Issue {
            closed: true,
            labels: vec!["needs-rework".into()],
            ..Issue::default()
        })
    };
    assert_eq!(
        of(&work, &[], &closed),
        [item("issue", Some(5))],
        "a closed PR is not a fixup"
    );
    let no_pr = [lease("issue:6", "work", None)];
    assert_eq!(
        of(&no_pr, &[], &|n| (n == 6)
            .then(|| open(&["needs-rework"]))
            .flatten()),
        [item("fixup", Some(6))],
        "a lease without pr uses the labels of the issue"
    );
}

#[test]
fn missing_github_data_shows_issue_unknown() {
    let work = [lease("issue:5", "work", Some(40))];
    assert_eq!(of(&work, &[], &none), [item("issue?", Some(5))]);
}

#[test]
fn active_queue_entries_give_review_and_merge_in_display_order() {
    let entry = |kind: &str, pr: u64, state: &str, expires: i64| json!({"kind": kind, "pr": pr, "agent": "one", "state": state, "expires_at": expires});
    let queue = [
        entry("merge", 9, "active", NOW + 1),
        entry("review", 8, "active", NOW + 1),
        entry("review", 3, "active", NOW),
        entry("review", 4, "reserved", NOW + 1),
    ];
    let work = [lease("issue:5", "work", None)];
    assert_eq!(
        of(&work, &queue, &|_| open(&[])),
        [
            item("review", Some(8)),
            item("issue", Some(5)),
            item("merge", Some(9))
        ],
        "an expired or not active entry does not count"
    );
    let other = [
        json!({"kind": "merge", "pr": 9, "agent": "two", "state": "active", "expires_at": NOW + 1}),
    ];
    assert_eq!(of(&[], &other, &none), [item("idle", None)]);
}

#[test]
fn the_reader_reads_the_pr_of_each_work_lease_or_its_issue() {
    let leases = [
        lease("issue:5", "work", Some(40)),
        lease("issue:6", "work", None),
        lease("issue:7", "review", None),
        lease("issue:05", "work", None),
        lease("file:a/pr-3", "work", None),
    ];
    assert_eq!(numbers(&leases.iter().collect::<Vec<_>>()), [40, 6]);
}

#[test]
fn the_cache_asks_once_keeps_answers_for_the_ttl_and_waits_at_a_rate_limit() {
    let mut cache = Cache::default();
    let start = Instant::now();
    assert_eq!(cache.wanted(&[5, 6, 5], start), [5, 6]);
    assert!(
        cache.wanted(&[5, 6], start).is_empty(),
        "a pending number is not asked again"
    );
    cache.loaded(5, Fetch::Data(open(&["P4"])), start);
    cache.loaded(6, Fetch::Data(None), start);
    assert_eq!(cache.get(5, start), open(&["P4"]).as_ref());
    assert_eq!(cache.get(6, start), None, "an error shows issue?");
    assert!(
        cache.wanted(&[5, 6], start).is_empty(),
        "an error is kept for the TTL too"
    );
    let later = start + github::TTL + Duration::from_secs(1);
    assert_eq!(cache.get(5, later), None, "an old answer is not used");
    assert_eq!(cache.wanted(&[5], later), [5]);
    cache.loaded(5, Fetch::Paused(Duration::from_secs(60)), later);
    assert!(
        cache.wanted(&[5, 7], later).is_empty(),
        "no read during the pause"
    );
    assert_eq!(
        cache.wanted(&[5, 7], later + Duration::from_secs(61)),
        [5, 7]
    );
}

#[test]
fn the_reader_parses_an_issue_and_a_rate_limit_pause() {
    let answer =
        json!({"title": "t", "state": "closed", "labels": [{"name": "conflicts"}, {"x": 1}]});
    assert_eq!(
        github::parse(&answer),
        Some(Issue {
            closed: true,
            labels: vec!["conflicts".into()],
            title: "t".into(),
            ..Issue::default()
        })
    );
    assert_eq!(github::parse(&json!({"message": "Not Found"})), None);
    assert_eq!(
        github::pause(Some("1300"), None, 1000),
        Duration::from_secs(300)
    );
    assert_eq!(
        github::pause(None, Some("90"), 1000),
        Duration::from_secs(90)
    );
    assert_eq!(
        github::pause(None, None, 1000),
        Duration::from_secs(60),
        "at least one minute"
    );
    assert_eq!(
        github::pause(Some("99999999"), None, 1000),
        Duration::from_secs(3600),
        "at most one hour"
    );
    assert_eq!(
        github::pause(Some("bad"), Some("soon"), 1000),
        Duration::from_secs(60)
    );
}

#[test]
fn the_reader_refuses_a_token_in_the_url_before_a_request() {
    let token = format!("coor1.{}.{}", "0123456789abcdef", "A".repeat(43));
    let result = github::fetch(&github::agent(), "http://127.0.0.1:9", &token, 1);
    assert!(
        matches!(&result, Err(crate::error::CoorError::Usage(text)) if text.contains("token in a URL")),
        "{result:?}"
    );
}

#[test]
fn the_line_shows_numbers_and_colours_the_unknown_and_idle_values() {
    let shown = line(&[item("review", Some(12)), item("issue?", Some(5))]);
    let text: String = shown.spans.iter().map(|s| s.content.as_ref()).collect();
    assert_eq!(text, "Doing: review #12, issue? #5");
    assert_eq!(shown.spans[3].style.fg, Some(Color::Yellow));
    let idle = line(&[item("idle", None)]);
    assert_eq!(idle.spans[1].content, "idle");
    assert_eq!(idle.spans[1].style.fg, Some(Color::DarkGray));
}

fn fleet() -> Model {
    let mut model = Model::new("example/repo");
    model
        .snapshot(json!({
            "broker_time": NOW,
            "agents": [
                {"agent_id": "one", "role": "worker", "last_seen": "2027-01-01T23:55:00Z", "streams": 1, "unread": 0},
                {"agent_id": "two", "role": "worker", "last_seen": "2027-01-01T23:55:00Z", "streams": 1, "unread": 0},
                {"agent_id": "three", "role": "worker", "last_seen": "2027-01-01T23:55:00Z", "streams": 1, "unread": 0}
            ],
            "leases": [
                {"key": "issue:5", "holder": "one", "kind": "work", "pr": 40, "expires_ms": NOW + 60_000},
                {"key": "issue:6", "holder": "two", "kind": "work", "expires_ms": NOW + 60_000}
            ],
            "queue": {"entries": [{"kind": "review", "pr": 8, "agent": "one", "state": "active", "expires_at": NOW + 60_000}]},
            "last_seq": 0, "messages": []
        }))
        .unwrap();
    model
}
fn screen(model: &Model) -> String {
    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    terminal.draw(|frame| view::draw(frame, model)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    buffer
        .content
        .chunks(140)
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_fleet_shows_doing_and_the_d_key_filters_it() {
    let mut model = fleet();
    let start = Instant::now();
    // Issue #293: issue 5 too, so that a lease on a PR shows as pr:N.
    assert_eq!(model.github_wanted(start), [40, 6, 5, 8]);
    model
        .doing
        .github
        .loaded(40, Fetch::Data(open(&["needs-rework"])), start);
    model.doing.github.loaded(6, Fetch::Data(None), start);
    let text = screen(&model);
    assert!(text.contains("Doing: review #8, fixup #40"), "{text}");
    assert!(text.contains("Doing: issue? #6"), "{text}");
    assert!(text.contains("Doing: idle"), "{text}");
    // The header names only a filter that is on.
    assert!(!text.contains("doing all"), "{text}");
    let ids = |model: &Model| -> Vec<String> {
        model
            .agents()
            .iter()
            .map(|a| a["agent_id"].as_str().unwrap().to_owned())
            .collect()
    };
    let mut seen = Vec::new();
    for _ in 1..FILTERS.len() {
        model.key(KeyCode::Char('d')).unwrap();
        seen.push((FILTERS[model.doing.filter], ids(&model)));
    }
    assert_eq!(
        seen,
        [
            ("review", vec!["one".to_owned()]),
            ("fixup", vec!["one".to_owned()]),
            ("issue", vec!["two".to_owned()]),
            ("merge", vec![]),
            ("idle", vec!["three".to_owned()]),
        ],
        "the issue filter also shows issue?"
    );
    assert!(screen(&model).contains("doing idle"));
    model.key(KeyCode::Char('c')).unwrap();
    assert_eq!(model.doing.filter, 0, "c clears the Doing filter");
}

#[test]
fn the_doing_filter_is_saved_with_the_other_filters() {
    let home = std::env::temp_dir().join(format!(
        "coor-doing-{}-{}",
        std::process::id(),
        crate::message::new_nonce().unwrap()
    ));
    std::fs::create_dir(&home).unwrap();
    let mut model = fleet();
    model.doing.filter = 3;
    model.save_filters(&home).unwrap();
    let mut restored = fleet();
    restored.restore_filters(&home).unwrap();
    assert_eq!(restored.doing.filter, 3);
    std::fs::write(home.join("console.toml"), "doing = 6\n").unwrap();
    assert!(
        restored.restore_filters(&home).is_err(),
        "an unknown filter is refused"
    );
    std::fs::write(home.join("console.toml"), "kind = 1\n").unwrap();
    restored.restore_filters(&home).unwrap();
    assert_eq!(restored.doing.filter, 0, "an older file has no doing line");
    std::fs::remove_dir_all(home).unwrap();
}
