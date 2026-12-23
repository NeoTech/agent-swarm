//! The pace check of `coor preflight --tool` (NeoTech/agent-swarm#385): a weekly limit used faster than the share of the week that has passed; format in docs/protocol.md, section 25.

use jiff::Timestamp;
use serde::Deserialize;

use crate::preflight::{Level, Outcome, MAX_RETRY};
use crate::preflight_checks::Check;
use crate::preflight_tool::Profile;
use crate::preflight_usage::Reading;

/// The length of a weekly limit window: 168 hours.
pub const WEEK_SECONDS: i64 = 7 * 86_400;

/// What a reading over the pace line gives.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum PaceAction {
    /// `READY review-only`.
    #[default]
    ReviewOnly,
    /// `WAIT` until the line reaches `used - margin`.
    Wait,
}

/// One weekly limit over its pace line.
#[derive(Debug, Clone, PartialEq)]
pub struct Pace {
    pub label: String,
    pub used: f64,
    /// Percent of the week that has passed.
    pub line: f64,
    pub margin: f64,
    /// Seconds until the line reaches `used - margin`, 1 to [`MAX_RETRY`].
    pub retry: u64,
}

impl Pace {
    /// The reason text: `pace: claude Current week (all models) 58% used, 26% of the week gone (margin 10)`.
    pub fn reason(&self, tool: &str) -> String {
        format!(
            "pace: {tool} {} {}% used, {}% of the week gone (margin {})",
            self.label,
            whole_or_tenth(self.used),
            self.line.floor(),
            whole_or_tenth(self.margin)
        )
    }
}

fn whole_or_tenth(n: f64) -> String {
    if n.fract() == 0.0 {
        format!("{n:.0}")
    } else {
        format!("{n:.1}")
    }
}

/// Seconds into the week of a weekly limit: `None` when the label does not
/// name a week or the reset is not in the next 168 hours (no pace check).
fn elapsed(reading: &Reading, now: Timestamp) -> Option<i64> {
    if !reading.label.to_ascii_lowercase().contains("week") {
        return None;
    }
    let to_reset = reading.reset?.as_second() - now.as_second();
    (to_reset > 0 && to_reset <= WEEK_SECONDS).then_some(WEEK_SECONDS - to_reset)
}

/// The pace line of a reading: `100 * (168 h - hours to reset) / 168 h`.
pub fn pace_line(reading: &Reading, now: Timestamp) -> Option<f64> {
    elapsed(reading, now).map(|s| 100.0 * s as f64 / WEEK_SECONDS as f64)
}

/// The weekly limit furthest over `line + margin`, or `None` when each one
/// is at or under it. A reading with no reset time is not checked.
pub fn over_pace(readings: &[Reading], margin: f64, now: Timestamp) -> Option<Pace> {
    readings
        .iter()
        .filter_map(|r| {
            let gone = elapsed(r, now)?;
            let line = 100.0 * gone as f64 / WEEK_SECONDS as f64;
            if r.used <= line + margin {
                return None;
            }
            // The line reaches `used - margin` at this second of the week.
            let target = (r.used - margin) / 100.0 * WEEK_SECONDS as f64;
            let retry = (target - gone as f64).ceil().clamp(1.0, MAX_RETRY as f64) as u64;
            Some(Pace {
                label: r.label.clone(),
                used: r.used,
                line,
                margin,
                retry,
            })
        })
        .max_by(|a, b| (a.used - a.line).total_cmp(&(b.used - b.line)))
}

/// The pace result of `judge` after the hard limits: `None` without a
/// `pace_margin` or with each weekly limit at or under its line.
pub fn pace_check(
    readings: &[Reading],
    profile: &Profile,
    now: Timestamp,
    detail: &str,
) -> Option<Check> {
    let pace = over_pace(readings, profile.pace_margin?, now)?;
    let reason = pace.reason(profile.tool.name());
    Some(match profile.pace_action {
        PaceAction::Wait => Check {
            name: "usage".into(),
            outcome: Outcome::wait(&reason, Some(pace.retry)),
            detail: detail.to_string(),
            no_session_yet: false,
        },
        PaceAction::ReviewOnly => Check {
            name: "usage".into(),
            outcome: Outcome::Ready(Level::ReviewOnly),
            detail: format!("{detail}; {reason}"),
            no_session_yet: false,
        },
    })
}
