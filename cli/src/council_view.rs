//! The text of `coor council status` and the roster of a seek from the presence route (NeoTech/agent-swarm#413; presence fields of docs/protocol.md as `coor who` reads them).

use serde_json::Value;

use crate::council_state::{Council, End, ROUND_SECS};
use crate::merge_audit::format_time;
use crate::message;

/// The live agents of the presence answer that can answer a council: no
/// `gone` stream, and no reader, bridge or console role.
pub(super) fn roster(answer: &Value) -> Vec<String> {
    let mut names: Vec<String> = answer["streams"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| {
            let gone = s["state"] == "gone" || (s["state"].is_null() && s["stale"] == true);
            !gone && !matches!(s["role"].as_str(), Some("reader" | "bridge" | "console"))
        })
        .filter_map(|s| s["agent_id"].as_str())
        .filter(|name| message::is_agent_id(name))
        .map(str::to_string)
        .collect();
    names.sort();
    names.dedup();
    names
}

/// How the council ended, or why it is not open.
pub(super) fn end_text(council: &Council) -> String {
    match &council.end {
        Some(End::Settled { round, option }) => format!("settled in R{round}: {option}"),
        Some(End::Unsettled { round, text }) => format!("unsettled after R{round}: {text}"),
        Some(End::Closed { by }) => format!("closed by {by}"),
        None => "no line for 2 hours (timeout)".into(),
    }
}

/// The agents that the round waits for, or the time limit when the seek has no roster.
pub(super) fn waiting_text(council: &Council) -> String {
    match &council.roster {
        None => "the 10-minute limit (the seek has no WHO line)".into(),
        Some(_) => {
            let waiting = council.waiting();
            if waiting.is_empty() {
                "nobody".into()
            } else {
                waiting.join(", ")
            }
        }
    }
}

/// The text of `coor council status`.
pub(super) fn status(council: &Council, now: i64) -> String {
    let mut text = format!(
        "council {} of {}\nquestion: {}\noptions: {}\n",
        council.id,
        council.seeker,
        council.question,
        council.options.join("; ")
    );
    let state = if council.is_open(now) {
        "open".to_string()
    } else {
        format!("ended: {}", end_text(council))
    };
    text.push_str(&format!(
        "state: {state}\nround: R{} of {} (started {}, ends at {} at the latest, or when each agent of the roster replied)\n",
        council.round,
        council.max_rounds,
        format_time(council.round_start),
        format_time(council.round_start + ROUND_SECS)
    ));
    match &council.roster {
        Some(names) if names.is_empty() => text.push_str("roster: none\n"),
        Some(names) => text.push_str(&format!("roster: {}\n", names.join(" "))),
        None => text.push_str("roster: unknown (no WHO line)\n"),
    }
    text.push_str(&format!("replies R{}:\n", council.round));
    let mut any = false;
    for answer in council.answers_of(council.round) {
        any = true;
        let option = answer
            .option
            .as_deref()
            .map(|o| format!(" {o}"))
            .unwrap_or_default();
        let why = if answer.text.is_empty() {
            String::new()
        } else {
            format!(": {}", answer.text)
        };
        text.push_str(&format!(
            "  {} {}{option}{why}\n",
            answer.from,
            answer.vote.word()
        ));
    }
    if !any {
        text.push_str("  none\n");
    }
    text.push_str(&format!("not replied: {}\n", waiting_text(council)));
    text.push_str(&format!("open objections: {}\n", council.objection_list()));
    text.push_str(&format!("tally: {}\n", council.tally()));
    let outcome = council.outcome();
    let settled = match (&council.end, &outcome) {
        (Some(End::Settled { option, .. }), _) => format!("yes: {option}"),
        (Some(_), _) => "no".into(),
        (None, crate::council_state::Outcome::Settled(option)) if council.round_ended(now) => {
            format!("ready: {option} (the seeker runs coor council settle)")
        }
        (None, crate::council_state::Outcome::Settled(option)) => {
            format!("not yet: {option} leads; the round has not ended")
        }
        (None, other) => format!("no: {}", other.reason()),
    };
    text.push_str(&format!("settled: {settled}\n"));
    text
}
