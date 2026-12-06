//! Tests of `coor queue merge bisect` (issue #353): the options, the first-parent line, the bisect order, the report and that the rule off changes nothing. A fake GitHub and a fake broker; no network.

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::json;

use super::*;
use crate::bisect_report::Plan;

fn sha(n: u32) -> String {
    format!("{n:040x}")
}

/// A repository whose first-parent line is sha(1)..=sha(n) after the green sha(100). Each merge brings one side commit.
struct FakeHub {
    n: u32,
    /// The first red merge: sha(culprit).
    culprit: u32,
    red_on_github: bool,
    runs: RefCell<HashMap<String, Vec<GateRun>>>,
    next_id: RefCell<u64>,
    /// Each call, in order: "dispatch <sha>", "comment <pr>" and the reads.
    calls: RefCell<Vec<String>>,
    comments: RefCell<Vec<String>>,
    /// The state of a dispatched run: the default is green before the culprit, red from it.
    dispatch_state: Option<RunState>,
}

impl FakeHub {
    fn new(n: u32, culprit: u32) -> FakeHub {
        FakeHub {
            n,
            culprit,
            red_on_github: true,
            runs: RefCell::new(HashMap::new()),
            next_id: RefCell::new(10),
            calls: RefCell::new(Vec::new()),
            comments: RefCell::new(Vec::new()),
            dispatch_state: None,
        }
    }
    fn index(&self, at: &str) -> u32 {
        (1..=self.n).find(|i| sha(*i) == at).unwrap_or(0)
    }
    fn add_run(&self, at: &str, state: RunState) -> u64 {
        let mut id = self.next_id.borrow_mut();
        *id += 1;
        let run = GateRun {
            id: *id,
            state,
            url: format!("https://github.com/o/r/actions/runs/{id}"),
        };
        self.runs
            .borrow_mut()
            .entry(at.to_string())
            .or_default()
            .push(run);
        *id
    }
    fn dispatched(&self) -> Vec<String> {
        self.calls
            .borrow()
            .iter()
            .filter_map(|c| c.strip_prefix("dispatch ").map(str::to_string))
            .collect()
    }
}

impl GitHub for FakeHub {
    fn last_green(&self) -> Result<Option<String>, CoorError> {
        self.calls.borrow_mut().push("last_green".into());
        Ok(Some(sha(100)))
    }
    fn red_at(&self, at: &str) -> Result<bool, CoorError> {
        self.calls.borrow_mut().push("red_at".into());
        Ok(self.red_on_github && at == sha(self.n))
    }
    fn commits(&self, good: &str, _bad: &str) -> Result<Vec<Commit>, CoorError> {
        self.calls.borrow_mut().push("commits".into());
        let mut list = Vec::new();
        for i in 1..=self.n {
            let first = if i == 1 { good.to_string() } else { sha(i - 1) };
            list.push(Commit {
                sha: sha(1000 + i),
                parents: vec![first.clone()],
            });
            list.push(Commit {
                sha: sha(i),
                parents: vec![first, sha(1000 + i)],
            });
        }
        Ok(list)
    }
    fn gate(&self, at: &str) -> Result<Option<GateRun>, CoorError> {
        Ok(self
            .runs
            .borrow()
            .get(at)
            .and_then(|r| r.iter().max_by_key(|r| r.id).cloned()))
    }
    fn dispatch(&self, at: &str) -> Result<(), CoorError> {
        self.calls.borrow_mut().push(format!("dispatch {at}"));
        let state = self
            .dispatch_state
            .clone()
            .unwrap_or(if self.index(at) >= self.culprit {
                RunState::Red
            } else {
                RunState::Green
            });
        self.add_run(at, state);
        Ok(())
    }
    fn pr_of(&self, at: &str) -> Result<Option<MergedPr>, CoorError> {
        let i = self.index(at);
        Ok(Some(MergedPr {
            number: 500 + u64::from(i),
            body: format!("Fixes #9\n\nAgent: worker-{i} · someone\n"),
        }))
    }
    fn has_comment(&self, _pr: u64, marker: &str) -> Result<bool, CoorError> {
        Ok(self.comments.borrow().iter().any(|c| c.contains(marker)))
    }
    fn comment(&self, pr: u64, body: &str) -> Result<(), CoorError> {
        self.calls.borrow_mut().push(format!("comment {pr}"));
        self.comments.borrow_mut().push(body.to_string());
        Ok(())
    }
}

struct FakeBroker {
    list: Value,
    /// Each stored message by retry key: a repeated key stores nothing new, as the broker does.
    posts: RefCell<Vec<(String, String, String)>>,
}

impl FakeBroker {
    fn new(on: bool, result: &str, head: &str) -> FakeBroker {
        let rules = if on {
            json!({"bisect_red_main": true})
        } else {
            json!({})
        };
        let main = json!([{"base": "main", "result": result, "head": head, "run": 77, "hold": result == "red"}]);
        FakeBroker {
            list: json!({"rules": rules, "main": main}),
            posts: RefCell::new(Vec::new()),
        }
    }
}

impl Broker for FakeBroker {
    fn list(&self) -> Result<Value, CoorError> {
        Ok(self.list.clone())
    }
    fn post(&self, to: &str, body: &str, nonce: &str) -> Result<(), CoorError> {
        let mut posts = self.posts.borrow_mut();
        if !posts.iter().any(|(_, _, n)| n == nonce) {
            posts.push((to.to_string(), body.to_string(), nonce.to_string()));
        }
        Ok(())
    }
}

fn plan() -> Plan {
    Plan {
        base: "main".into(),
        good: None,
        bad: None,
        poll: Duration::from_secs(30),
        timeout: Duration::from_secs(600),
    }
}
fn no_sleep(_: Duration) {}

#[test]
fn the_line_follows_the_first_parent_and_skips_side_commits() {
    let hub = FakeHub::new(4, 2);
    let commits = hub.commits(&sha(100), &sha(4)).unwrap();
    assert_eq!(
        first_parent(&commits, &sha(100), &sha(4)).unwrap(),
        (1..=4).map(sha).collect::<Vec<_>>()
    );
    assert!(first_parent(&commits, &sha(999), &sha(4)).is_err());
}

#[test]
fn the_bisect_order_of_seven_merges_with_the_third_red() {
    let hub = FakeHub::new(7, 3);
    let broker = FakeBroker::new(true, "red", &sha(7));
    bisect(&plan(), &hub, &broker, &no_sleep).unwrap();
    // [green, 1..7]: mid 3 red, mid 1 green, mid 2 green: the first red merge is 3.
    assert_eq!(hub.dispatched(), vec![sha(3), sha(1), sha(2)]);
}

#[test]
fn each_position_of_the_first_red_merge_is_found_in_few_runs() {
    for n in 2..=9 {
        for culprit in 1..=n {
            let hub = FakeHub::new(n, culprit);
            let broker = FakeBroker::new(true, "red", &sha(n));
            let out = bisect(&plan(), &hub, &broker, &no_sleep).unwrap();
            assert!(
                out.contains(&format!("the first red merge of main is {}", sha(culprit))),
                "{n} {culprit}: {out}"
            );
            let runs = hub.dispatched().len();
            // One more run only when the red head is the answer: the gate must show it.
            assert!(
                runs <= (n as f64).log2().ceil() as usize + usize::from(culprit == n),
                "{n} {culprit}: {runs} runs"
            );
            assert_eq!(hub.dispatched().contains(&sha(n)), culprit == n);
        }
    }
}

#[test]
fn the_report_goes_to_the_pr_the_author_agent_and_the_channel_one_time() {
    let hub = FakeHub::new(4, 2);
    let broker = FakeBroker::new(true, "red", &sha(4));
    bisect(&plan(), &hub, &broker, &no_sleep).unwrap();
    let comments = hub.comments.borrow().clone();
    assert_eq!(comments.len(), 1);
    assert!(comments[0].starts_with(&format!("<!-- coor-bisect {} {} -->", sha(2), sha(4))));
    assert!(comments[0].contains("PR #502") && comments[0].contains("reverted nothing"));
    assert!(comments[0].contains(&format!("green at its first parent {}", &sha(1)[..12])));
    let posts = broker.posts.borrow().clone();
    let to: Vec<&str> = posts.iter().map(|(to, _, _)| to.as_str()).collect();
    assert_eq!(to, vec!["worker-2", "all"]);
    assert!(posts
        .iter()
        .all(|(_, body, _)| comments[0].ends_with(body.as_str())));
    // A second run uses the gate runs again and sends nothing new.
    let calls = hub.calls.borrow().len();
    bisect(&plan(), &hub, &broker, &no_sleep).unwrap();
    assert_eq!(hub.comments.borrow().len(), 1);
    assert_eq!(broker.posts.borrow().len(), 2);
    assert!(hub.calls.borrow()[calls..]
        .iter()
        .all(|c| !c.starts_with("dispatch") && !c.starts_with("comment")));
}

#[test]
fn the_rule_off_changes_nothing() {
    let hub = FakeHub::new(4, 2);
    let broker = FakeBroker::new(false, "red", &sha(4));
    let out = bisect(&plan(), &hub, &broker, &no_sleep).unwrap();
    assert!(out.contains("off"));
    assert!(
        hub.calls.borrow().is_empty(),
        "no GitHub call: {:?}",
        hub.calls.borrow()
    );
    assert!(broker.posts.borrow().is_empty());
}

#[test]
fn a_green_or_absent_result_or_a_false_red_starts_no_gate() {
    let hub = FakeHub::new(4, 2);
    assert!(bisect(
        &plan(),
        &hub,
        &FakeBroker::new(true, "green", &sha(4)),
        &no_sleep
    )
    .is_err());
    let mut lying = FakeHub::new(4, 2);
    lying.red_on_github = false;
    let broker = FakeBroker::new(true, "red", &sha(4));
    let err = bisect(&plan(), &lying, &broker, &no_sleep).unwrap_err();
    assert!(
        err.to_string().contains("no failed post-merge run"),
        "{err}"
    );
    assert!(hub.dispatched().is_empty() && lying.dispatched().is_empty());
    assert!(broker.posts.borrow().is_empty());
}

#[test]
fn one_merge_needs_no_bisect() {
    let hub = FakeHub::new(1, 1);
    let broker = FakeBroker::new(true, "red", &sha(1));
    let out = bisect(&plan(), &hub, &broker, &no_sleep).unwrap();
    assert!(out.contains("no bisect"));
    assert!(hub.dispatched().is_empty() && broker.posts.borrow().is_empty());
}

#[test]
fn a_gate_run_is_used_again_or_started_one_time() {
    let hub = FakeHub::new(4, 9);
    hub.add_run(&sha(1), RunState::Green);
    assert_eq!(
        gate_result(&hub, &sha(1), 3, Duration::ZERO, &no_sleep)
            .unwrap()
            .state,
        RunState::Green
    );
    assert!(hub.dispatched().is_empty());
    // A cancelled run is not a result: the gate starts one new run and its result counts.
    hub.add_run(&sha(2), RunState::Other("cancelled".into()));
    assert_eq!(
        gate_result(&hub, &sha(2), 3, Duration::ZERO, &no_sleep)
            .unwrap()
            .state,
        RunState::Green
    );
    assert_eq!(hub.dispatched(), vec![sha(2)]);
    // A started run that is cancelled again stops the bisect.
    let mut stuck = FakeHub::new(4, 9);
    stuck.dispatch_state = Some(RunState::Other("cancelled".into()));
    assert!(gate_result(&stuck, &sha(3), 3, Duration::ZERO, &no_sleep).is_err());
    // A run that stays pending ends at the time limit, with one dispatch only and one wait for each poll.
    let mut slow = FakeHub::new(4, 9);
    slow.dispatch_state = Some(RunState::Pending);
    let waits = RefCell::new(0);
    let err = gate_result(&slow, &sha(3), 4, Duration::ZERO, &|_| {
        *waits.borrow_mut() += 1
    })
    .unwrap_err();
    assert!(err.to_string().contains("time limit"));
    assert_eq!((slow.dispatched().len(), *waits.borrow()), (1, 4));
}

#[test]
fn a_gate_that_is_green_on_the_red_head_blames_no_pr() {
    // Review of PR 363: a flaky post-merge run must not blame the red head.
    let hub = FakeHub::new(4, 9);
    let broker = FakeBroker::new(true, "red", &sha(4));
    let out = bisect(&plan(), &hub, &broker, &no_sleep).unwrap();
    assert_eq!(hub.dispatched(), vec![sha(2), sha(3), sha(4)]);
    assert!(out.contains("does not reproduce"), "{out}");
    bisect(&plan(), &hub, &broker, &no_sleep).unwrap();
    assert!(hub.comments.borrow().is_empty());
    let posts = broker.posts.borrow();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].0, "all");
    assert!(!posts[0].1.contains("PR #"));
    assert_eq!(hub.dispatched().len(), 3);
}

#[test]
fn the_report_claims_no_gate_run_on_the_good_commit() {
    let hub = FakeHub::new(4, 1);
    let broker = FakeBroker::new(true, "red", &sha(4));
    bisect(&plan(), &hub, &broker, &no_sleep).unwrap();
    let comment = hub.comments.borrow()[0].clone();
    assert!(comment.contains("is the last green commit"), "{comment}");
    assert!(!comment.contains("green at its first parent"), "{comment}");
}
