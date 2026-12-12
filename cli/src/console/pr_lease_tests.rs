//! Tests of PR leases in the terminal console (issue #293): the same rules as worker/test/web_console_pr_lease.test.mjs and the cases of schema/pr-lease-refs.json.
use super::super::{
    github::{self, Fetch},
    layout_tests::agent_detail,
    model::Model,
    view,
};
use super::refs;
use ratatui::{backend::TestBackend, Terminal};
use serde_json::{json, Value};
use std::time::Instant;

const NOW: i64 = 1_798_848_000_000;
const WIDTH: u16 = 260;

fn lease(key: &str, holder: &str) -> Value {
    json!({"key": key, "holder": holder, "kind": "work", "taken_ms": NOW - 60_000, "expires_ms": NOW + 600_000})
}
fn model(leases: Value) -> Model {
    let mut model = Model::new("example/repo");
    model
        .snapshot(json!({
            "broker_time": NOW,
            "agents": [
                {"agent_id": "uma", "role": "worker", "last_seen": "2027-01-01T23:55:00Z", "streams": 1, "unread": 0},
                {"agent_id": "other", "role": "worker", "last_seen": "2027-01-01T23:55:00Z", "streams": 1, "unread": 0}
            ],
            "leases": leases,
            "last_seq": 1,
            "messages": [{"v": 1, "seq": 1, "channel": "example/repo", "kind": "lease", "ts": "2027-01-01T23:56:00Z",
                "from": "uma", "to": "all", "body": "lease change", "lease": {"op": "take", "key": "issue:5380", "holder": "uma"}}]
        }))
        .unwrap();
    model
}
fn answer(number: u64) -> Value {
    match number {
        5380 => {
            json!({"title": "Rework the cutter", "labels": [], "pull_request": {"url": "x"}, "body": "Refs #4081"})
        }
        77 => {
            json!({"title": "PR of another agent", "labels": [], "pull_request": {}, "body": "Fixes #4081"})
        }
        _ => json!({"title": format!("Issue {number}"), "labels": []}),
    }
}
/// Answer each number that the console asks for, as the reader thread does.
fn load(model: &mut Model) -> Vec<u64> {
    let start = Instant::now();
    let wanted = model.github_wanted(start);
    for number in &wanted {
        let fetch = Fetch::Data(github::parse(&answer(*number)));
        model.doing.github.loaded(*number, fetch, start);
    }
    wanted
}
fn screen(model: &Model) -> String {
    let mut terminal = Terminal::new(TestBackend::new(WIDTH, 40)).unwrap();
    terminal.draw(|frame| view::draw(frame, model)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    buffer
        .content
        .chunks(usize::from(WIDTH))
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}
fn row(text: &str, needle: &str) -> Option<usize> {
    text.lines().position(|line| line.contains(needle))
}

#[test]
fn a_lease_on_a_pull_request_shows_pr_n_with_its_title_and_link() {
    let mut model = model(json!([
        lease("issue:5380", "uma"),
        lease("issue:4081", "uma")
    ]));
    let mut wanted = load(&mut model);
    wanted.sort_unstable();
    assert_eq!(wanted, [4081, 5380], "one read for each lease, no more");
    let fleet = agent_detail(&mut model);
    assert!(
        fleet.contains("pr:5380 Rework the cutter | 1 min"),
        "{fleet}"
    );
    assert!(
        fleet.contains("issue:4081 | 1 min"),
        "an issue lease is unchanged: {fleet}"
    );
    assert!(!fleet.contains("issue:5380"), "{fleet}");
    let feed = screen(&model);
    assert!(
        feed.contains("took pr:5380"),
        "the message names the PR: {feed}"
    );
    model.panel = 1;
    let leases = screen(&model);
    assert!(
        leases.contains(
            "pr:5380 Rework the cutter | 1 min | uma | https://github.com/example/repo/pull/5380"
        ),
        "{leases}"
    );
    assert!(leases.contains("issue:4081 | 1 min | uma"), "{leases}");
    assert!(
        !leases.contains("/pull/4081"),
        "an issue lease gets no PR link: {leases}"
    );
}

/// Issue #425: the job that drives PR 5380 holds `file:pr/5380` with `--pr 5380`.
#[test]
fn a_file_lease_shows_its_linked_pull_request() {
    let mut driver = lease("file:pr/5380", "uma");
    driver["pr"] = json!(5380);
    let mut model = model(json!([driver.clone(), lease("file:CHANGELOG.md", "uma")]));
    let url = "https://github.com/example/repo/pull/5380";
    // The link shows also before GitHub answers.
    assert_eq!(
        model.lease_text(&driver, NOW),
        "file:pr/5380 → pr:5380 | 1 min"
    );
    assert_eq!(model.pr_url(&driver).as_deref(), Some(url));
    assert_eq!(load(&mut model), [5380], "only the linked PR is read");
    let fleet = agent_detail(&mut model);
    assert!(
        fleet.contains("file:pr/5380 → pr:5380 Rework the cutter | 1 min"),
        "{fleet}"
    );
    assert_eq!(fleet.matches(url).count(), 1, "{fleet}");
    model.panel = 1;
    let leases = screen(&model);
    assert!(
        leases.contains(&format!(
            "file:pr/5380 → pr:5380 Rework the cutter | 1 min | uma | {url}"
        )),
        "{leases}"
    );
    assert!(
        leases.contains("file:CHANGELOG.md | 1 min | uma"),
        "a file lease with no PR is unchanged: {leases}"
    );
}

/// Issue #425: the URL of one PR shows once, also when an issue lease or an `issue:<PR>` lease names it.
#[test]
fn the_url_of_a_driven_pull_request_shows_once() {
    let mut driver = lease("file:pr/5380", "uma");
    driver["pr"] = json!(5380);
    let mut issue = lease("issue:9", "uma");
    issue["pr"] = json!(5380);
    for other in [issue, lease("issue:5380", "uma")] {
        let mut model = model(json!([driver.clone(), other]));
        // Before GitHub answers, `issue:5380` shows its issue URL, so the file lease keeps the PR URL.
        let text = agent_detail(&mut model);
        assert_eq!(text.matches("/pull/5380").count(), 1, "{text}");
        load(&mut model);
        let text = agent_detail(&mut model);
        assert_eq!(text.matches("/pull/5380").count(), 1, "{text}");
    }
}

#[test]
fn a_pr_line_follows_the_issue_line_of_the_same_holder() {
    let mut model = model(json!([
        lease("issue:5380", "uma"),
        lease("issue:9", "other"),
        lease("issue:4081", "uma"),
        lease("issue:77", "other"),
    ]));
    load(&mut model);
    model.panel = 1;
    let text = screen(&model);
    let issue = row(&text, "issue:4081 |").unwrap();
    let pr = row(&text, "↳ pr:5380 Rework the cutter").unwrap();
    assert_eq!(pr, issue + 1, "{text}");
    let other = row(&text, "pr:77 PR of another agent").unwrap();
    assert!(
        !text.lines().nth(other).unwrap().contains("↳"),
        "a PR of another holder is not grouped: {text}"
    );
    assert!(row(&text, "issue:9 |").unwrap() < issue, "{text}");
}

#[test]
fn the_pr_field_of_an_issue_lease_groups_the_pr_lease() {
    let mut issue = lease("issue:9", "uma");
    issue["pr"] = json!(5380);
    let mut model = model(json!([lease("issue:5380", "uma"), issue]));
    let start = Instant::now();
    model.github_wanted(start);
    let pr = json!({"title": "Rework the cutter", "labels": [], "pull_request": {}, "body": "No reference"});
    model
        .doing
        .github
        .loaded(5380, Fetch::Data(github::parse(&pr)), start);
    model
        .doing
        .github
        .loaded(9, Fetch::Data(github::parse(&answer(9))), start);
    let text = agent_detail(&mut model);
    let issue = row(&text, "issue:9 |").unwrap();
    // Issue #312: the URL of the issue is between them; the PR URL shows once, at its lease.
    assert_eq!(row(&text, "↳ pr:5380").unwrap(), issue + 2, "{text}");
    assert_eq!(text.matches("/pull/5380").count(), 1, "{text}");
}

#[test]
fn without_github_data_a_lease_keeps_its_issue_key() {
    let mut model = model(json!([lease("issue:5380", "uma")]));
    model.github_wanted(Instant::now());
    let text = agent_detail(&mut model);
    assert!(text.contains("issue:5380 | 1 min"), "{text}");
    model.panel = 1;
    assert!(!screen(&model).contains("/pull/"));
}

#[test]
fn a_bad_channel_gets_no_link() {
    let mut model = model(json!([lease("issue:5380", "uma")]));
    load(&mut model);
    model.channel = "example/repo/extra".into();
    assert_eq!(model.pr_url(&lease("issue:5380", "uma")), None);
    model.channel = "example/repo".into();
    assert_eq!(
        model.pr_url(&lease("issue:5380", "uma")).as_deref(),
        Some("https://github.com/example/repo/pull/5380")
    );
}

#[test]
fn the_pr_body_references_match_the_shared_cases() {
    let cases: Value =
        serde_json::from_str(include_str!("../../../schema/pr-lease-refs.json")).unwrap();
    for case in cases["cases"].as_array().unwrap() {
        let want: Vec<u64> = case["refs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_u64().unwrap())
            .collect();
        assert_eq!(refs(case["body"].as_str()), want, "{}", case["body"]);
    }
    let issue = github::parse(&json!({"title": "t", "labels": [], "body": "Fixes #3"})).unwrap();
    assert!(
        !issue.pr && issue.refs.is_empty(),
        "an issue body has no PR refs"
    );
}

#[test]
fn leases_without_a_holder_are_not_grouped_and_an_empty_title_adds_no_space() {
    let mut pr = lease("issue:5380", "uma");
    let mut issue = lease("issue:4081", "uma");
    pr.as_object_mut().unwrap().remove("holder");
    issue.as_object_mut().unwrap().remove("holder");
    let mut model = model(json!([]));
    let start = Instant::now();
    let answer = json!({"title": "", "labels": [], "pull_request": {}, "body": "Fixes #4081"});
    model
        .doing
        .github
        .loaded(5380, Fetch::Data(github::parse(&answer)), start);
    let order = model.grouped(&[&pr, &issue]);
    assert_eq!(order, [(&pr, false), (&issue, false)]);
    assert!(model.lease_text(&pr, NOW).starts_with("pr:5380 | "));
}
