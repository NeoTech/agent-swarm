//! Tests of the PR blocker state of the terminal console (issue #388) with recorded GitHub answers: each state, no review, a rate limit answer and a cache hit.
use super::super::{
    doing,
    github::{self, Cache, Fetch},
    layout_tests::agent_detail,
    model::Model,
};
use super::{fetch, parse_pull, parse_reviews, parse_runs, Checks, PrState};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

pub(in crate::console) const HEAD: &str = "aaaaaaa1111111111111111111111111111111aa";
const OLD: &str = "bbbbbbb2222222222222222222222222222222bb";
const NOW: i64 = 1_798_848_000_000;

fn review(user: &str, state: &str, commit: &str) -> Value {
    json!({"user": {"login": user}, "state": state, "commit_id": commit})
}
fn state(reviews: &[Value]) -> PrState {
    PrState {
        head: HEAD.to_owned(),
        reviews: parse_reviews(&json!(reviews)).unwrap(),
        ..PrState::default()
    }
}

#[test]
fn a_pull_answer_gives_draft_conflicts_and_the_head() {
    let ok = json!({"draft": false, "mergeable": true, "head": {"sha": HEAD}});
    assert_eq!(parse_pull(&ok), Some((false, false, HEAD.to_owned())));
    let draft = json!({"draft": true, "mergeable": false, "head": {"sha": HEAD}});
    assert_eq!(parse_pull(&draft), Some((true, true, HEAD.to_owned())));
    // GitHub still computes: null is not a conflict.
    let null = json!({"draft": false, "mergeable": null, "head": {"sha": HEAD}});
    assert_eq!(parse_pull(&null), Some((false, false, HEAD.to_owned())));
    // A head that is not a hex sha never goes into a URL.
    assert_eq!(parse_pull(&json!({"head": {"sha": "../x"}})), None);
    assert_eq!(parse_pull(&json!({"draft": true})), None);
}

#[test]
fn check_runs_give_red_pending_or_clear() {
    let runs = |list: Value| parse_runs(&json!({"check_runs": list})).unwrap();
    let run = |name: &str, status: &str, conclusion: Value| json!({"name": name, "status": status, "conclusion": conclusion});
    assert_eq!(runs(json!([])).0, Checks::Clear, "no run");
    let green = [
        run("build", "completed", json!("success")),
        run("docs", "completed", json!("skipped")),
    ];
    assert_eq!(runs(json!(green)).0, Checks::Clear);
    let pending = [
        run("build", "completed", json!("success")),
        run("test", "in_progress", Value::Null),
    ];
    assert_eq!(runs(json!(pending)).0, Checks::Pending);
    let red = [
        run("test", "in_progress", Value::Null),
        run("lint", "completed", json!("failure")),
    ];
    let (checks, named) = runs(json!(red));
    assert_eq!(checks, Checks::Red, "red wins over pending");
    assert_eq!(named[1], ("lint".to_owned(), "failure".to_owned()));
    assert_eq!(named[0].1, "in_progress");
    assert!(parse_runs(&json!({"message": "Not Found"})).is_none());
}

#[test]
fn the_label_names_each_blocker() {
    let none = state(&[]);
    assert_eq!(none.label(), None, "no review and nothing else: no state");
    let draft = PrState {
        draft: true,
        ..none.clone()
    };
    assert_eq!(draft.label().as_deref(), Some("draft"));
    let conflicts = PrState {
        conflicts: true,
        ..none.clone()
    };
    assert_eq!(conflicts.label().as_deref(), Some("conflicts"));
    let red = PrState {
        checks: Checks::Red,
        ..none.clone()
    };
    assert_eq!(red.label().as_deref(), Some("checks red"));
    let pending = PrState {
        checks: Checks::Pending,
        ..none
    };
    assert_eq!(pending.label().as_deref(), Some("checks pending"));
    let several = PrState {
        draft: true,
        conflicts: true,
        checks: Checks::Red,
        ..state(&[review("rev", "CHANGES_REQUESTED", HEAD)])
    };
    assert_eq!(
        several.label().as_deref(),
        Some("draft, conflicts, checks red, changes requested @ head")
    );
}

#[test]
fn a_change_request_on_the_head_and_a_review_of_an_old_head() {
    let asked = state(&[review("rev", "CHANGES_REQUESTED", HEAD)]);
    assert_eq!(asked.label().as_deref(), Some("changes requested @ head"));
    let old = state(&[review("rev", "CHANGES_REQUESTED", OLD)]);
    assert_eq!(old.label().as_deref(), Some("reviewed @ old head"));
    let approved_old = state(&[review("rev", "APPROVED", OLD)]);
    assert_eq!(approved_old.label().as_deref(), Some("reviewed @ old head"));
    let approved = state(&[review("rev", "APPROVED", HEAD)]);
    assert_eq!(
        approved.label(),
        None,
        "a review of the head blocks nothing"
    );
    // The newest change request decides, not an older one.
    let two = state(&[
        review("one", "CHANGES_REQUESTED", OLD),
        review("two", "CHANGES_REQUESTED", HEAD),
    ]);
    assert_eq!(two.label().as_deref(), Some("changes requested @ head"));
}

#[test]
fn a_pr_without_reviews_shows_no_review_state() {
    let none = state(&[]);
    assert_eq!(none.review(), None);
    assert!(none.detail().contains(&"  no review".to_owned()));
    assert!(parse_reviews(&json!([])).unwrap().is_empty());
}

#[test]
fn a_later_approval_or_dismissal_ends_a_change_request_and_a_comment_does_not() {
    let approved = state(&[
        review("rev", "CHANGES_REQUESTED", HEAD),
        review("rev", "APPROVED", HEAD),
    ]);
    assert_eq!(approved.review(), None);
    let dismissed = state(&[
        review("rev", "CHANGES_REQUESTED", HEAD),
        review("rev", "DISMISSED", HEAD),
    ]);
    assert_eq!(dismissed.review(), None);
    let commented = state(&[
        review("rev", "CHANGES_REQUESTED", HEAD),
        review("rev", "COMMENTED", HEAD),
    ]);
    assert_eq!(commented.review(), Some("changes requested @ head"));
    // A pending review is the reader's own draft: it is not a review.
    let pending = parse_reviews(&json!([review("me", "PENDING", HEAD)])).unwrap();
    assert!(pending.is_empty());
}

#[test]
fn the_detail_names_the_review_heads_and_the_checks() {
    let mut s = state(&[review("rev", "CHANGES_REQUESTED", OLD)]);
    s.runs = vec![("build".to_owned(), "failure".to_owned())];
    let detail = s.detail().join("\n");
    assert!(detail.contains("head aaaaaaa"), "{detail}");
    assert!(detail.contains("review rev CHANGES_REQUESTED @ bbbbbbb"));
    assert!(detail.contains("check build: failure"));
    assert!(state(&[]).detail().contains(&"  no check run".to_owned()));
}

#[test]
fn the_cache_keeps_a_state_for_the_ttl_and_a_pause_keeps_none() {
    let mut cache: Cache<PrState> = Cache::default();
    let start = Instant::now();
    assert!(cache.get(7, start).is_none());
    cache.loaded(7, Fetch::Data(Some(state(&[]))), start);
    assert!(
        cache.get(7, start + Duration::from_secs(599)).is_some(),
        "hit"
    );
    assert!(cache.get(7, start + Duration::from_secs(601)).is_none());
    cache.loaded(8, Fetch::Paused(Duration::from_secs(60)), start);
    assert!(cache.get(8, start).is_none());
}

/// A local server that answers `calls` GETs, each with the first route whose text is in the
/// path, and then stops: a later call is refused.
pub(in crate::console) fn serve(
    routes: Vec<(&'static str, u16, String)>,
    calls: usize,
) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        // A call that never comes fails the test after 10 seconds, it does not hang it.
        listener.set_nonblocking(true).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut served = 0;
        while served < calls {
            let mut stream = match listener.accept() {
                Ok((stream, _)) => stream,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "the server got {served} of {calls} calls"
                    );
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    continue;
                }
                Err(_) => return,
            };
            served += 1;
            stream.set_nonblocking(false).unwrap();
            let mut buffer = [0u8; 2048];
            let n = stream.read(&mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..n]).to_string();
            let path = request.split_whitespace().nth(1).unwrap_or("").to_owned();
            let route = routes.iter().find(|(part, _, _)| path.contains(part));
            let (status, body) = route.map_or((404, String::new()), |r| (r.1, r.2.clone()));
            let head = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\nx-ratelimit-reset: 1\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body.as_bytes());
        }
    });
    (base, handle)
}

#[test]
fn fetch_reads_the_pull_the_runs_and_the_reviews() {
    let pull = json!({"draft": true, "mergeable": false, "head": {"sha": HEAD}}).to_string();
    let runs =
        json!({"check_runs": [{"name": "build", "status": "completed", "conclusion": "failure"}]})
            .to_string();
    let reviews = json!([review("rev", "CHANGES_REQUESTED", HEAD)]).to_string();
    let (base, server) = serve(
        vec![
            ("/check-runs", 200, runs),
            ("/reviews", 200, reviews),
            ("/pulls/9", 200, pull),
        ],
        3,
    );
    let got = fetch(&github::agent(), &base, "example/repo", 9).unwrap();
    server.join().unwrap();
    let Fetch::Data(Some(got)) = got else {
        panic!("no state: {got:?}");
    };
    assert_eq!(
        got.label().as_deref(),
        Some("draft, conflicts, checks red, changes requested @ head")
    );
}

#[test]
fn fetch_stops_at_a_rate_limit_answer_and_at_a_failed_call() {
    let (base, server) = serve(vec![("/pulls/9", 403, "{}".to_owned())], 1);
    let got = fetch(&github::agent(), &base, "example/repo", 9).unwrap();
    assert!(matches!(got, Fetch::Paused(wait) if wait >= Duration::from_secs(60)));
    drop(server);
    let (base, _server) = serve(vec![("/pulls/9", 404, "{}".to_owned())], 1);
    let got = fetch(&github::agent(), &base, "example/repo", 9).unwrap();
    assert_eq!(got, Fetch::Data(None), "an error shows no state");
}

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

#[test]
fn a_sha_that_is_not_hex_of_the_right_length_is_dropped() {
    let pull = |sha: &str| parse_pull(&json!({"head": {"sha": sha}}));
    assert_eq!(pull(""), None, "an empty head never goes into a URL");
    assert_eq!(pull("abc1234"), None, "a short head");
    assert!(pull(HEAD).is_some());
    let reviews = parse_reviews(&json!([review("a", "COMMENTED", "x\u{1b}[31mred")])).unwrap();
    assert_eq!(reviews[0].commit, "", "a bad commit id is not kept");
    let runs =
        parse_runs(&json!({"check_runs": [{"name": "b", "status": "q\u{1b}[2Jx"}]})).unwrap();
    assert!(!runs.1[0].1.contains('\u{1b}'), "{:?}", runs.1[0].1);
}

#[test]
fn the_detail_shows_the_newest_reviews_only() {
    let many: Vec<Value> = (0..500)
        .map(|n| review(&format!("u{n}"), "COMMENTED", HEAD))
        .collect();
    let lines = state(&many).detail();
    assert!(lines.contains(&"  480 older reviews not shown".to_owned()));
    assert!(lines.iter().any(|l| l.starts_with("  review u499 ")));
    assert!(!lines.iter().any(|l| l.starts_with("  review u479 ")));
}

#[test]
fn fetch_reads_a_second_page_when_the_first_is_full() {
    let first: Vec<Value> = (0..100)
        .map(|n| review(&format!("u{n}"), "COMMENTED", HEAD))
        .collect();
    let pull = json!({"draft": false, "mergeable": true, "head": {"sha": HEAD}}).to_string();
    let (base, server) = serve(
        vec![
            ("/check-runs", 200, json!({"check_runs": []}).to_string()),
            ("&page=1", 200, json!(first).to_string()),
            (
                "page=2",
                200,
                json!([review("last", "APPROVED", HEAD)]).to_string(),
            ),
            ("/pulls/9", 200, pull),
        ],
        4,
    );
    let got = fetch(&github::agent(), &base, "example/repo", 9).unwrap();
    server.join().unwrap();
    let Fetch::Data(Some(got)) = got else {
        panic!("no state: {got:?}");
    };
    assert_eq!(got.reviews.len(), 101, "both pages, and no third call");
    assert_eq!(got.reviews[100].user, "last");
}
