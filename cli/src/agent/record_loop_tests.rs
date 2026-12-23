//! Tests of the record step of the loop (#623): the public reason and one owed release for each thread.

use super::*;

#[test]
fn the_reason_is_a_fixed_text_with_no_path_or_pause_text() {
    let pause = "the PAUSE file: pacer: hour budget used (/home/x/agents/w1/PAUSE)";
    for (pause, when, text) in [
        (
            Some(pause),
            "at the pause",
            "the PAUSE file of the agent, for example a budget stop",
        ),
        (
            Some("the STOP file /x/STOP"),
            "at the pause",
            "the STOP file of the agent",
        ),
        (Some("HOLD from coordinator"), "after the session", "a HOLD"),
        (None, "after the session", "session ended"),
        (None, "at the end of the loop", "the loop ended"),
    ] {
        assert_eq!(reason(pause, when), text);
    }
}

#[test]
fn the_keys_owe_one_release_for_each_thread() {
    let keys = ["issue:7", "file:pr/7", "review", "file:a.md", "issue:9"].map(String::from);
    let threads = threads(&keys);
    assert_eq!(threads, [(7, &keys[0]), (9, &keys[4])]);
}
