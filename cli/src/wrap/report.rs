//! The lines that `coor wrap` writes to stderr and to its log at the start and at the end (NeoTech/agent-swarm#446, #477, #480): the quiet rule, the channel delivery, the end of the monitor and the lines that were not sent.

use std::path::Path;
use std::time::Duration;

use super::pty;

/// The part of the start line that tells the quiet limit (#477).
pub fn quiet_rule(limit: Option<Duration>) -> String {
    match limit {
        Some(limit) if limit.is_zero() => "types a nudge like a direct message".into(),
        Some(limit) => format!("waits at most {} s for a quiet tool", limit.as_secs()),
        None => "waits for a quiet tool with no limit".into(),
    }
}

/// The parts of the start line of `coor wrap`.
pub struct Start<'a> {
    pub log: &'a str,
    /// The tool profile, or the line that nothing is typed.
    pub typing: &'a str,
    pub senders: usize,
    /// `typed during a turn` or `held during a turn` (#464).
    pub busy: &'a str,
    /// The part of [`quiet_rule`].
    pub quiet: &'a str,
    /// The channel delivery with its `channel_wait` (#480), or typed input.
    pub channel: Option<Duration>,
}

/// The start line of `coor wrap`. With channel delivery it names the
/// server, the wait for it and the fall-back to typed input (#480).
pub fn start_line(start: &Start) -> String {
    let Start {
        log,
        typing,
        senders,
        busy,
        quiet,
        channel,
    } = start;
    match channel {
        None => format!(
            "coor wrap: log {log} · {typing} · {senders} direct sender(s), {busy} · {quiet}"
        ),
        Some(wait) => format!(
            "coor wrap: log {log} · {typing} · {senders} direct sender(s) · channel delivery: \
             the coor channel server sends each line as a channel event and nothing is typed · \
             coor waits {} s for a ready server, then types the lines (fall-back: {busy} · {quiet})",
            wait.as_secs()
        ),
    }
}

/// The start line of the channel delivery (#480): the config and the dialog.
pub fn channel_line(config: &Path, wait: Duration) -> String {
    format!(
        "coor wrap: channel delivery · MCP config {} · claude shows a warning dialog for \
         development channels: accept it within {} s, else coor types the lines",
        config.display(),
        wait.as_secs()
    )
}

/// The stderr lines after the end of the program: a monitor that ended, and
/// the lines that were not typed or got no Enter.
pub fn end_lines(outcome: &pty::Outcome, log: &str) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(why) = &outcome.monitor_ended {
        let why: String = why
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        lines.push(format!("coor wrap: the monitor ended: {why}"));
    }
    let (waiting, no_enter) = (outcome.waiting, outcome.no_enter);
    if waiting + no_enter > 0 {
        lines.push(format!(
            "coor wrap: {} line(s) were not sent to the program: {waiting} not typed, \
             {no_enter} typed with no Enter. The messages are in the log {log}",
            waiting + no_enter
        ));
    }
    lines
}
