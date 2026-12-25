//! The text of `coor council status` and the roster of a seek from the presence route (NeoTech/agent-swarm#413; presence fields of docs/protocol.md as `coor who` reads them).

use serde_json::Value;

use crate::council_state::{Answer, Council, End};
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
        Some(End::Settled { round, option }) => match &council.stopped {
            None => format!("settled in R{round}: {option}"),
            Some(by) => format!("settled in R{round}: {option}; then stopped by {by}"),
        },
        Some(End::Unsettled { round, text }) => format!("unsettled after R{round}: {text}"),
        Some(End::Closed { by }) => format!("closed by {by}"),
        None => format!("no line for {} minutes (timeout)", council.idle_secs() / 60),
    }
}

/// The agents that the round waits for, or the time limit when the seek has no roster.
pub(super) fn waiting_text(council: &Council) -> String {
    match &council.roster {
        None if council.vote.is_none() => format!(
            "the {}-minute limit (the seek has no WHO line)",
            council.round_secs / 60
        ),
        _ => {
            let waiting = council.waiting();
            if waiting.is_empty() {
                "nobody".into()
            } else {
                waiting.join(", ")
            }
        }
    }
}

/// The voters and the quorum, or the roster.
fn members_text(council: &Council) -> String {
    if let Some(rule) = &council.vote {
        let missing = if council.voters_complete() {
            String::new()
        } else {
            format!("; the list has {} names only", council.voters.len())
        };
        return format!(
            "voters: {} (quorum {}: {} of {}{missing})\n",
            council.voters.join(" "),
            rule.quorum.word(),
            rule.need(),
            rule.count
        );
    }
    match &council.roster {
        Some(names) if names.is_empty() => "roster: none\n".into(),
        Some(names) => format!("roster: {}\n", names.join(" ")),
        None => "roster: unknown (no WHO line)\n".into(),
    }
}

/// `  <agent> AGREE <option>: <text>`; with voters also the broker time.
fn answer_text(council: &Council, answer: &Answer) -> String {
    let option = answer.option.as_deref().map(|o| format!(" {o}"));
    let why = if answer.text.is_empty() {
        String::new()
    } else {
        format!(": {}", answer.text)
    };
    let time = if council.vote.is_some() {
        format!(" [{}]", format_time(answer.ts))
    } else {
        String::new()
    };
    format!(
        "  {} {}{}{why}{time}\n",
        answer.from,
        answer.vote.word(),
        option.unwrap_or_default()
    )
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
        "state: {state}\nround: R{} of {} (started {}, ends at {} at the latest, or when each {} replied)\n",
        council.round,
        council.max_rounds,
        format_time(council.round_start),
        format_time(council.round_start + council.round_secs),
        if council.vote.is_some() {
            "voter"
        } else {
            "agent of the roster"
        }
    ));
    text.push_str(&members_text(council));
    // With voters, status is the record: it shows each round.
    let first = if council.vote.is_some() {
        1
    } else {
        council.round
    };
    for round in first..=council.round {
        text.push_str(&format!("replies R{round}:\n"));
        let replies: String = council
            .answers_of(round)
            .map(|answer| answer_text(council, answer))
            .collect();
        text.push_str(if replies.is_empty() {
            "  none\n"
        } else {
            &replies
        });
    }
    let advice: String = council
        .advice()
        .map(|answer| answer_text(council, answer))
        .collect();
    if !advice.is_empty() {
        text.push_str(&format!("advice (not a voter, not counted):\n{advice}"));
    }
    for line in &council.ignored {
        text.push_str(&format!("ignored, the votes do not agree: {line}\n"));
    }
    text.push_str(&format!("not replied: {}\n", waiting_text(council)));
    text.push_str(&format!("open objections: {}\n", council.objection_list()));
    text.push_str(&format!("tally: {}\n", council.tally()));
    let outcome = council.outcome();
    let settled = match (&council.end, &outcome) {
        (Some(End::Settled { option, .. }), _) if council.stopped.is_some() => {
            format!("no: {option} was stopped")
        }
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
