//! The session clock of `coor agent run` (NeoTech/agent-swarm#576). The prompt read is not part of the session time.

use super::FAST_SECONDS;

/// The seconds of one session. `opened` is the time before the prompt read.
/// The duration starts at `tool_start`. When `tool_start` is before `opened`,
/// the clock uses `opened`: a clock step back must not make the session look shorter.
pub(super) fn session_seconds(opened: i64, tool_start: i64, ended: i64) -> i64 {
    let start = if tool_start >= opened {
        tool_start
    } else {
        opened
    };
    ended.saturating_sub(start)
}

/// True when the session is a fast failure: short, no RESULT line, and not a timeout.
pub(super) fn fast_session(seconds: i64, has_result: bool, timed_out: bool) -> bool {
    seconds < FAST_SECONDS && !has_result && !timed_out
}

#[cfg(test)]
mod tests {
    use super::super::FAST_SECONDS;
    use super::{fast_session, session_seconds};

    #[test]
    fn a_slow_prompt_then_a_fast_crash_is_a_fast_failure() {
        let opened = 1_700_000_000;
        let tool_start = opened + 100;
        let ended = tool_start + 1;
        let seconds = session_seconds(opened, tool_start, ended);
        assert_eq!(seconds, 1);
        assert!(fast_session(seconds, false, false));
        let old = ended - opened;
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
    fn a_clock_that_steps_back_uses_the_open_time() {
        assert_eq!(session_seconds(100, 90, 101), 1);
    }

    /// `Loop::round` must call the clock. A helper that the round does not call
    /// would stay green after a revert of the fix.
    #[test]
    fn the_round_starts_the_clock_when_the_tool_starts() {
        let src = include_str!("round.rs");
        let tool = src.find("let tool_start = now()").expect("tool clock");
        let run = src.find("session::run(").expect("tool run");
        let seconds = src
            .find("clock::session_seconds(opened, tool_start")
            .expect("seconds");
        assert!(tool < run && run < seconds, "{tool} {run} {seconds}");
    }
}
