//! Tests of the pace keys of NeoTech/agent-swarm#531 in the config.toml of an agent.
// AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used)]

use super::*;

fn want(margin: Option<f64>, action: Option<PaceAction>) -> PaceWant {
    PaceWant { margin, action }
}

#[test]
fn the_flags_are_checked() {
    for (text, value) in [("10", 10.0), ("0", 0.0), ("2.5", 2.5), ("100", 100.0)] {
        assert_eq!(margin(text).unwrap(), value);
    }
    for bad in ["", "-1", "101", "nan", "inf", "ten", "10%"] {
        assert!(margin(bad).is_err(), "{bad}");
    }
    assert_eq!(action("wait").unwrap(), PaceAction::Wait);
    assert_eq!(action("review-only").unwrap(), PaceAction::ReviewOnly);
    assert!(action("stop").is_err());
}

#[test]
fn a_new_table_is_added_and_the_same_flags_change_nothing() {
    let base = "worker_url = \"u\"\nchannel = \"o/r\"\n";
    let flags = want(Some(10.0), Some(PaceAction::Wait));
    let text = with_pace(base, Tool::Claude, &flags).unwrap().unwrap();
    assert_eq!(
        text,
        format!("{base}\n[preflight.usage.claude]\npace_margin = 10\npace_action = \"wait\"\n")
    );
    assert_eq!(with_pace(&text, Tool::Claude, &flags).unwrap(), None);
    assert_eq!(
        with_pace(&text, Tool::Claude, &PaceWant::default()).unwrap(),
        None
    );
    // Only the action: the margin of the file stays.
    let action = want(None, Some(PaceAction::ReviewOnly));
    let text = with_pace(&text, Tool::Claude, &action).unwrap().unwrap();
    assert!(text.contains("pace_margin = 10\n"), "{text}");
    assert!(text.contains("pace_action = \"review-only\"\n"), "{text}");
    assert_eq!(text.matches(ACTION).count(), 1);
}

#[test]
fn other_keys_comments_and_tools_stay() {
    let old = "channel = \"o/r\"\n\n# my limits\n[preflight]\nmin_free_gb = 5\n\n[preflight.usage.claude]\nwait_percent = 90 # hard\npace_margin = 5\n\n[preflight.usage.codex]\npace_margin = 7\n\n[wrap]\nnudge = false\n";
    let text = with_pace(old, Tool::Claude, &want(Some(12.5), None))
        .unwrap()
        .unwrap();
    // The key is replaced on its own line.
    assert_eq!(
        text,
        old.replace(
            "[preflight.usage.claude]\nwait_percent = 90 # hard\npace_margin = 5\n",
            "[preflight.usage.claude]\nwait_percent = 90 # hard\npace_margin = 12.5\n"
        )
    );
}

#[test]
fn what_coor_cannot_set_is_an_error() {
    let margin = want(Some(10.0), None);
    for old in [
        "not toml [",
        "preflight = { min_free_gb = 5 }\n",
        "[preflight]\nusage = { claude = { pace_margin = 5 } }\n",
        "[preflight.usage]\nclaude = { pace_margin = 5 }\n",
        // The line with the key is a part of a text.
        "[preflight.usage.claude]\nskip = \"\"\"\npace_margin = 3\n\"\"\"\n",
        // A profile that preflight refuses.
        "[preflight.usage.claude]\nwait_percent = 200\n",
    ] {
        assert!(with_pace(old, Tool::Claude, &margin).is_err(), "{old}");
    }
    // An action with no margin turns no check on.
    let action = want(None, Some(PaceAction::Wait));
    let err = with_pace("", Tool::Claude, &action).unwrap_err();
    assert!(err.to_string().contains("needs --pace-margin"), "{err}");
    // Also when the file has that action already.
    let same = "[preflight.usage.claude]\npace_action = \"wait\"\n";
    let err = with_pace(same, Tool::Claude, &action).unwrap_err();
    assert!(err.to_string().contains("needs --pace-margin"), "{err}");
}

#[test]
fn matching_flags_do_not_skip_the_profile_check() {
    // The flags match the file, but preflight refuses the profile.
    let old = "[preflight.usage.claude]\npace_margin = 101\npace_action = \"wait\"\n";
    for flags in [want(None, Some(PaceAction::Wait)), want(Some(101.0), None)] {
        let err = with_pace(old, Tool::Claude, &flags).unwrap_err();
        assert!(err.to_string().contains("[preflight.usage]"), "{err}");
    }
}

#[test]
fn a_header_with_a_comment_is_the_table() {
    let old = "[preflight.usage.claude] # weekly\npace_margin = 5\n";
    let text = with_pace(old, Tool::Claude, &want(Some(10.0), None))
        .unwrap()
        .unwrap();
    assert_eq!(
        text,
        "[preflight.usage.claude] # weekly\npace_margin = 10\n"
    );
}

#[test]
fn the_comment_of_a_replaced_key_stays() {
    let old = "[preflight.usage.claude]\n  pace_margin = 5 # weekly budget\npace_action = \"wait\"# slow\n";
    let flags = want(Some(10.0), Some(PaceAction::ReviewOnly));
    let text = with_pace(old, Tool::Claude, &flags).unwrap().unwrap();
    assert_eq!(
        text,
        "[preflight.usage.claude]\n  pace_margin = 10 # weekly budget\npace_action = \"review-only\" # slow\n"
    );
    // A `#` in a text value is not a comment.
    let old = "[preflight.usage.claude]\npace_action = 'a#b'\npace_margin = 5\n";
    let text = with_pace(old, Tool::Claude, &flags).unwrap().unwrap();
    assert_eq!(
        text,
        "[preflight.usage.claude]\npace_action = \"review-only\"\npace_margin = 10\n"
    );
}
