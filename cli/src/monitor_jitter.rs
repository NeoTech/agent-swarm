//! The reconnect wait of `coor monitor`: add at most 25 % random jitter to the backoff, capped; std::time and getrandom only.

use std::time::Duration;

/// Add at most 25 % to a wait, so that many monitors do not connect at the
/// same moment after a broker restart.
pub(super) fn with_jitter(wait: Duration, max: Duration) -> Duration {
    let mut byte = [0u8; 1];
    match getrandom::fill(&mut byte) {
        Ok(()) => jittered_wait(wait, max, byte[0]),
        Err(_) => wait.min(max),
    }
}

fn jittered_wait(wait: Duration, max: Duration, sample: u8) -> Duration {
    (wait + wait.mul_f64(f64::from(sample) / 1024.0)).min(max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::Timings;

    #[test]
    fn retry_delay_never_exceeds_sixty_seconds_after_jitter() {
        let cap = Timings::default().backoff_max;
        assert_eq!(jittered_wait(Duration::from_secs(55), cap, u8::MAX), cap);
        assert_eq!(jittered_wait(cap, cap, u8::MAX), cap);
        assert!(jittered_wait(Duration::from_secs(1), cap, u8::MAX) > Duration::from_secs(1));
    }
}
