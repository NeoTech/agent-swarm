//! The parser of the Council lines of NeoTech/agent-swarm#413: `COUNCIL SEEK`, `WHO`, the replies, `ROUND`, `SETTLED`, `UNSETTLED` and `CLOSE`, in the forms of the issue and of "The Council" in NeoTech/Camcraft docs/process/roles.md.

use super::{
    Quorum, VoteRule, DEFAULT_OPTIONS, DEFAULT_ROUNDS, MAX_MINUTES, MAX_ROUNDS, MAX_VOTERS,
    MIN_MINUTES, MIN_ROUNDS, MIN_VOTERS, ROUND_SECS,
};
use crate::message;

/// One message of the channel log that starts with `COUNCIL `.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub seq: u64,
    /// The broker time, in seconds from 1970-01-01 UTC.
    pub ts: i64,
    pub from: String,
    pub to: String,
    pub body: String,
}

/// The answer of one agent in one round.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vote {
    Agree,
    Object,
    Abstain,
}

impl Vote {
    pub fn word(self) -> &'static str {
        match self {
            Vote::Agree => "AGREE",
            Vote::Object => "OBJECT",
            Vote::Abstain => "ABSTAIN",
        }
    }
}

/// What one council line says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Seek {
        question: String,
        options: Vec<String>,
        rounds: u8,
        /// The vote rule of a council with voters (#666).
        vote: Option<VoteRule>,
        round_secs: i64,
    },
    Who(Vec<String>),
    /// Names of voters (#666).
    Voters(Vec<String>),
    Reply {
        round: u8,
        vote: Vote,
        option: Option<String>,
        text: String,
    },
    Withdraw {
        option: String,
    },
    Round(u8),
    Settled {
        round: u8,
        option: String,
    },
    Unsettled {
        round: u8,
        text: String,
    },
    Close,
}

/// True for a council id: `<seeker agent id>.<count>`, count from 1.
pub fn is_id(id: &str) -> bool {
    id.rsplit_once('.').is_some_and(|(agent, count)| {
        message::is_agent_id(agent)
            && !count.is_empty()
            && count.len() <= 9
            && count.bytes().all(|b| b.is_ascii_digit())
            && count.parse::<u32>().is_ok_and(|n| n >= 1)
    })
}

/// The seeker and the count of a council id.
pub fn split_id(id: &str) -> Option<(&str, u32)> {
    let (agent, count) = id.rsplit_once('.')?;
    is_id(id).then_some(())?;
    Some((agent, count.parse().ok()?))
}

fn round_tag(word: &str) -> Option<u8> {
    word.strip_prefix('R')?
        .trim_end_matches(':')
        .parse::<u8>()
        .ok()
        .filter(|n| (MIN_ROUNDS..=MAX_ROUNDS).contains(n))
}

/// `<option>: <text>`, `<option>` or `: <text>`.
fn option_and_text(rest: &str) -> (Option<String>, String) {
    let rest = rest.trim();
    match rest.split_once(':') {
        Some((option, text)) => {
            let option = option.trim();
            (
                (!option.is_empty()).then(|| option.to_string()),
                text.trim().to_string(),
            )
        }
        None if rest.is_empty() => (None, String::new()),
        None => (Some(rest.to_string()), String::new()),
    }
}

/// Read one body. `None` for a body that is not a council line.
pub fn parse(body: &str) -> Option<(String, Kind)> {
    let rest = body.strip_prefix("COUNCIL ")?;
    if body.contains('\n') {
        return None;
    }
    if let Some(seek) = rest.strip_prefix("SEEK ") {
        let (id, tail) = seek.split_once(": ")?;
        if !is_id(id) {
            return None;
        }
        let mut parts = tail.split(" | ");
        let question = parts.next()?.trim().to_string();
        let (mut options, mut rounds) = (Vec::new(), DEFAULT_ROUNDS);
        let (mut voters, mut quorum, mut round_secs) = (None, None, ROUND_SECS);
        for part in parts {
            if let Some(list) = part.strip_prefix("options:") {
                options = split_options(list);
            } else if let Some(n) = part.strip_prefix("rounds:") {
                rounds = n
                    .trim()
                    .parse()
                    .ok()
                    .filter(|n| (MIN_ROUNDS..=MAX_ROUNDS).contains(n))?;
            } else if let Some(n) = part.strip_prefix("voters:") {
                let count = n.trim().parse::<usize>().ok();
                voters = Some(count.filter(|n| (MIN_VOTERS..=MAX_VOTERS).contains(n))?);
            } else if let Some(word) = part.strip_prefix("quorum:") {
                quorum = Some(Quorum::read(word)?);
            } else if let Some(n) = part.strip_prefix("minutes:") {
                let minutes = n.trim().parse::<i64>().ok();
                round_secs = 60 * minutes.filter(|n| (MIN_MINUTES..=MAX_MINUTES).contains(n))?;
            }
        }
        // A vote rule that this version cannot read must not look like a
        // council where one AGREE settles.
        let vote = match (voters, quorum) {
            (Some(count), Some(quorum)) => Some(VoteRule { count, quorum }),
            (None, None) => None,
            _ => return None,
        };
        if question.is_empty() {
            return None;
        }
        if options.is_empty() {
            options = DEFAULT_OPTIONS.iter().map(|o| o.to_string()).collect();
        }
        return Some((
            id.to_string(),
            Kind::Seek {
                question,
                options,
                rounds,
                vote,
                round_secs,
            },
        ));
    }
    let (id, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    if !is_id(id) {
        return None;
    }
    let (word, tail) = rest.split_once(' ').unwrap_or((rest, ""));
    let kind = match word {
        "CLOSE" => Kind::Close,
        "WHO:" => Kind::Who(names(tail)),
        "VOTERS:" => Kind::Voters(names(tail)),
        "ROUND" => {
            let (n, _) = tail.split_once(':').unwrap_or((tail, ""));
            Kind::Round(round_tag(&format!("R{}", n.trim()))?)
        }
        "SETTLED" => {
            let (tag, rest) = tail.split_once(' ').unwrap_or((tail, ""));
            let option = rest.split(" | ").next().unwrap_or("").trim().to_string();
            Kind::Settled {
                round: round_tag(tag)?,
                option,
            }
        }
        "UNSETTLED" => {
            let (tag, rest) = tail.split_once(' ').unwrap_or((tail, ""));
            Kind::Unsettled {
                round: round_tag(tag)?,
                text: rest.trim().to_string(),
            }
        }
        tag => {
            let round = round_tag(tag)?;
            let (verb, rest) = tail.split_once(' ').unwrap_or((tail, ""));
            let (verb, rest) = match verb.strip_suffix(':') {
                Some(verb) => (verb, format!(":{rest}")),
                None => (verb, rest.to_string()),
            };
            let (option, text) = option_and_text(&rest);
            let vote = match verb {
                "AGREE" => Vote::Agree,
                "OBJECT" => Vote::Object,
                "ABSTAIN" => Vote::Abstain,
                "WITHDRAW" => return Some((id.to_string(), Kind::Withdraw { option: option? })),
                _ => return None,
            };
            Kind::Reply {
                round,
                vote,
                // AGREE and OBJECT name their option (the line form of the
                // layer): an objection with no option could not be withdrawn.
                option: if vote == Vote::Abstain {
                    None
                } else {
                    Some(option?)
                },
                text,
            }
        }
    };
    Some((id.to_string(), kind))
}

/// The agent ids of a WHO or VOTERS line.
fn names(list: &str) -> Vec<String> {
    list.split_whitespace()
        .filter(|name| message::is_agent_id(name))
        .map(str::to_string)
        .collect()
}

/// `A; B` as a list. Empty parts are dropped.
pub fn split_options(list: &str) -> Vec<String> {
    list.split(';')
        .map(str::trim)
        .filter(|o| !o.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
#[path = "council_parse_tests.rs"]
mod tests;
