//! Tests of a council with named voters (NeoTech/agent-swarm#666): the rows of the issue against a log.

use super::super::*;

const ID: &str = "lead-1.29970000";

/// A log of `<time> <from> <to> <body after "COUNCIL <id> ">`; the seek is first.
fn log(parts: &str, rows: &[(i64, &str, &str)]) -> Vec<Line> {
    let mut lines = vec![Line {
        seq: 1,
        ts: 0,
        from: "lead-1".into(),
        to: "all".into(),
        body: format!("COUNCIL SEEK {ID}: Merge? | options: yes; no | rounds: 2{parts}"),
    }];
    for (n, (ts, from, body)) in rows.iter().enumerate() {
        lines.push(Line {
            seq: n as u64 + 2,
            ts: *ts,
            from: (*from).into(),
            to: if body.starts_with('R') && !body.starts_with("ROUND") {
                "lead-1".into()
            } else {
                "all".into()
            },
            body: format!("COUNCIL {ID} {body}"),
        });
    }
    lines
}

const MAJORITY: &str = " | voters: 3 | quorum: majority | minutes: 60";
const ALL: &str = " | voters: 3 | quorum: all | minutes: 60";
const VOTERS: (i64, &str, &str) = (0, "lead-1", "VOTERS: a-1 b-1 c-1");

fn council(parts: &str, rows: &[(i64, &str, &str)]) -> Council {
    Council::from_log(ID, &log(parts, rows)).unwrap()
}

fn yes() -> Outcome {
    Outcome::Settled("yes".into())
}

#[test]
fn only_a_voter_counts_and_the_majority_is_of_all_voters() {
    let one = [
        VOTERS,
        (10, "a-1", "R1 AGREE yes: read it"),
        (11, "d-1", "R1 AGREE yes: me too"),
        (12, "e-1", "R1 OBJECT yes: advice only"),
    ];
    let first = council(MAJORITY, &one);
    assert_eq!(first.outcome(), Outcome::NoQuorum);
    assert_eq!(first.agreed(), vec![("yes".to_string(), 1)]);
    assert_eq!(first.waiting(), vec!["b-1", "c-1"]);
    assert_eq!(first.advice().count(), 2);
    let mut two = one.to_vec();
    two.push((20, "b-1", "R1 AGREE yes"));
    // The objection of a voter does not stop a majority.
    two.push((21, "c-1", "R1 OBJECT yes: rule 3"));
    let second = council(MAJORITY, &two);
    assert_eq!(second.outcome(), yes());
    assert!(second.round_ended(21));
    assert_eq!(second.objection_list(), "c-1 on yes");
    // The same votes with the quorum "all" do not settle.
    assert_eq!(council(ALL, &two).outcome(), Outcome::NoQuorum);
    two.push((30, "c-1", "R1 AGREE yes: solved"));
    assert_eq!(council(ALL, &two).outcome(), yes());
}

#[test]
fn the_majority_of_an_even_count_is_more_than_half() {
    for (count, majority) in [(2, 2), (3, 2), (4, 3), (5, 3), (20, 11)] {
        let rule = |quorum| VoteRule { count, quorum };
        assert_eq!(rule(Quorum::Majority).need(), majority, "{count}");
        assert_eq!(rule(Quorum::All).need(), count);
    }
}

#[test]
fn a_silent_voter_stops_the_quorum_all_and_the_time_ends_the_round() {
    let rows = [
        VOTERS,
        (10, "a-1", "R1 AGREE yes"),
        (11, "b-1", "R1 AGREE yes"),
    ];
    let waits = council(ALL, &rows);
    assert_eq!(waits.outcome(), Outcome::NoQuorum);
    assert!(!waits.round_ended(3599));
    assert!(waits.round_ended(3600));
    // An answer after the time does not count, before it does.
    let mut late = rows.to_vec();
    late.push((3600, "c-1", "R1 AGREE yes"));
    assert_eq!(council(ALL, &late).outcome(), Outcome::NoQuorum);
    late[3].0 = 3599;
    assert_eq!(council(ALL, &late).outcome(), yes());
}

#[test]
fn an_incomplete_voter_list_never_settles() {
    let two_names = [
        (0, "lead-1", "VOTERS: a-1 b-1"),
        (10, "a-1", "R1 AGREE yes"),
        (11, "b-1", "R1 AGREE yes"),
    ];
    let short = council(MAJORITY, &two_names);
    assert_eq!(short.outcome(), Outcome::NoVoterList);
    assert!(!short.round_ended(12));
    // Names of a different sender do not count.
    let mut forged = two_names.to_vec();
    forged.push((12, "d-1", "VOTERS: d-1"));
    assert_eq!(council(MAJORITY, &forged).voters, vec!["a-1", "b-1"]);
    // The list can come in more lines and after the first answer. A full
    // list does not change any more.
    let mut parts = two_names.to_vec();
    parts.push((13, "lead-1", "VOTERS: b-1 c-1 d-1"));
    parts.push((14, "lead-1", "VOTERS: e-1"));
    let full = council(MAJORITY, &parts);
    assert_eq!(full.voters, vec!["a-1", "b-1", "c-1"]);
    assert_eq!(full.outcome(), yes());
}

#[test]
fn the_last_answer_of_a_voter_counts() {
    // One round, an objection that is solved, and then a yes.
    let solved = [
        VOTERS,
        (10, "a-1", "R1 AGREE yes"),
        (11, "b-1", "R1 AGREE yes"),
        (12, "c-1", "R1 OBJECT yes: rule 3"),
        (13, "c-1", "R1 WITHDRAW yes"),
    ];
    let open = council(ALL, &solved);
    assert!(open.open_objections().is_empty());
    assert_eq!(open.waiting(), vec!["c-1"]);
    let mut done = solved.to_vec();
    done.push((14, "c-1", "R1 AGREE yes"));
    assert_eq!(council(ALL, &done).outcome(), yes());
    // A yes that is taken back.
    for back in [
        "R1 OBJECT yes: found it",
        "R1 ABSTAIN: not sure",
        "R1 AGREE no",
    ] {
        let mut rows = done.clone();
        rows.push((15, "a-1", back));
        assert_eq!(council(ALL, &rows).outcome(), Outcome::NoQuorum, "{back}");
    }
    // Without voters the first answer counts, as before #666.
    let plain = council(
        "",
        &[(10, "a-1", "R1 AGREE yes"), (11, "a-1", "R1 AGREE no")],
    );
    assert_eq!(plain.outcome(), yes());
}

#[test]
fn an_answer_of_the_first_round_does_not_count_in_the_second() {
    let rows = [
        VOTERS,
        (10, "a-1", "R1 AGREE yes"),
        (11, "b-1", "R1 OBJECT yes: rule 3"),
        (20, "lead-1", "ROUND 2: no option has the quorum"),
        (30, "b-1", "R2 AGREE yes"),
    ];
    let council = council(MAJORITY, &rows);
    assert_eq!(council.outcome(), Outcome::NoQuorum);
    assert!(council.open_objections().is_empty());
}

#[test]
fn a_settled_line_that_the_votes_do_not_carry_is_ignored() {
    let mut rows = vec![
        VOTERS,
        (10, "a-1", "R1 AGREE yes"),
        (
            11,
            "lead-1",
            "SETTLED R1: yes | one AGREE option, no open objection",
        ),
    ];
    let early = council(MAJORITY, &rows);
    assert_eq!(early.end, None);
    assert_eq!(early.ignored, vec!["SETTLED R1: yes (seq 4)"]);
    rows.push((12, "b-1", "R1 AGREE yes"));
    for wrong in ["SETTLED R1: no | x", "SETTLED R2: yes | x"] {
        let mut lines = rows.clone();
        lines.push((13, "lead-1", wrong));
        assert_eq!(council(MAJORITY, &lines).end, None, "{wrong}");
    }
    rows.push((
        13,
        "lead-1",
        "SETTLED R1: yes | quorum majority, 2 of 3 voters",
    ));
    assert!(matches!(
        council(MAJORITY, &rows).end,
        Some(End::Settled { round: 1, .. })
    ));
}

#[test]
fn a_close_stops_a_settled_vote_but_not_a_settled_council_of_before() {
    let mut rows = vec![
        VOTERS,
        (10, "a-1", "R1 AGREE yes"),
        (11, "b-1", "R1 AGREE yes"),
        (12, "lead-1", "SETTLED R1: yes"),
    ];
    assert!(council(MAJORITY, &rows).can_stop());
    // 20 hours later.
    rows.push((72_000, "d-1", "CLOSE"));
    let stopped = council(MAJORITY, &rows);
    assert_eq!(stopped.stopped.as_deref(), Some("d-1"));
    assert!(!stopped.can_stop());
    let plain = council("", &rows[1..]);
    assert_eq!(plain.stopped, None);
    assert!(matches!(plain.end, Some(End::Settled { .. })));
}

#[test]
fn a_long_round_stays_open_without_a_line() {
    let day = council(" | voters: 3 | quorum: all | minutes: 1440", &[VOTERS]);
    assert!(day.is_open(86_400));
    assert!(!day.is_open(86_400 + IDLE_SECS));
    // The time of #413 does not change.
    let plain = council("", &[]);
    assert_eq!(plain.idle_secs(), IDLE_SECS);
    assert_eq!(plain.round_secs, ROUND_SECS);
}

#[test]
fn the_seek_line_reads_back_and_a_bad_vote_rule_is_no_council() {
    let options = vec!["yes".to_string(), "no".to_string()];
    let rule = VoteRule {
        count: 3,
        quorum: Quorum::Majority,
    };
    let parts = seek_parts(Some(&rule), 3600);
    assert_eq!(parts, MAJORITY);
    let line = seek_line(ID, "Merge?", &options, 2, &parts).unwrap();
    let Some((
        _,
        Kind::Seek {
            vote, round_secs, ..
        },
    )) = parse(&line)
    else {
        panic!("{line}")
    };
    assert_eq!((vote, round_secs), (Some(rule), 3600));
    // A council without voters keeps the line of #413.
    assert_eq!(seek_parts(None, ROUND_SECS), "");
    for bad in [
        " | voters: 3",
        " | quorum: all",
        " | voters: 1 | quorum: all",
        " | voters: 21 | quorum: all",
        " | voters: x | quorum: all",
        " | voters: 3 | quorum: two",
        " | minutes: 0",
        " | minutes: 1441",
    ] {
        assert_eq!(parse(&format!("COUNCIL SEEK {ID}: Q{bad}")), None, "{bad}");
    }
    let names: Vec<String> = (0..20)
        .map(|n| format!("gh-123456.member-{n:02}"))
        .collect();
    let lines = voter_lines(ID, &names);
    assert!(lines.len() > 1 && lines.iter().all(|l| l.chars().count() < 200));
}

#[test]
fn the_id_of_a_vote_has_its_minute_and_does_not_come_again() {
    let now = 1_798_207_960;
    assert_eq!(vote_count(0, now), 29_970_132);
    assert_eq!(vote_count(7, now), 29_970_132);
    // A second seek in the same minute.
    assert_eq!(vote_count(29_970_132, now), 29_970_133);
    let since = seek_after("lead-1.29970132").unwrap();
    assert!(since < now && now - since < 2 * 3600);
    assert_eq!(seek_after("lead-1.12"), None);
}
