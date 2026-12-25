//! Tests of the Council line parser (NeoTech/agent-swarm#413).

use super::*;

const SEEK: &str = "COUNCIL SEEK lead-1.1: Which lock? | options: file; lease | rounds: 2";

#[test]
fn ids_have_the_seeker_and_a_count() {
    assert!(is_id("lead-1.1"));
    assert!(is_id("gh-12345.worker-1.12"));
    assert_eq!(
        split_id("gh-12345.worker-1.12"),
        Some(("gh-12345.worker-1", 12))
    );
    for bad in [
        "lead-1", "lead-1.", "lead-1.0", "Lead.1", ".1", "lead-1.x", "all.1",
    ] {
        assert!(!is_id(bad), "{bad}");
    }
}

#[test]
fn each_line_form_parses() {
    let (id, seek) = parse(SEEK).unwrap();
    assert_eq!(id, "lead-1.1");
    assert_eq!(
        seek,
        Kind::Seek {
            question: "Which lock?".into(),
            options: vec!["file".into(), "lease".into()],
            rounds: 2,
            vote: None,
            round_secs: ROUND_SECS
        }
    );
    // No options and no rounds: yes; no and 3 rounds.
    let (_, plain) = parse("COUNCIL SEEK a.1: Ship it?").unwrap();
    assert_eq!(
        plain,
        Kind::Seek {
            question: "Ship it?".into(),
            options: vec!["yes".into(), "no".into()],
            rounds: 3,
            vote: None,
            round_secs: ROUND_SECS
        }
    );
    assert_eq!(parse("COUNCIL SEEK a.1: Q | rounds: 9"), None);
    assert_eq!(parse("COUNCIL SEEK a.1: Q | rounds: 0"), None);
    assert_eq!(
        parse("COUNCIL a.1 R2 AGREE lease: fewer files").unwrap().1,
        Kind::Reply {
            round: 2,
            vote: Vote::Agree,
            option: Some("lease".into()),
            text: "fewer files".into()
        }
    );
    assert_eq!(
        parse("COUNCIL a.1 R1 ABSTAIN: busy").unwrap().1,
        Kind::Reply {
            round: 1,
            vote: Vote::Abstain,
            option: None,
            text: "busy".into()
        }
    );
    assert_eq!(
        parse("COUNCIL a.1 R1 ABSTAIN").unwrap().1,
        Kind::Reply {
            round: 1,
            vote: Vote::Abstain,
            option: None,
            text: String::new()
        }
    );
    assert_eq!(
        parse("COUNCIL a.1 R1 WITHDRAW file").unwrap().1,
        Kind::Withdraw {
            option: "file".into()
        }
    );
    assert_eq!(
        parse("COUNCIL a.1 ROUND 2: x | open objections: none")
            .unwrap()
            .1,
        Kind::Round(2)
    );
    assert_eq!(
        parse("COUNCIL a.1 SETTLED R2: lease | rule").unwrap().1,
        Kind::Settled {
            round: 2,
            option: "lease".into()
        }
    );
    assert_eq!(
        parse("COUNCIL a.1 UNSETTLED R3: ASK sent").unwrap().1,
        Kind::Unsettled {
            round: 3,
            text: "ASK sent".into()
        }
    );
    assert_eq!(parse("COUNCIL a.1 CLOSE").unwrap().1, Kind::Close);
    assert_eq!(
        parse("COUNCIL a.1 WHO: b-2 c-3 Bad!").unwrap().1,
        Kind::Who(vec!["b-2".into(), "c-3".into()])
    );
    assert_eq!(parse("COUNCIL a.1 WHO:").unwrap().1, Kind::Who(vec![]));
    for not_council in [
        "council a.1 CLOSE",
        "COUNCIL a.1 R9 AGREE x",
        "COUNCIL a.1 R1 VETO x",
        // Review of #413: AGREE and OBJECT name an option.
        "COUNCIL a.1 R1 OBJECT: evidence",
        "COUNCIL a.1 R1 AGREE",
        "COUNCIL a.1 CLOSE\nmore",
        "HOLD all",
    ] {
        assert_eq!(parse(not_council), None, "{not_council}");
    }
}
