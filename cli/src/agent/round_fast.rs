//! The fast-failure count of `coor agent run` (NeoTech/agent-swarm#330): after FAST_MAX fast failures in a row the loop writes STOP.

use serde_json::json;

use crate::status;

use super::super::run::Loop;
use super::{FAST_MAX, FAST_SECONDS};

impl Loop<'_> {
    /// Count one fast failure (a session or a round that failed at once).
    /// True when it was the last one allowed: STOP is written.
    pub fn fast_failure(&mut self, detail: &str) -> bool {
        self.fast_failures += 1;
        self.log.line(&format!(
            "fast failure {} of {FAST_MAX}: {detail}",
            self.fast_failures
        ));
        if self.fast_failures < FAST_MAX {
            return false;
        }
        self.fast_failures = 0;
        let why = format!(
            "{FAST_MAX} sessions in a row ended in less than {FAST_SECONDS} s with no RESULT line or failed to start (last: {detail})"
        );
        self.self_stop(&why);
        let text = status::one_line("text", &why).unwrap_or_else(|_| "fast failures".into());
        self.set_status(json!({"state": "stopped", "text": text}));
        true
    }
}
