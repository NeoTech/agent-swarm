//! Tests of the `coor council` actions against a fake broker (NeoTech/agent-swarm#413).

use std::cell::RefCell;

use super::*;

/// A channel log in memory; `me` is the caller of the next action.
struct Fake {
    me: RefCell<String>,
    log: RefCell<Vec<Line>>,
    roster: Vec<String>,
    now: RefCell<i64>,
}

impl Fake {
    fn new(roster: &[&str]) -> Fake {
        Fake {
            me: RefCell::new("lead-1".into()),
            log: RefCell::new(Vec::new()),
            roster: roster.iter().map(|s| s.to_string()).collect(),
            now: RefCell::new(1_000),
        }
    }
    fn as_agent(&self, agent: &str) -> &Fake {
        *self.me.borrow_mut() = agent.into();
        self
    }
    fn run(&self, agent: &str, args: &[&str]) -> Result<String, CoorError> {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        act(&args, self.as_agent(agent))
    }
    fn bodies(&self) -> Vec<(String, String, String)> {
        self.log
            .borrow()
            .iter()
            .map(|l| (l.from.clone(), l.to.clone(), l.body.clone()))
            .collect()
    }
}

impl Broker for Fake {
    fn me(&self) -> Result<String, CoorError> {
        Ok(self.me.borrow().clone())
    }
    fn lines(&self) -> Result<Vec<Line>, CoorError> {
        Ok(self.log.borrow().clone())
    }
    fn lines_of(&self, _: &str) -> Result<Vec<Line>, CoorError> {
        self.lines()
    }
    fn roster(&self) -> Result<Vec<String>, CoorError> {
        Ok(self.roster.clone())
    }
    fn send(&self, to: &str, body: &str) -> Result<(), CoorError> {
        let mut log = self.log.borrow_mut();
        let seq = log.len() as u64 + 1;
        log.push(Line {
            seq,
            ts: *self.now.borrow(),
            from: self.me.borrow().clone(),
            to: to.into(),
            body: body.into(),
        });
        Ok(())
    }
    fn now(&self) -> i64 {
        *self.now.borrow()
    }
}

#[test]
fn seek_reply_settle_in_two_rounds() {
    let fake = Fake::new(&["lead-1", "w-1", "w-2"]);
    let id = fake
        .run(
            "lead-1",
            &[
                "seek",
                "Which lock?",
                "--options",
                "file; lease",
                "--rounds",
                "2",
            ],
        )
        .unwrap();
    assert_eq!(id, "lead-1.1\n");
    // R1: one AGREE, one OBJECT.
    fake.run("w-1", &["reply", "lead-1.1", "agree", "lease: one lock"])
        .unwrap();
    // The round has not ended: w-2 has not replied (exit 5).
    let early = fake.run("lead-1", &["settle", "lead-1.1"]).unwrap_err();
    assert_eq!(early.exit_code(), 5, "{early}");
    assert!(early.to_string().contains("waits for w-2"), "{early}");
    fake.run("w-2", &["reply", "lead-1.1", "object", "lease: rule 7"])
        .unwrap();
    let next = fake.run("lead-1", &["settle", "lead-1.1"]).unwrap();
    assert!(
        next.starts_with("COUNCIL lead-1.1 ROUND 2: an objection is open"),
        "{next}"
    );
    // R2: w-2 withdraws and agrees; w-1 agrees again.
    fake.run("w-2", &["reply", "lead-1.1", "withdraw", "lease"])
        .unwrap();
    fake.run("w-2", &["reply", "lead-1.1", "agree", "lease: ok now"])
        .unwrap();
    fake.run("w-1", &["reply", "lead-1.1", "agree", "LEASE"])
        .unwrap();
    let status = fake.run("w-1", &["status", "lead-1.1"]).unwrap();
    assert!(status.contains("round: R2 of 2"), "{status}");
    assert!(status.contains("not replied: nobody"), "{status}");
    assert!(status.contains("settled: ready: lease"), "{status}");
    let done = fake.run("lead-1", &["settle", "lead-1.1"]).unwrap();
    assert!(
        done.starts_with("COUNCIL lead-1.1 SETTLED R2: lease | "),
        "{done}"
    );
    let after = fake.run("w-1", &["status", "lead-1.1"]).unwrap();
    assert!(
        after.contains("state: ended: settled in R2: lease"),
        "{after}"
    );
    assert!(after.contains("settled: yes: lease"), "{after}");
    let bodies = fake.bodies();
    assert_eq!(
        bodies[0],
        (
            "lead-1".into(),
            "all".into(),
            "COUNCIL SEEK lead-1.1: Which lock? | options: file; lease | rounds: 2".into()
        )
    );
    // The roster goes to the seeker only, without the seeker.
    assert_eq!(
        bodies[1],
        (
            "lead-1".into(),
            "lead-1".into(),
            "COUNCIL lead-1.1 WHO: w-1 w-2".into()
        )
    );
    assert_eq!(
        bodies[2],
        (
            "w-1".into(),
            "lead-1".into(),
            "COUNCIL lead-1.1 R1 AGREE lease: one lock".into()
        )
    );
    // Each line stays under 200 characters.
    assert!(bodies.iter().all(|(_, _, b)| b.chars().count() < 200));
    // A settled council takes no reply and no second settle (exit 4).
    assert_eq!(
        fake.run("w-1", &["reply", "lead-1.1", "agree", "lease"])
            .unwrap_err()
            .exit_code(),
        4
    );
    assert_eq!(
        fake.run("lead-1", &["settle", "lead-1.1"])
            .unwrap_err()
            .exit_code(),
        4
    );
    // The next seek of the same seeker counts on.
    assert_eq!(
        fake.run("lead-1", &["seek", "Next?"]).unwrap(),
        "lead-1.2\n"
    );
}

#[test]
fn refusals() {
    let fake = Fake::new(&["w-1"]);
    fake.run("lead-1", &["seek", "Ship it?"]).unwrap();
    // A second open council of the same seeker.
    assert_eq!(
        fake.run("lead-1", &["seek", "Again?"])
            .unwrap_err()
            .exit_code(),
        4
    );
    // An objection without text, an unknown option, a second answer.
    assert_eq!(
        fake.run("w-1", &["reply", "lead-1.1", "object", "no"])
            .unwrap_err()
            .exit_code(),
        2
    );
    assert_eq!(
        fake.run("w-1", &["reply", "lead-1.1", "object"])
            .unwrap_err()
            .exit_code(),
        2
    );
    assert_eq!(
        fake.run("w-1", &["reply", "lead-1.1", "agree", "maybe: x"])
            .unwrap_err()
            .exit_code(),
        2
    );
    fake.run("w-1", &["reply", "lead-1.1", "abstain"]).unwrap();
    assert_eq!(
        fake.run("w-1", &["reply", "lead-1.1", "agree", "yes"])
            .unwrap_err()
            .exit_code(),
        4
    );
    // Only the seeker settles.
    assert_eq!(
        fake.run("w-1", &["settle", "lead-1.1"])
            .unwrap_err()
            .exit_code(),
        4
    );
    // Withdraw needs an own open objection.
    assert_eq!(
        fake.run("w-1", &["reply", "lead-1.1", "withdraw", "yes"])
            .unwrap_err()
            .exit_code(),
        4
    );
    // Two open councils on the channel stop a third seek.
    fake.run("w-1", &["seek", "Other?"]).unwrap();
    assert_eq!(
        fake.run("w-2", &["seek", "Third?"])
            .unwrap_err()
            .exit_code(),
        4
    );
    // Bad command lines, before any broker call.
    for bad in [
        vec!["seek", "Q", "--rounds", "9"],
        vec!["seek", "Q", "--rounds", "0"],
        vec!["seek", "a | b"],
        vec!["seek", "Q", "--options", "a: b"],
        vec!["seek", "Q", "--options", " ; "],
        vec!["status", "not-an-id"],
        vec!["vote", "lead-1.1"],
        vec!["settle", "lead-1.1", "--options", "a"],
        vec!["close", "lead-1.1", "--ask-to", "m-1"],
        vec!["reply", "lead-1.1", "veto", "x"],
        // Review of #413: equal options, a line break in the options, an
        // option that the SETTLED line cannot hold whole.
        vec!["seek", "Q", "--options", "a; A"],
        vec!["seek", "Q", "--options", "a\nb"],
    ] {
        assert_eq!(fake.run("w-3", &bad).unwrap_err().exit_code(), 2, "{bad:?}");
    }
    let long = "x".repeat(150);
    let refused = fake
        .run("w-3", &["seek", "Q", "--options", &long])
        .unwrap_err();
    assert_eq!(refused.exit_code(), 2);
    assert!(refused.to_string().contains("SETTLED line"), "{refused}");
    // An unknown council.
    assert_eq!(
        fake.run("w-1", &["status", "lead-1.9"])
            .unwrap_err()
            .exit_code(),
        2
    );
}

#[test]
fn last_round_without_settlement_sends_unsettled_and_one_ask() {
    let fake = Fake::new(&["w-1"]);
    fake.run("lead-1", &["seek", "Ship it?", "--rounds", "1"])
        .unwrap();
    fake.run("w-1", &["reply", "lead-1.1", "object", "yes: tests fail"])
        .unwrap();
    // The last round needs --ask-to; nothing is sent without it.
    let before = fake.bodies().len();
    assert_eq!(
        fake.run("lead-1", &["settle", "lead-1.1"])
            .unwrap_err()
            .exit_code(),
        2
    );
    assert_eq!(fake.bodies().len(), before);
    let out = fake
        .run("lead-1", &["settle", "lead-1.1", "--ask-to", "maint-1"])
        .unwrap();
    let bodies = fake.bodies();
    let (_, to, unsettled) = &bodies[bodies.len() - 2];
    assert_eq!(
        (to.as_str(), unsettled.as_str()),
        ("all", "COUNCIL lead-1.1 UNSETTLED R1: ASK sent")
    );
    let (_, to, ask) = &bodies[bodies.len() - 1];
    assert_eq!(to, "maint-1");
    assert!(
        ask.starts_with("ASK: council lead-1.1 unsettled after R1: Ship it? | "),
        "{ask}"
    );
    assert!(out.contains("UNSETTLED") && out.contains("ASK:"), "{out}");
}

#[test]
fn ten_minutes_end_a_round_and_close_ends_the_council() {
    let fake = Fake::new(&["w-1", "w-2"]);
    fake.run("lead-1", &["seek", "Ship it?"]).unwrap();
    assert_eq!(
        fake.run("lead-1", &["settle", "lead-1.1"])
            .unwrap_err()
            .exit_code(),
        5
    );
    *fake.now.borrow_mut() += state::ROUND_SECS;
    let next = fake.run("lead-1", &["settle", "lead-1.1"]).unwrap();
    assert!(
        next.starts_with("COUNCIL lead-1.1 ROUND 2: no result"),
        "{next}"
    );
    assert_eq!(
        fake.run("maint-1", &["close", "lead-1.1"]).unwrap(),
        "COUNCIL lead-1.1 CLOSE\n"
    );
    assert_eq!(
        fake.run("maint-1", &["close", "lead-1.1"])
            .unwrap_err()
            .exit_code(),
        4
    );
    // After the close the seeker can seek again.
    assert_eq!(
        fake.run("lead-1", &["seek", "Again?"]).unwrap(),
        "lead-1.2\n"
    );
}

#[test]
fn help_names_each_action() {
    let text = run(&["--help".to_string()], &|_| None).unwrap();
    for action in ["seek", "reply", "status", "settle", "close"] {
        assert!(text.contains(&format!("coor council {action}")), "{action}");
    }
}

/// `coor skill`, `coor help --agent` and `coor notes` name the Council and
/// its five commands; the monitor filters of the skill wake for COUNCIL lines.
#[test]
fn skill_reference_and_notes_name_the_council() {
    let skill = crate::skill::skill_text();
    let reference = crate::command::AGENT_REFERENCE;
    assert!(skill.contains("\n## The Council\n"));
    assert!(reference.contains("\n## coor council\n"));
    for action in ["seek", "reply", "status", "settle", "close"] {
        let command = format!("coor council {action}");
        assert!(skill.contains(&command), "skill: {command}");
        assert!(reference.contains(&command), "reference: {command}");
    }
    assert!(skill.contains("|COUNCIL |^coor monitor:"));
    assert!(skill.contains("startswith(\"COUNCIL \")"));
    let note = crate::notes::COUNCIL_NOTE;
    assert!(note.contains("The Council") && note.contains("coor council seek"));
    assert!(note.lines().all(|l| l.chars().count() <= 80), "{note}");
}

#[path = "council_late_tests.rs"]
mod late;
#[path = "council_review_tests.rs"]
mod review;
#[path = "council_vote_flow_tests.rs"]
mod vote_flow;
