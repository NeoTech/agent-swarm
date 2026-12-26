//! Tests of NeoTech/agent-swarm#673: `reply`, `settle` and `seek` say it when the count drops their line or when they stop in the middle, against the fake broker.

use super::*;

/// The id of the first vote of `lead-1` at the time of the fake broker.
const VOTE: &str = "lead-1.10000000";
/// The id of its first council without voters.
const PLAIN: &str = "lead-1.1";

/// A fake broker with one fault.
struct Odd {
    fake: Fake,
    /// The local clock is this many seconds behind the broker.
    behind: i64,
    /// `b-1` closes this council just before a line is stored.
    close_before: Option<&'static str>,
    /// `b-1` closes this council just after a line is stored.
    close_after: Option<&'static str>,
    /// A line with this text is not stored: the broker is down.
    fails_on: Option<&'static str>,
}

impl Odd {
    fn new(fake: Fake) -> Odd {
        Odd {
            fake,
            behind: 0,
            close_before: None,
            close_after: None,
            fails_on: None,
        }
    }

    fn run(&self, agent: &str, args: &[&str]) -> Result<String, CoorError> {
        self.fake.as_agent(agent);
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        act(&args, self)
    }

    fn status(&self, id: &str) -> String {
        self.run("w-9", &["status", id]).unwrap()
    }

    fn close(&self, id: Option<&str>) -> Result<(), CoorError> {
        let Some(id) = id else { return Ok(()) };
        let me = self.fake.me.replace("b-1".into());
        let sent = self.fake.send("all", &state::close_line(id));
        *self.fake.me.borrow_mut() = me;
        sent
    }
}

impl Broker for Odd {
    fn me(&self) -> Result<String, CoorError> {
        self.fake.me()
    }
    fn lines(&self) -> Result<Vec<Line>, CoorError> {
        self.fake.lines()
    }
    fn lines_of(&self, id: &str) -> Result<Vec<Line>, CoorError> {
        self.fake.lines_of(id)
    }
    fn roster(&self) -> Result<Vec<String>, CoorError> {
        self.fake.roster()
    }
    fn now(&self) -> i64 {
        self.fake.now() - self.behind
    }
    fn send(&self, to: &str, body: &str) -> Result<(), CoorError> {
        if self.fails_on.is_some_and(|text| body.contains(text)) {
            return Err(CoorError::BrokerUnreachable("no route".into()));
        }
        self.close(self.close_before)?;
        self.fake.send(to, body)?;
        self.close(self.close_after)
    }
}

/// A vote of three voters with the quorum `all`.
fn vote() -> Odd {
    let odd = Odd::new(Fake::new(&["w-1"]));
    let args = ["seek", "Merge?", "--rounds", "1", "--voters", "a-1 b-1 c-1"];
    assert_eq!(odd.run("lead-1", &args).unwrap(), format!("{VOTE}\n"));
    odd
}

/// The broker is 1 s after the end of the round, the voter is 4 s before it.
fn make_late(odd: &mut Odd) {
    *odd.fake.now.borrow_mut() += state::ROUND_SECS + 1;
    odd.behind = 5;
}

#[test]
fn a_vote_after_the_time_gets_a_note() {
    let mut odd = vote();
    for voter in ["a-1", "b-1"] {
        odd.run(voter, &["reply", VOTE, "agree", "yes"]).unwrap();
    }
    make_late(&mut odd);
    let first = odd.run("c-1", &["reply", VOTE, "agree", "yes"]).unwrap();
    let change = odd
        .run("a-1", &["reply", VOTE, "object", "yes: rule 3"])
        .unwrap();
    // Also when the late answer is equal to the one that counts.
    let same = odd.run("b-1", &["reply", VOTE, "agree", "yes"]).unwrap();
    let status = odd.status(VOTE);
    assert!(status.contains("  a-1 AGREE yes"), "{status}");
    assert!(status.contains("not replied: c-1\n"), "{status}");
    for out in [first, change, same] {
        assert!(
            out.contains("\nnote: the time of round R1 was over"),
            "{out}"
        );
        assert!(out.contains("does not count"), "{out}");
    }
}

#[test]
fn a_withdraw_after_the_time_gets_a_note() {
    let mut odd = vote();
    odd.run("a-1", &["reply", VOTE, "object", "yes: rule 3"])
        .unwrap();
    make_late(&mut odd);
    let late = odd.run("a-1", &["reply", VOTE, "withdraw", "yes"]).unwrap();
    let status = odd.status(VOTE);
    assert!(status.contains("open objections: a-1 on yes\n"), "{status}");
    assert!(
        late.contains("\nnote: the time of round R1 was over"),
        "{late}"
    );
}

/// A line that counts has no note: a first and an equal answer, a change, a
/// withdraw, and the withdraw of a council without voters.
#[test]
fn a_line_in_time_has_no_note() {
    let odd = vote();
    for words in [
        ["agree", "yes"],
        ["agree", "yes"],
        ["object", "yes: rule 3"],
        ["withdraw", "yes"],
        ["abstain", "busy"],
    ] {
        let out = odd
            .run("a-1", &["reply", VOTE, words[0], words[1]])
            .unwrap();
        assert!(!out.contains("note:"), "{words:?}: {out}");
    }
    let odd = Odd::new(Fake::new(&["w-1"]));
    odd.run("lead-1", &["seek", "Ship it?"]).unwrap();
    for words in [["object", "yes: rule 3"], ["withdraw", "yes"]] {
        let out = odd
            .run("w-1", &["reply", PLAIN, words[0], words[1]])
            .unwrap();
        assert!(!out.contains("note:"), "{words:?}: {out}");
    }
    let status = odd.status(PLAIN);
    assert!(status.contains("open objections: none\n"), "{status}");
}

#[test]
fn settle_says_that_a_close_came_first() {
    let mut odd = vote();
    for voter in ["a-1", "b-1", "c-1"] {
        odd.run(voter, &["reply", VOTE, "agree", "yes"]).unwrap();
    }
    odd.close_before = Some(VOTE);
    let settled = odd.run("lead-1", &["settle", VOTE]);
    let status = odd.status(VOTE);
    assert!(status.contains("ended: closed by b-1"), "{status}");
    assert!(status.contains("settled: no\n"), "{status}");
    let refused = settled.unwrap_err();
    assert_eq!(refused.exit_code(), 4, "{refused}");
    assert!(refused.to_string().contains("closed by b-1"), "{refused}");
}

/// The decision counted, but it does not stand any more when `settle` ends.
#[test]
fn settle_says_that_a_close_stopped_the_vote() {
    let mut odd = vote();
    for voter in ["a-1", "b-1", "c-1"] {
        odd.run(voter, &["reply", VOTE, "agree", "yes"]).unwrap();
    }
    odd.close_after = Some(VOTE);
    let settled = odd.run("lead-1", &["settle", VOTE]);
    let status = odd.status(VOTE);
    assert!(status.contains("settled: no: yes was stopped"), "{status}");
    let refused = settled.unwrap_err();
    assert_eq!(refused.exit_code(), 4, "{refused}");
    assert!(refused.to_string().contains("stopped by b-1"), "{refused}");
}

/// The same race without voters, for each line that `settle` can send.
#[test]
fn settle_says_it_without_voters_too() {
    for (rounds, answer, line) in [
        ("1", "agree", " SETTLED R1"),
        ("2", "object", " ROUND 2"),
        ("1", "object", " UNSETTLED R1"),
    ] {
        let mut odd = Odd::new(Fake::new(&["w-1"]));
        odd.run("lead-1", &["seek", "Ship it?", "--rounds", rounds])
            .unwrap();
        odd.run("w-1", &["reply", PLAIN, answer, "yes: tests"])
            .unwrap();
        odd.close_before = Some(PLAIN);
        let settled = odd.run("lead-1", &["settle", PLAIN, "--ask-to", "maint-1"]);
        let bodies = odd.fake.bodies();
        assert!(bodies.iter().any(|(_, _, b)| b.contains(line)), "{line}");
        let status = odd.status(PLAIN);
        assert!(status.contains("ended: closed by b-1"), "{line}: {status}");
        let refused = settled.unwrap_err();
        assert_eq!(refused.exit_code(), 4, "{line}: {refused}");
        assert!(refused.to_string().contains("closed by b-1"), "{refused}");
        // The seeker must know that the maintainer got the question.
        let asked = bodies.iter().any(|(_, to, _)| to == "maint-1");
        assert_eq!(refused.to_string().contains("ASK: line"), asked, "{line}");
    }
}

#[test]
fn a_seek_that_stops_in_the_middle_names_its_id() {
    for (id, part, voters) in [(VOTE, " VOTERS: ", true), (PLAIN, " WHO: ", false)] {
        let mut odd = Odd::new(Fake::new(&["w-1"]));
        odd.fails_on = Some(part);
        let mut args = vec!["seek", "Merge?"];
        if voters {
            args.extend(["--voters", "a-1 b-1"]);
        }
        let stopped = odd.run("lead-1", &args).unwrap_err();
        assert!(odd.status(id).contains("state: open"), "{id}");
        let text = stopped.to_string();
        assert!(text.contains(&format!("coor council close {id}")), "{text}");
        // The cause and its exit code stay.
        assert!(text.contains("no route"), "{text}");
        assert_eq!(stopped.exit_code(), 6, "{text}");
        // A repeat of the whole command would make a second council.
        assert!(!stopped.is_transient());
    }
}
