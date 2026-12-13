//! End-to-end test of the input field rules of `coor wrap` (NeoTech/agent-swarm#451, #483): dim text of the user in the field of a tool whose profile has no `dim_is_suggestion`, with the fake tool of pty_tests.rs (Unix only, no network; ECMA-48 SGR 2).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::classify::Action;
use super::feed::Feed;
use super::pty_tests::{dir, direct, lines, start_as, Notes};
use super::screen::Profile;

#[test]
fn nothing_is_typed_into_a_field_with_dim_text_of_the_user() {
    // The screen of #451: the field holds text that the tool draws dim, and
    // the cursor is at its end. Before the fix coor typed and sent Enter.
    // A profile without `dim_is_suggestion` (#483): dim text is text.
    let profile = Profile::built_in("claude").map(|p| Profile {
        dim_is_suggestion: false,
        ..p
    });
    let dir = dir("dim");
    let notes = Notes::default();
    let (feed, _keys, handle) = start_as(&dir.0, "dim", Arc::clone(&notes), 120, profile);
    feed.send(Feed::Action(Action::Nudge)).unwrap();
    feed.send(direct("quit")).unwrap();
    // Many times the delivery timings: a typed line would be in the file.
    let deadline = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < deadline && lines(&dir.0).is_empty() {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(lines(&dir.0).is_empty(), "{:?}", lines(&dir.0));
    assert!(notes.lock().unwrap().is_empty(), "{:?}", notes.lock());
    // The end of the test ends the tool with a signal: exit code 1.
    std::fs::write(dir.0.join("stop"), "").unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!(outcome.code, 1);
    assert_eq!(outcome.waiting, 2, "the nudge and the direct line wait");
}
