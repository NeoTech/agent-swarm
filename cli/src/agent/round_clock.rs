//! The session clock of `coor agent run` (NeoTech/agent-swarm#576). The prompt read is not part of the session time.

use std::time::Instant;

use super::FAST_SECONDS;

/// The seconds of one session, from the start of the tool to its end. Both
/// times are monotonic: a step of the wall clock (back or forward) does not
/// change the length (review 5 of PR #580). The prompt read is not part of it.
pub(super) fn session_seconds(tool_start: Instant, ended: Instant) -> i64 {
    let elapsed = ended.saturating_duration_since(tool_start).as_secs();
    i64::try_from(elapsed).unwrap_or(i64::MAX)
}

/// True when the session is a fast failure: short, no RESULT line, and not a timeout.
pub(super) fn fast_session(seconds: i64, has_result: bool, timed_out: bool) -> bool {
    seconds < FAST_SECONDS && !has_result && !timed_out
}

#[cfg(test)]
mod tests {
    use super::super::FAST_SECONDS;
    use super::{fast_session, session_seconds};
    use std::time::{Duration, Instant};

    #[test]
    fn a_slow_prompt_then_a_fast_crash_is_a_fast_failure() {
        let opened = Instant::now();
        let tool_start = opened + Duration::from_secs(100);
        let ended = tool_start + Duration::from_secs(1);
        let seconds = session_seconds(tool_start, ended);
        assert_eq!(seconds, 1);
        assert!(fast_session(seconds, false, false));
        let old = session_seconds(opened, ended);
        assert!(old >= FAST_SECONDS);
        assert!(!fast_session(old, false, false));
    }

    #[test]
    fn a_result_or_a_timeout_is_not_a_fast_failure() {
        assert!(!fast_session(1, true, false));
        assert!(!fast_session(1, false, true));
        assert!(fast_session(FAST_SECONDS - 1, false, false));
        assert!(!fast_session(FAST_SECONDS, false, false));
    }

    #[test]
    fn an_end_before_the_start_is_zero_seconds() {
        let start = Instant::now() + Duration::from_secs(10);
        assert_eq!(session_seconds(start, start - Duration::from_secs(5)), 0);
    }

    /// `Loop::round` must call the clock. A helper that the round does not call
    /// would stay green after a revert of the fix.
    #[test]
    fn the_round_starts_the_clock_when_the_tool_starts() {
        let src = include_str!("round.rs");
        // Review 5 of PR #580: the session time is monotonic. A wall-clock
        // step back made a 95 s session look like a fast failure of 75 s.
        let tool = src
            .find("let tool_start = Instant::now()")
            .expect("tool clock");
        let run = src.find("session::run(").expect("tool run");
        let seconds = src
            .find("clock::session_seconds(tool_start, Instant::now())")
            .expect("seconds");
        assert!(tool < run && run < seconds, "{tool} {run} {seconds}");
    }
}
