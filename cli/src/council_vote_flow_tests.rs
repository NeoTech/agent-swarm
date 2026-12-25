//! Tests of the `coor council` actions with named voters (NeoTech/agent-swarm#666) against the fake broker.

use super::*;

/// The id of the first vote of `lead-1` at the time of the fake broker.
const ID: &str = "lead-1.10000000";

fn seek(fake: &Fake, extra: &[&str]) -> Result<String, CoorError> {
    let mut args = vec![
        "seek",
        "Merge?",
        "--rounds",
        "1",
        "--voters",
        "a-1, b-1 c-1",
    ];
    args.extend(extra);
    fake.run("lead-1", &args)
}

#[test]
fn a_majority_settles_and_a_stop_ends_it() {
    let fake = Fake::new(&["w-9"]);
    let id = seek(&fake, &["--quorum", "majority", "--minutes", "60"]).unwrap();
    assert_eq!(id, format!("{ID}\n"));
    let bodies = fake.bodies();
    assert_eq!(
        bodies[0].2,
        format!("COUNCIL SEEK {ID}: Merge? | options: yes; no | rounds: 1 | voters: 3 | quorum: majority | minutes: 60")
    );
    assert_eq!(bodies[1].1, "lead-1");
    assert_eq!(bodies[1].2, format!("COUNCIL {ID} VOTERS: a-1 b-1 c-1"));
    assert_eq!(bodies.len(), 2, "no WHO line");
    // An agent that is not a voter gives advice.
    let advice = fake
        .run("w-9", &["reply", ID, "object", "yes: I do not like it"])
        .unwrap();
    assert!(advice.contains("note: you are not a voter"), "{advice}");
    fake.run("a-1", &["reply", ID, "object", "yes: rule 3"])
        .unwrap();
    // The voter changes its answer in the same round.
    let vote = fake
        .run("a-1", &["reply", ID, "agree", "yes: solved"])
        .unwrap();
    assert!(!vote.contains("note:"), "{vote}");
    // The round of 60 minutes waits after 10 minutes.
    *fake.now.borrow_mut() += state::ROUND_SECS;
    let early = fake.run("lead-1", &["settle", ID]).unwrap_err();
    assert_eq!(early.exit_code(), 5, "{early}");
    assert!(early.to_string().contains("waits for b-1, c-1"), "{early}");
    fake.run("b-1", &["reply", ID, "agree", "yes"]).unwrap();
    fake.run("c-1", &["reply", ID, "abstain", "busy"]).unwrap();
    let status = fake.run("w-9", &["status", ID]).unwrap();
    for part in [
        "voters: a-1 b-1 c-1 (quorum majority: 2 of 3)",
        "  a-1 AGREE yes: solved [",
        "advice (not a voter, not counted):\n  w-9 OBJECT yes: I do not like it [",
        "open objections: none",
        "settled: ready: yes",
        "when each voter replied",
    ] {
        assert!(status.contains(part), "{part}\n{status}");
    }
    let done = fake.run("lead-1", &["settle", ID]).unwrap();
    assert!(
        done.starts_with(&format!(
            "COUNCIL {ID} SETTLED R1: yes | quorum majority, 2 of 3 voters (agree yes 2; "
        )),
        "{done}"
    );
    // A day later a member stops the decision, one time.
    *fake.now.borrow_mut() += 72_000;
    fake.run("c-1", &["close", ID]).unwrap();
    let after = fake.run("w-9", &["status", ID]).unwrap();
    assert!(after.contains("then stopped by c-1"), "{after}");
    assert!(after.contains("settled: no: yes was stopped"), "{after}");
    let again = fake.run("c-1", &["close", ID]).unwrap_err();
    assert_eq!(again.exit_code(), 4, "{again}");
    assert!(fake
        .bodies()
        .iter()
        .all(|(_, _, b)| b.chars().count() < 200));
}

#[test]
fn the_default_quorum_is_all_and_the_time_ends_the_vote() {
    let fake = Fake::new(&[]);
    seek(&fake, &[]).unwrap();
    assert!(fake.bodies()[0].2.ends_with("| voters: 3 | quorum: all"));
    for voter in ["a-1", "b-1"] {
        fake.run(voter, &["reply", ID, "agree", "yes"]).unwrap();
    }
    *fake.now.borrow_mut() += state::ROUND_SECS;
    let late = fake.run("c-1", &["reply", ID, "agree", "yes"]).unwrap_err();
    assert_eq!(late.exit_code(), 4, "{late}");
    let out = fake
        .run("lead-1", &["settle", ID, "--ask-to", "lead-1"])
        .unwrap();
    assert!(out.contains("UNSETTLED R1"), "{out}");
}

#[test]
fn an_incomplete_list_refuses_settle() {
    let fake = Fake::new(&[]);
    seek(&fake, &[]).unwrap();
    // The seeker stopped before the VOTERS line.
    fake.log.borrow_mut().truncate(1);
    fake.run("a-1", &["reply", ID, "agree", "yes"]).unwrap();
    *fake.now.borrow_mut() += state::ROUND_SECS;
    let refused = fake.run("lead-1", &["settle", ID]).unwrap_err();
    assert_eq!(refused.exit_code(), 4, "{refused}");
    assert!(refused.to_string().contains("each voter"), "{refused}");
    fake.run("lead-1", &["close", ID]).unwrap();
}

/// A voter takes its yes back just before the SETTLED line reaches the broker.
#[test]
fn a_late_change_makes_the_settled_line_void() {
    struct Race(Fake);
    impl Broker for Race {
        fn me(&self) -> Result<String, CoorError> {
            self.0.me()
        }
        fn lines(&self) -> Result<Vec<Line>, CoorError> {
            self.0.lines()
        }
        fn lines_of(&self, id: &str) -> Result<Vec<Line>, CoorError> {
            self.0.lines_of(id)
        }
        fn roster(&self) -> Result<Vec<String>, CoorError> {
            self.0.roster()
        }
        fn now(&self) -> i64 {
            self.0.now()
        }
        fn send(&self, to: &str, body: &str) -> Result<(), CoorError> {
            let me = self.0.me.replace("a-1".into());
            let back = format!("COUNCIL {ID} R1 OBJECT yes: found it");
            self.0.send("lead-1", &back)?;
            *self.0.me.borrow_mut() = me;
            self.0.send(to, body)
        }
    }
    let fake = Fake::new(&[]);
    seek(&fake, &[]).unwrap();
    for voter in ["a-1", "b-1", "c-1"] {
        fake.run(voter, &["reply", ID, "agree", "yes"]).unwrap();
    }
    *fake.me.borrow_mut() = "lead-1".into();
    let race = Race(fake);
    let args: Vec<String> = ["settle", ID].iter().map(|s| s.to_string()).collect();
    let void = act(&args, &race).unwrap_err();
    assert_eq!(void.exit_code(), 5, "{void}");
    let status = race.0.run("b-1", &["status", ID]).unwrap();
    assert!(status.contains("state: open"), "{status}");
    assert!(
        status.contains("ignored, the votes do not agree: SETTLED R1: yes"),
        "{status}"
    );
}

#[test]
fn votes_have_their_own_limit() {
    let fake = Fake::new(&["w-1"]);
    // Two open councils without voters do not stop a vote.
    fake.run("lead-1", &["seek", "One?"]).unwrap();
    fake.run("w-1", &["seek", "Two?"]).unwrap();
    for n in 0..state::MAX_OPEN_VOTES {
        let id = seek(&fake, &[]).unwrap();
        assert_eq!(id, format!("lead-1.{}\n", 10_000_000 + n));
    }
    let ninth = seek(&fake, &[]).unwrap_err();
    assert_eq!(ninth.exit_code(), 4, "{ninth}");
    // And the votes do not stop a council without voters.
    fake.run("lead-1", &["close", "lead-1.1"]).unwrap();
    fake.run("lead-1", &["seek", "Three?"]).unwrap();
}

#[test]
fn bad_vote_options_are_refused_before_a_send() {
    let fake = Fake::new(&[]);
    let many = (0..21).map(|n| format!("m-{n}")).collect::<Vec<_>>();
    let many = many.join(" ");
    for bad in [
        vec!["seek", "Q", "--voters", "a-1"],
        vec!["seek", "Q", "--voters", "a-1 a-1 b-1"],
        vec!["seek", "Q", "--voters", "a-1 Bad!"],
        vec!["seek", "Q", "--voters", &many],
        vec!["seek", "Q", "--voters", "a-1 b-1", "--quorum", "one"],
        vec!["seek", "Q", "--quorum", "all"],
        vec!["seek", "Q", "--minutes", "0"],
        vec!["seek", "Q", "--minutes", "1441"],
        vec!["status", ID, "--voters", "a-1 b-1"],
        vec!["settle", ID, "--minutes", "5"],
    ] {
        let refused = fake.run("lead-1", &bad).unwrap_err();
        assert_eq!(refused.exit_code(), 2, "{bad:?}: {refused}");
    }
    assert!(fake.bodies().is_empty());
}
