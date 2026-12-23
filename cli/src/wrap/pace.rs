//! The bounds of the nudge of `coor wrap` that goes into a tool that writes to the screen (NeoTech/agent-swarm#486): a gap that doubles after such a nudge, and the queued-line hint that holds a nudge; the reasons are in docs/decisions/486-wrap-nudge-bounds.md.

use std::time::{Duration, Instant};

use super::screen;

/// The dim hint of Claude Code 2.1.346 while a typed line waits in its queue
/// (recorded for #464). The built-in `claude` profile has it in `hint`.
pub const QUEUED_HINT: &str = "Press up to edit queued messages";

/// The longest gap is this many times the base gap (60 s: 10 minutes).
pub const MAX_FACTOR: u32 = 10;

/// The gap between two nudges.
#[derive(Debug, Clone)]
pub struct Pace {
    base: Duration,
    gap: Duration,
    last: Option<Instant>,
}

impl Pace {
    pub fn new(base: Duration) -> Pace {
        Pace {
            base,
            gap: base,
            last: None,
        }
    }

    /// True when a nudge can go now. `quiet`: the tool wrote nothing for
    /// the quiet time; such a tool needs only the base gap. A key of the
    /// user after the last nudge sets the gap back to the base gap: a person
    /// works with the session.
    pub fn ready(&mut self, now: Instant, keys_idle: Duration, quiet: bool) -> bool {
        let Some(last) = self.last else {
            return true;
        };
        let since = now.saturating_duration_since(last);
        if keys_idle < since {
            self.gap = self.base;
        }
        since >= if quiet { self.base } else { self.gap }
    }

    /// A nudge was typed now. `busy`: the tool wrote to the screen in the
    /// quiet time (the nudge went by the `quiet_limit` rule), so the nudge
    /// can wait in the queue of the tool or start a turn. Then the next gap doubles, up to [`MAX_FACTOR`] times the base
    /// gap. A nudge into a quiet tool sets the base gap again.
    pub fn typed(&mut self, now: Instant, busy: bool) {
        self.gap = if busy {
            (self.gap * 2).min(self.base * MAX_FACTOR)
        } else {
            self.base
        };
        self.last = Some(now);
    }

    /// The gap to the next nudge.
    pub fn gap(&self) -> Duration {
        self.gap
    }
}

/// True when the field text (`screen::read`, with no whitespace) has the
/// queued-line hint: a line of coor or of the user waits in the queue of the
/// tool, and the tool gives it to the model at its next step.
pub fn queued(field_text: &str, hint: Option<&str>) -> bool {
    hint.is_some_and(|hint| field_text.contains(&screen::visible(hint)))
}

/// The queued-line hint of a profile: [`QUEUED_HINT`] when its `hint` list
/// has it.
pub fn queued_hint(profile: Option<&screen::Profile>) -> Option<String> {
    let known = screen::visible(QUEUED_HINT);
    profile?
        .hint
        .iter()
        .find(|hint| screen::visible(hint) == known)
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1;

    fn secs(start: Instant, n: u64) -> Instant {
        start + Duration::from_secs(n)
    }

    const IDLE_KEYS: Duration = Duration::from_secs(100_000);

    #[test]
    fn the_gap_doubles_after_busy_nudges_up_to_ten_times() {
        let (mut pace, t0) = (Pace::new(Duration::from_secs(60)), Instant::now());
        assert!(pace.ready(t0, IDLE_KEYS, false));
        let mut at = 0;
        for want in [120, 240, 480, 600, 600] {
            pace.typed(secs(t0, at), true);
            assert_eq!(pace.gap(), Duration::from_secs(want));
            assert!(
                !pace.ready(secs(t0, at + want - S), IDLE_KEYS, false),
                "{want}"
            );
            assert!(pace.ready(secs(t0, at + want), IDLE_KEYS, false), "{want}");
            at += want;
        }
        // A nudge into a quiet tool: the base gap again.
        pace.typed(secs(t0, at), false);
        assert_eq!(pace.gap(), Duration::from_secs(60));
    }

    #[test]
    fn a_key_after_the_nudge_sets_the_base_gap() {
        let (mut pace, t0) = (Pace::new(Duration::from_secs(60)), Instant::now());
        pace.typed(t0, true);
        pace.typed(secs(t0, 120), true);
        assert_eq!(pace.gap(), Duration::from_secs(240));
        // A key 10 s after the second nudge.
        let keys = Duration::from_secs(50);
        assert!(pace.ready(secs(t0, 180), keys, false));
        assert_eq!(pace.gap(), Duration::from_secs(60));
    }

    #[test]
    fn a_quiet_tool_needs_only_the_base_gap() {
        let (mut pace, t0) = (Pace::new(Duration::from_secs(60)), Instant::now());
        pace.typed(t0, true);
        assert_eq!(pace.gap(), Duration::from_secs(120));
        assert!(!pace.ready(secs(t0, 60), IDLE_KEYS, false));
        assert!(pace.ready(secs(t0, 60), IDLE_KEYS, true));
        assert!(!pace.ready(secs(t0, 59), IDLE_KEYS, true));
    }

    #[test]
    fn the_queued_hint_of_the_built_in_profile() {
        let claude = screen::Profile::built_in("claude");
        let hint = queued_hint(claude.as_ref());
        assert_eq!(hint.as_deref(), Some(QUEUED_HINT));
        assert!(queued("Pressuptoeditqueuedmessages", hint.as_deref()));
        assert!(!queued("Try\"fixit\"", hint.as_deref()));
        assert!(!queued("Pressuptoeditqueuedmessages", None));
        let mut other = claude.unwrap();
        other.hint = vec!["Ask *".into()];
        assert_eq!(queued_hint(Some(&other)), None);
    }
}
