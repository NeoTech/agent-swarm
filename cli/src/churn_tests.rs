//! Tests of `coor churn` (NeoTech/agent-swarm#332): the parser and the text of the list and clear answers. The routes and the role check are in worker/test/churn_cli.test.mjs.
use super::*;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| (*word).to_owned()).collect()
}

fn action(list: &[&str]) -> Action {
    parse(&words(list)).unwrap().unwrap().0
}

#[test]
fn the_parser_takes_list_and_clear_with_a_lease_key() {
    assert_eq!(action(&["list"]), Action::List(false));
    assert_eq!(action(&["list", "--json"]), Action::List(true));
    assert_eq!(
        action(&["clear", "5540"]),
        Action::Clear("issue:5540".into())
    );
    assert_eq!(
        action(&["clear", "issue:5540"]),
        Action::Clear("issue:5540".into())
    );
    assert_eq!(action(&["clear", "review"]), Action::Clear("review".into()));
    assert!(parse(&words(&[])).unwrap().is_none());
    assert!(parse(&words(&["list", "--help"])).unwrap().is_none());
}

#[test]
fn the_parser_refuses_a_bad_key_and_bad_words() {
    for bad in [
        &["clear"][..],
        &["clear", "issue:x"],
        &["clear", "1", "2"],
        &["clear", "1", "--json"],
        &["list", "extra"],
        &["remove", "1"],
        &["list", "--force"],
    ] {
        assert!(
            matches!(parse(&words(bad)), Err(CoorError::Usage(_))),
            "{bad:?}"
        );
    }
}

#[test]
fn the_list_has_one_line_for_each_item_and_no_control_character() {
    let answer = json!({"broker_time": 0, "churn": [
        {"key":"issue:5540","cycles":3,"agents":["uma-codex","m3-codex"],"last_ms":1_796_500_020_000_u64,
         "last_reason":"no work","reasons":[{"reason":"no work\u{1b}[2J","count":2},{"reason":"x","count":1}]},
        {"key":"review","cycles":4,"agents":["a"],"last_ms":1_796_500_000_000_u64,"last_reason":null,"reasons":[]}
    ]});
    assert_eq!(
        format_list(&answer).unwrap(),
        "issue:5540 · 3 cycles · uma-codex, m3-codex · last 2026-12-05T19:47:00Z · reasons: no work[2J (2); x (1)\n\
         review · 4 cycles · a · last 2026-12-05T19:46:40Z\n"
    );
    assert_eq!(
        format_list(&json!({"churn": []})).unwrap(),
        "No lease churns.\n"
    );
    for bad in [
        json!({}),
        json!({"churn": [{"key": 1}]}),
        json!({"churn": [{"key":"issue:1","cycles":3,"agents":[1],"last_ms":0}]}),
    ] {
        assert!(
            matches!(format_list(&bad), Err(CoorError::Protocol(_))),
            "{bad}"
        );
    }
}

#[test]
fn the_clear_says_whether_the_box_changed() {
    assert_eq!(
        format_clear("issue:5540", &json!({"key":"issue:5540","cleared":true})).unwrap(),
        "Cleared issue:5540 from the Churning box.\n"
    );
    assert_eq!(
        format_clear("issue:5540", &json!({"key":"issue:5540","cleared":false})).unwrap(),
        "issue:5540 is not in the Churning box. Nothing changed.\n"
    );
    for bad in [json!({}), json!({"cleared": "yes"})] {
        assert!(
            matches!(format_clear("issue:1", &bad), Err(CoorError::Protocol(_))),
            "{bad}"
        );
    }
}
