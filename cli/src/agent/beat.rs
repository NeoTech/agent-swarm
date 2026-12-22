//! The session status beat of `coor agent run` (NeoTech/agent-swarm#357): the `session` status goes again at a fixed interval while a session runs, well inside the 4-hour stale limit of docs/protocol.md.

use std::time::{Duration, Instant};

use serde_json::Value;

use super::env_file::valid_limit;
use super::run::Loop;

/// The default interval of the beat (`SESSION_BEAT_S` not set).
pub const DEFAULT: Duration = Duration::from_secs(15 * 60);
/// The longest interval: a larger `SESSION_BEAT_S` gets this value, so the
/// status cannot go stale (4 hours) between two sends.
pub const MAX: Duration = Duration::from_secs(60 * 60);

/// The interval from the `SESSION_BEAT_S` value of agent.env: a whole
/// number of seconds above 0, at most `MAX`. A bad or missing value gives
/// `DEFAULT`.
pub fn interval(value: Option<&str>) -> Duration {
    value
        .filter(|v| valid_limit(v))
        .and_then(|v| v.parse::<u64>().ok())
        .map_or(DEFAULT, |s| Duration::from_secs(s).min(MAX))
}

/// The status of one running session and the time of its last send.
#[derive(Debug, Clone)]
pub struct Beat {
    body: Value,
    last: Instant,
    every: Duration,
}

impl Beat {
    /// A beat whose first send was at `sent` (sent or not: the status of the
    /// start goes before the beat is made).
    pub fn new(body: Value, sent: Instant, every: Duration) -> Beat {
        Beat {
            body,
            last: sent,
            every,
        }
    }

    /// The body to send at `now`, or `None` before the interval. A returned
    /// body counts as sent at `now`: a send that fails is tried again one
    /// interval later, not at each tick.
    pub fn due(&mut self, now: Instant) -> Option<Value> {
        if now.saturating_duration_since(self.last) < self.every {
            return None;
        }
        self.last = now;
        Some(self.body.clone())
    }
}

impl Loop<'_> {
    /// Send the session status again when its interval passed since the last send (#357).
    pub fn beat_session(&mut self) {
        if let Some(body) = self
            .session_beat
            .as_mut()
            .and_then(|b| b.due(Instant::now()))
        {
            self.set_status(body);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_interval_comes_from_agent_env_with_a_default_and_a_cap() {
        assert_eq!(interval(None), DEFAULT);
        assert_eq!(interval(Some("")), DEFAULT);
        assert_eq!(interval(Some("0")), DEFAULT);
        assert_eq!(interval(Some("-5")), DEFAULT);
        assert_eq!(interval(Some("ten")), DEFAULT);
        assert_eq!(interval(Some("1")), Duration::from_secs(1));
        assert_eq!(interval(Some("600")), Duration::from_secs(600));
        assert_eq!(interval(Some("999999999")), MAX);
        // Four beats fit in the 4-hour stale limit of the broker.
        assert!(MAX * 4 <= Duration::from_secs(4 * 60 * 60));
        assert!(DEFAULT < MAX);
    }

    #[test]
    fn the_beat_sends_at_the_interval_and_counts_from_the_last_send() {
        let body = json!({"state": "session", "text": "session x (claude)"});
        let start = Instant::now();
        let every = Duration::from_secs(900);
        let mut beat = Beat::new(body.clone(), start, every);
        assert_eq!(beat.due(start), None);
        assert_eq!(beat.due(start + every - Duration::from_secs(1)), None);
        assert_eq!(beat.due(start + every), Some(body.clone()));
        // The time resets after a send, also after a send that failed.
        assert_eq!(beat.due(start + every + Duration::from_secs(1)), None);
        assert_eq!(beat.due(start + every * 2 - Duration::from_secs(1)), None);
        assert_eq!(beat.due(start + every * 2), Some(body.clone()));
        // A late tick sends once, then waits a full interval again.
        let late = start + every * 5;
        assert_eq!(beat.due(late), Some(body));
        assert_eq!(beat.due(late + every - Duration::from_secs(1)), None);
    }
}
