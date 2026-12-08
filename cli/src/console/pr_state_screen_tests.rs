//! Tests of the PR blocker state on the console screen (issue #388): the PR reader, the lease line, the doing line and the agent detail.
use super::super::{
    doing,
    github::{self, Fetch},
    layout_tests::agent_detail,
    model::Model,
};
use super::tests::{review, state, HEAD};
use serde_json::{json, Value};
use std::time::Instant;

const NOW: i64 = 1_798_848_000_000;

fn lease(key: &str, kind: &str, pr: Option<u64>) -> Value {
    let mut lease = json!({"key": key, "holder": "uma", "kind": kind, "taken_ms": NOW - 60_000, "expires_ms": NOW + 600_000});
    if let Some(pr) = pr {
        lease["pr"] = json!(pr);
    }
    lease
}

#[test]
fn the_reader_asks_for_the_pr_of_each_review_fixup_and_queue_slot() {
    let leases = [
        lease("issue:5", "work", Some(40)),
        lease("issue:7", "review", None),
        lease("issue:8", "fixup", Some(30)),
        lease("issue:9", "work", None),
    ];
    let queue = [
        json!({"agent": "uma", "kind": "merge", "pr": 51, "state": "active", "expires_at": NOW + 1000}),
        json!({"agent": "uma", "kind": "merge", "pr": 52, "state": "done", "expires_at": NOW + 1000}),
    ];
    let refs: Vec<&Value> = leases.iter().collect();
    let mut got = doing::pr_numbers(&refs, &queue, NOW);
    got.sort_unstable();
    assert_eq!(got, [7, 30, 40, 51]);
}

fn screen_model(blocked: bool) -> Model {
    let mut model = Model::new("example/repo");
    model
        .snapshot(json!({
            "broker_time": NOW,
            "agents": [{"agent_id": "uma", "role": "worker", "last_seen": "2027-01-01T23:55:00Z", "streams": 1, "unread": 0}],
            "leases": [lease("issue:5380", "work", None), lease("issue:12", "review", None)],
            "last_seq": 0,
            "messages": []
        }))
        .unwrap();
    let at = Instant::now();
    let pr = json!({"title": "Rework the cutter", "labels": [], "pull_request": {}});
    model
        .doing
        .github
        .loaded(5380, Fetch::Data(github::parse(&pr)), at);
    model
        .doing
        .github
        .loaded(12, Fetch::Data(github::parse(&pr)), at);
    if blocked {
        let mut s = state(&[review("rev", "CHANGES_REQUESTED", HEAD)]);
        s.conflicts = true;
        s.runs = vec![("build".to_owned(), "failure".to_owned())];
        for number in [5380, 12] {
            model
                .doing
                .states
                .loaded(number, Fetch::Data(Some(s.clone())), at);
        }
    }
    model
}

#[test]
fn the_state_shows_after_the_pr_number_on_the_lease_and_the_doing_line() {
    let model = screen_model(true);
    let text = model.lease_text(&lease("issue:5380", "work", None), NOW / 1000);
    assert!(
        text.starts_with("pr:5380 [conflicts, changes requested @ head] Rework the cutter"),
        "{text}"
    );
    let doing = model.doing_line("uma").to_string();
    assert!(
        doing.contains("review #12 [conflicts, changes requested @ head]"),
        "{doing}"
    );
}

#[test]
fn without_a_state_the_lines_do_not_change() {
    let model = screen_model(false);
    let text = model.lease_text(&lease("issue:5380", "work", None), NOW / 1000);
    assert!(text.starts_with("pr:5380 Rework the cutter"), "{text}");
    assert!(model.doing_line("uma").to_string().contains("review #12"));
    assert!(!model.doing_line("uma").to_string().contains('['));
}

#[test]
fn the_agent_detail_opens_the_review_heads_and_the_check_names() {
    let mut model = screen_model(true);
    let text = agent_detail(&mut model);
    assert!(
        text.contains("review rev CHANGES_REQUESTED @ aaaaaaa"),
        "{text}"
    );
    assert!(text.contains("check build: failure"), "{text}");
    let mut plain = screen_model(false);
    assert!(!agent_detail(&mut plain).contains("check build"));
}
