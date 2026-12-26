//! Many short sessions in a row that end with `RESULT: STOPPED` (NeoTech/agent-swarm#682): `coor agent run` waits longer before each next one, shows the reason in its status, and sends one line to the coordinator of the channel.

use crate::lease_release;
use crate::message;
use crate::status;

use super::super::run::Loop;
use super::FAST_SECONDS;

/// After this number of short STOPPED sessions in a row the wait grows.
const STOPS_MAX: u32 = 5;
/// The longest wait between two sessions, in seconds.
const LONGEST_SLEEP: u64 = 3600;
/// The lease of the coordinator of a channel.
const COORDINATOR: &str = "coordinator:main";

/// The count after one more session: a session that is not short, or that has
/// a different result, starts it again.
fn count_after(count: u32, seconds: i64, result: Option<&str>) -> u32 {
    let stopped = result.is_some_and(|r| r.starts_with("RESULT: STOPPED"));
    if stopped && seconds < FAST_SECONDS {
        count.saturating_add(1)
    } else {
        0
    }
}

/// The sleep after `count` short STOPPED sessions: from [`STOPS_MAX`] on it is
/// two times longer after each one, up to one hour. It is never shorter than
/// the sleep of agent.env.
fn longer_sleep(count: u32, sleep: u64) -> u64 {
    let Some(more) = count.checked_sub(STOPS_MAX) else {
        return sleep;
    };
    let factor = 2u64.checked_pow(more.saturating_add(1)).unwrap_or(u64::MAX);
    sleep.saturating_mul(factor).min(LONGEST_SLEEP).max(sleep)
}

impl Loop<'_> {
    /// Count a session. The answer is the sleep after it, and the status text
    /// when the wait is longer than usual.
    pub(super) fn after_stops(
        &mut self,
        seconds: i64,
        result: Option<&str>,
        sleep: u64,
    ) -> (u64, Option<String>) {
        self.short_stops = count_after(self.short_stops, seconds, result);
        let count = self.short_stops;
        if count < STOPS_MAX {
            return (sleep, None);
        }
        let sleep = longer_sleep(count, sleep);
        let last = result.unwrap_or_default();
        let why = format!(
            "{count} sessions in a row stopped in less than {FAST_SECONDS} s with no work (last: {last})"
        );
        self.log.line(&format!("{why}: next session in {sleep} s"));
        if count == STOPS_MAX {
            self.tell_coordinator(&format!("STATUS: {why}"));
        }
        let text = status::one_line("text", &why).unwrap_or_else(|_| "short sessions".into());
        (sleep, Some(text))
    }

    /// Send one line to the holder of `coordinator:main`. A failure is a log
    /// line: the status of the agent shows the reason too.
    fn tell_coordinator(&self, line: &str) {
        let leases = match lease_release::listed(&self.client) {
            Ok(leases) => leases,
            Err(err) => {
                self.log
                    .line(&format!("cannot find the coordinator: {err}"));
                return;
            }
        };
        let Some(lease) = leases.iter().find(|lease| lease.key == COORDINATOR) else {
            self.log
                .line("no agent holds coordinator:main: no line sent");
            return;
        };
        let sent = message::new_nonce().map_err(|err| err.to_string());
        let sent = sent.and_then(|nonce| {
            self.client
                .post_message(&lease.holder, line, &nonce, false)
                .map_err(|err| err.to_string())
        });
        self.log.line(&match sent {
            Ok(_) => format!("told the coordinator {}", lease.holder),
            Err(err) => format!("cannot tell the coordinator {}: {err}", lease.holder),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{count_after, longer_sleep, FAST_SECONDS, LONGEST_SLEEP};

    #[test]
    fn only_short_stopped_sessions_in_a_row_count() {
        let stopped = Some("RESULT: STOPPED sandbox");
        assert_eq!(count_after(0, 15, stopped), 1);
        assert_eq!(count_after(4, FAST_SECONDS - 1, stopped), 5);
        assert_eq!(count_after(4, FAST_SECONDS, stopped), 0);
        assert_eq!(count_after(4, 15, Some("RESULT: IDLE no work")), 0);
        assert_eq!(count_after(4, 15, Some("RESULT: DONE #1")), 0);
        assert_eq!(count_after(4, 15, None), 0);
        assert_eq!(count_after(u32::MAX, 15, stopped), u32::MAX);
    }

    #[test]
    fn the_wait_grows_after_five_stops_up_to_one_hour() {
        for count in 0..5 {
            assert_eq!(longer_sleep(count, 300), 300);
        }
        let waits: Vec<u64> = (5..10).map(|count| longer_sleep(count, 300)).collect();
        assert_eq!(waits, [600, 1200, 2400, LONGEST_SLEEP, LONGEST_SLEEP]);
        assert_eq!(longer_sleep(u32::MAX, 300), LONGEST_SLEEP);
        // A longer sleep of agent.env stays.
        assert_eq!(longer_sleep(7, 7200), 7200);
    }
}
