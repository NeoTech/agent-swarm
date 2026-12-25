//! Tests of the council lines and the council state (NeoTech/agent-swarm#413).

use super::*;

fn line(seq: u64, ts: i64, from: &str, to: &str, body: &str) -> Line {
    Line {
        seq,
        ts,
        from: from.into(),
        to: to.into(),
        body: body.into(),
    }
}

const SEEK: &str = "COUNCIL SEEK lead-1.1: Which lock? | options: file; lease | rounds: 2";

#[test]
fn built_lines_read_back_and_stay_under_200_characters() {
    let options = vec!["file".to_string(), "lease".to_string()];
    let seek = seek_line("lead-1.1", "Which lock?", &options, 2, "").unwrap();
    assert_eq!(seek, SEEK);
    assert!(seek_line("lead-1.1", &"q".repeat(190), &options, 2, "").is_err());
    let reply = reply_line("lead-1.1", 1, Vote::Object, Some("file"), "see PR #4").unwrap();
    assert_eq!(reply, "COUNCIL lead-1.1 R1 OBJECT file: see PR #4");
    assert!(reply_line("lead-1.1", 1, Vote::Agree, Some("file"), &"x".repeat(200)).is_err());
    assert_eq!(
        reply_line("lead-1.1", 1, Vote::Abstain, None, "").unwrap(),
        "COUNCIL lead-1.1 R1 ABSTAIN"
    );
    let names: Vec<String> = (0..40).map(|n| format!("m5-worker-{n:02}")).collect();
    let who = who_lines("lead-1.1", &names);
    assert!(who.len() > 1);
    let mut back = Vec::new();
    for w in &who {
        assert!(w.chars().count() <= MAX_LINE, "{w}");
        let Some((_, Kind::Who(part))) = parse(w) else {
            panic!("{w}")
        };
        back.extend(part);
    }
    assert_eq!(back, names);
    assert_eq!(who_lines("a.1", &[]), vec!["COUNCIL a.1 WHO:".to_string()]);
    assert_eq!(fit("abcdef", 5), "ab...");
    assert_eq!(fit("abc", 5), "abc");
}

/// The log of a council that settles in round 2: an objection in R1, then
/// the objector withdraws and agrees in R2.
fn two_round_log() -> Vec<Line> {
    vec![
        line(10, 1000, "lead-1", "all", SEEK),
        line(
            11,
            1000,
            "lead-1",
            "lead-1",
            "COUNCIL lead-1.1 WHO: w-1 w-2",
        ),
        line(
            12,
            1060,
            "w-1",
            "lead-1",
            "COUNCIL lead-1.1 R1 AGREE lease: one lock",
        ),
        line(
            13,
            1070,
            "w-2",
            "lead-1",
            "COUNCIL lead-1.1 R1 OBJECT lease: rule 7",
        ),
        line(
            14,
            1080,
            "lead-1",
            "all",
            "COUNCIL lead-1.1 ROUND 2: an objection is open",
        ),
        line(
            15,
            1100,
            "w-2",
            "lead-1",
            "COUNCIL lead-1.1 R2 WITHDRAW lease",
        ),
        line(
            16,
            1110,
            "w-2",
            "lead-1",
            "COUNCIL lead-1.1 R2 AGREE lease: ok",
        ),
        line(
            17,
            1120,
            "w-1",
            "lead-1",
            "COUNCIL lead-1.1 R2 AGREE lease: same",
        ),
    ]
}

#[test]
fn a_council_settles_in_two_rounds() {
    let log = two_round_log();
    // After R1: the objection is open, the round ended (each agent replied).
    let r1 = Council::from_log("lead-1.1", &log[..4]).unwrap();
    assert_eq!(r1.round, 1);
    assert_eq!(r1.roster, Some(vec!["w-1".into(), "w-2".into()]));
    assert!(r1.round_ended(1070));
    assert_eq!(r1.outcome(), Outcome::Objection);
    assert_eq!(r1.objection_list(), "w-2 on lease");
    let round = round_line(&r1, r1.outcome().reason());
    assert!(round.starts_with("COUNCIL lead-1.1 ROUND 2: an objection is open; agree lease 1; object 1; abstain 0; silent 0 | open objections: w-2 on lease"), "{round}");
    // After R2: settled on lease.
    let r2 = Council::from_log("lead-1.1", &log).unwrap();
    assert_eq!(r2.round, 2);
    assert!(r2.open_objections().is_empty());
    assert!(r2.round_ended(1120));
    assert_eq!(r2.outcome(), Outcome::Settled("lease".into()));
    let settled = settled_line(&r2, "lease");
    assert!(
        settled.starts_with("COUNCIL lead-1.1 SETTLED R2: lease | "),
        "{settled}"
    );
    assert!(settled.chars().count() <= MAX_LINE);
    let mut ended = log.clone();
    ended.push(line(18, 1130, "lead-1", "all", &settled));
    let done = Council::from_log("lead-1.1", &ended).unwrap();
    assert_eq!(
        done.end,
        Some(End::Settled {
            round: 2,
            option: "lease".into()
        })
    );
    assert!(!done.is_open(1130));
}

#[test]
fn a_round_waits_for_the_roster_or_ten_minutes() {
    let log = two_round_log();
    let one = Council::from_log("lead-1.1", &log[..3]).unwrap();
    assert_eq!(one.waiting(), vec!["w-2".to_string()]);
    assert!(!one.round_ended(1000 + ROUND_SECS - 1));
    assert!(one.round_ended(1000 + ROUND_SECS));
    // No WHO line: only the time ends the round.
    let bare = Council::from_log("lead-1.1", &log[..1]).unwrap();
    assert_eq!(bare.roster, None);
    assert!(!bare.round_ended(1001));
    assert!(bare.round_ended(1000 + ROUND_SECS));
}

#[test]
fn one_vote_for_each_agent_and_round_and_only_to_the_seeker() {
    let mut log = two_round_log()[..3].to_vec();
    // A second answer of w-1 in R1 does not count.
    log.push(line(
        20,
        1061,
        "w-1",
        "lead-1",
        "COUNCIL lead-1.1 R1 OBJECT lease: changed",
    ));
    // An answer to all, or with the tag of a different round, does not count.
    log.push(line(
        21,
        1062,
        "w-2",
        "all",
        "COUNCIL lead-1.1 R1 OBJECT lease: x",
    ));
    log.push(line(
        22,
        1063,
        "w-2",
        "lead-1",
        "COUNCIL lead-1.1 R2 OBJECT lease: x",
    ));
    let council = Council::from_log("lead-1.1", &log).unwrap();
    assert_eq!(council.answers.len(), 1);
    assert_eq!(council.outcome(), Outcome::Settled("lease".into()));
}

#[test]
fn split_and_no_result_start_the_next_round() {
    let mut log = two_round_log()[..2].to_vec();
    assert_eq!(
        Council::from_log("lead-1.1", &log).unwrap().outcome(),
        Outcome::NoResult
    );
    log.push(line(
        12,
        1060,
        "w-1",
        "lead-1",
        "COUNCIL lead-1.1 R1 AGREE lease: a",
    ));
    log.push(line(
        13,
        1060,
        "w-2",
        "lead-1",
        "COUNCIL lead-1.1 R1 AGREE FILE: b",
    ));
    let split = Council::from_log("lead-1.1", &log).unwrap();
    assert_eq!(split.outcome(), Outcome::Split);
    // The option name is matched without case and kept in the seek form.
    assert_eq!(split.answers[1].option.as_deref(), Some("file"));
}

#[test]
fn only_the_seeker_moves_rounds_and_ends_and_a_forged_seek_is_ignored() {
    let mut log = two_round_log()[..2].to_vec();
    log.push(line(
        30,
        1100,
        "w-1",
        "all",
        "COUNCIL lead-1.1 ROUND 2: forged",
    ));
    log.push(line(
        31,
        1100,
        "w-1",
        "all",
        "COUNCIL lead-1.1 SETTLED R1: file | forged",
    ));
    let council = Council::from_log("lead-1.1", &log).unwrap();
    assert_eq!(council.round, 1);
    assert_eq!(council.end, None);
    // A seek with the id of a different seeker is not a council.
    let forged = vec![line(1, 1000, "w-1", "all", SEEK)];
    assert_eq!(Council::from_log("lead-1.1", &forged), None);
    // A ROUND above the maximum does not count.
    let mut over = two_round_log();
    over.push(line(
        40,
        1200,
        "lead-1",
        "all",
        "COUNCIL lead-1.1 ROUND 3: x",
    ));
    assert_eq!(Council::from_log("lead-1.1", &over).unwrap().round, 2);
}

#[test]
fn close_and_timeout_end_a_council() {
    let mut log = two_round_log()[..2].to_vec();
    log.push(line(50, 1100, "maint-1", "all", "COUNCIL lead-1.1 CLOSE"));
    let closed = Council::from_log("lead-1.1", &log).unwrap();
    assert_eq!(
        closed.end,
        Some(End::Closed {
            by: "maint-1".into()
        })
    );
    let quiet = Council::from_log("lead-1.1", &two_round_log()[..2]).unwrap();
    assert!(quiet.is_open(1000 + IDLE_SECS - 1));
    assert!(!quiet.is_open(1000 + IDLE_SECS));
    // Any agent can end a council with no line for 2 hours; not before.
    let mut early = two_round_log()[..2].to_vec();
    early.push(line(
        60,
        1100,
        "w-1",
        "all",
        "COUNCIL lead-1.1 UNSETTLED R1: timeout",
    ));
    assert_eq!(Council::from_log("lead-1.1", &early).unwrap().end, None);
    let mut late = two_round_log()[..2].to_vec();
    late.push(line(
        60,
        1000 + IDLE_SECS,
        "w-1",
        "all",
        "COUNCIL lead-1.1 UNSETTLED R1: timeout",
    ));
    assert!(matches!(
        Council::from_log("lead-1.1", &late).unwrap().end,
        Some(End::Unsettled { round: 1, .. })
    ));
}

#[test]
fn a_council_seek_to_all_wakes_the_monitor_of_each_other_agent() {
    use crate::message::{Envelope, Reader};
    let reader = Reader {
        agent_id: Some("w-1".into()),
        groups: vec![],
        all: false,
    };
    let seek = |from: &str| Envelope {
        seq: 1,
        from: from.into(),
        to: "all".into(),
        line: format!("{{\"body\":\"{SEEK}\"}}"),
    };
    assert!(reader.wants(&seek("lead-1")));
    // The own seek does not wake its seeker.
    assert!(!reader.wants(&seek("w-1")));
}
