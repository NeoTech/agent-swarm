//! Tests of the review findings of NeoTech/agent-swarm#413: a long option in the SETTLED line and a reply that arrives after the next round started.

use super::*;

/// Review of #413: a long option stays whole in the SETTLED line, and the
/// status names it as it was asked.
#[test]
fn a_long_option_stays_whole_when_settled() {
    let fake = Fake::new(&["w-1"]);
    let option = "merge #123 first then rebase #456 onto it now and run the gate";
    let options = format!("{option}; no");
    fake.run(
        "lead-1",
        &["seek", "Order?", "--options", &options, "--rounds", "1"],
    )
    .unwrap();
    fake.run("w-1", &["reply", "lead-1.1", "agree", option])
        .unwrap();
    let done = fake.run("lead-1", &["settle", "lead-1.1"]).unwrap();
    assert!(
        done.starts_with(&format!("COUNCIL lead-1.1 SETTLED R1: {option} | ")),
        "{done}"
    );
    assert!(done.trim_end().chars().count() < 200, "{done}");
    let status = fake.run("w-1", &["status", "lead-1.1"]).unwrap();
    assert!(
        status.contains(&format!("settled: yes: {option}\n")),
        "{status}"
    );
}

/// Review of #413: a reply that reaches the broker after the next ROUND
/// line does not count, and `reply` says so.
#[test]
fn a_late_reply_gets_a_note() {
    struct Late(Fake);
    impl Broker for Late {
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
        // The seeker starts round 2 just before the reply is stored.
        fn send(&self, to: &str, body: &str) -> Result<(), CoorError> {
            let me = self.0.me.replace("lead-1".into());
            self.0.send("all", "COUNCIL lead-1.1 ROUND 2: no result")?;
            *self.0.me.borrow_mut() = me;
            self.0.send(to, body)
        }
    }
    let fake = Fake::new(&["w-1", "w-2"]);
    fake.run("lead-1", &["seek", "Ship it?"]).unwrap();
    *fake.me.borrow_mut() = "w-1".into();
    let late = Late(fake);
    let args: Vec<String> = ["reply", "lead-1.1", "agree", "yes"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let out = act(&args, &late).unwrap();
    assert!(out.contains("note: the council moved on"), "{out}");
    assert!(out.contains("round R2 started"), "{out}");
}
