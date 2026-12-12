//! The `used-lines` usage output of `coor preflight --tool` (NeoTech/agent-swarm#286, #435): read each known line, judge what can be read, and report *usage unknown* for a layout that coor cannot read; format in docs/protocol.md, section 25.

use jiff::Timestamp;
use serde::Deserialize;

use crate::preflight::{combine, Level, Outcome};
use crate::preflight_checks::Check;
use crate::preflight_tool::Profile;
use crate::preflight_usage::{judge, parse_claude_reset, Reading};

/// What an output without a known layout gives (#435).
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum UnknownAction {
    /// Continue: the usage check does not lower `READY full`.
    #[default]
    Full,
    /// `READY review-only`.
    ReviewOnly,
    /// `WAIT` with the retry of the profile.
    Wait,
}

/// The lines that coor could read, and why a part of the usage is unknown.
#[derive(Debug, Clone, PartialEq)]
pub struct UsedLines {
    pub readings: Vec<Reading>,
    pub unknown: Option<String>,
}

/// The number before `%` at the end of `text` (`13` in `[███ ] 13`). A number
/// over 100 is a full limit, so it counts as 100.
fn trailing_number(text: &str) -> Option<f64> {
    let start = text
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_ascii_digit() || *c == '.')
        .last()?
        .0;
    text[start..].parse().ok().map(|n: f64| n.min(100.0))
}

fn names_week(text: &str) -> bool {
    text.to_ascii_lowercase().contains("week")
}

/// Read each line `<label>: <n>% used · resets <time>` whose label starts
/// with one of `limits` (any case). The lines differ between logins: claude
/// prints no session line without an active 5-hour window, and a Team seat
/// has no `Current week (all models)` line. The usage is unknown when no line
/// matches, when a matched line has no used percent, and when `limits` names
/// a week but no week line can be read.
pub fn read_used_lines(text: &str, limits: &[String], now: Timestamp) -> UsedLines {
    let (mut readings, mut unread) = (Vec::new(), None);
    for line in text.lines() {
        let Some((label, rest)) = line.trim().split_once(':') else {
            continue;
        };
        let label = label.trim();
        let lower = label.to_ascii_lowercase();
        if !limits
            .iter()
            .any(|limit| lower.starts_with(&limit.to_ascii_lowercase()))
        {
            continue;
        }
        let Some((used, after)) = rest
            .split_once("% used")
            .and_then(|(number, after)| Some((trailing_number(number.trim_end())?, after)))
        else {
            unread.get_or_insert_with(|| format!("no used percent for '{label}'"));
            continue;
        };
        let reset = after
            .to_ascii_lowercase()
            .find("resets")
            .and_then(|at| parse_claude_reset(&after[at + "resets".len()..], now));
        readings.push(Reading {
            label: label.to_string(),
            used,
            reset,
        });
    }
    let unknown = unread.or_else(|| {
        if readings.is_empty() {
            Some("no used percent line".to_string())
        } else if limits.iter().any(|l| names_week(l))
            && !readings.iter().any(|r| names_week(&r.label))
        {
            Some("no week line".to_string())
        } else {
            None
        }
    });
    UsedLines { readings, unknown }
}

/// Judge a `used-lines` output. Each line that coor can read counts, also when
/// another part is unknown. A missing `required` label is an error (a WAIT).
pub fn check_used_lines(
    text: &str,
    profile: &Profile,
    now: Timestamp,
) -> Result<(Check, Vec<Reading>), String> {
    let UsedLines { readings, unknown } = read_used_lines(text, &profile.limits, now);
    if let Some(missing) = profile
        .required
        .iter()
        .find(|r| !readings.iter().any(|x| x.label == **r))
    {
        return Err(format!("no match for '{missing}'"));
    }
    let mut check = judge(&readings, profile, now);
    if let Some(why) = unknown {
        let why = format!("usage unknown: {why}");
        let action = match profile.unknown_action {
            UnknownAction::Full => Outcome::Ready(Level::Full),
            UnknownAction::ReviewOnly => Outcome::Ready(Level::ReviewOnly),
            UnknownAction::Wait => Outcome::wait(&why, Some(profile.retry)),
        };
        check.outcome = combine(&[check.outcome, action]);
        check.detail = if check.detail.is_empty() {
            why
        } else {
            format!("{}; {why}", check.detail)
        };
    }
    Ok((check, readings))
}
