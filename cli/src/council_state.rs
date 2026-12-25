//! The Council lines of NeoTech/agent-swarm#413 (seek, WHO, replies, ROUND, SETTLED, UNSETTLED, CLOSE) and the state of one council from the channel log; line forms from the issue and the process layer "The Council" of NeoTech/Camcraft (docs/process/roles.md).

/// Each council line has fewer than 200 characters.
pub const MAX_LINE: usize = 199;
/// The fewest and the most rounds of a council.
pub const MIN_ROUNDS: u8 = 1;
pub const MAX_ROUNDS: u8 = 8;
/// The maximum rounds without `--rounds`.
pub const DEFAULT_ROUNDS: u8 = 3;
/// A round ends after 10 minutes, or when each agent of the roster replied.
pub const ROUND_SECS: i64 = 600;
/// A council with no line for 2 hours is not open any more.
pub const IDLE_SECS: i64 = 7200;
/// The options of a seek without `--options`.
pub const DEFAULT_OPTIONS: [&str; 2] = ["yes", "no"];

#[path = "council_parse.rs"]
mod parse;
pub use parse::*;

#[path = "council_vote.rs"]
mod vote;
pub use vote::*;

/// One answer in the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub seq: u64,
    /// The broker time, in seconds from 1970-01-01 UTC.
    pub ts: i64,
    pub round: u8,
    pub from: String,
    pub vote: Vote,
    /// The option of the seek that the answer names; for an option that
    /// the seek does not have, the text as written.
    pub option: Option<String>,
    pub text: String,
}

/// How a council ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Settled { round: u8, option: String },
    Unsettled { round: u8, text: String },
    Closed { by: String },
}

/// The state of one council.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Council {
    pub id: String,
    pub seeker: String,
    pub question: String,
    pub options: Vec<String>,
    pub max_rounds: u8,
    /// The agents that `coor who` showed at the seek; `None` when the seeker
    /// sent no WHO line (a seek with `coor send`).
    pub roster: Option<Vec<String>>,
    /// The vote rule of a council with voters (#666).
    pub vote: Option<VoteRule>,
    pub voters: Vec<String>,
    /// The time of one round, in seconds.
    pub round_secs: i64,
    pub round: u8,
    pub round_start: i64,
    pub answers: Vec<Answer>,
    /// (agent, option, seq) of each WITHDRAW line.
    pub withdrawals: Vec<(String, String, u64)>,
    pub end: Option<End>,
    /// The agent that sent CLOSE after a council with voters settled.
    pub stopped: Option<String>,
    /// SETTLED lines of the seeker that do not agree with the votes.
    pub ignored: Vec<String>,
    pub last_ts: i64,
}

impl Council {
    /// The council `id` from the council lines of the log, in seq order. The
    /// seek must come from the seeker that the id names.
    pub fn from_log(id: &str, lines: &[Line]) -> Option<Council> {
        let (seeker, _) = split_id(id)?;
        let start = lines.iter().rposition(|line| is_seek_of(id, line))?;
        let seek = &lines[start];
        let Some((
            _,
            Kind::Seek {
                question,
                options,
                rounds,
                vote,
                round_secs,
            },
        )) = parse(&seek.body)
        else {
            return None;
        };
        let mut council = Council {
            id: id.to_string(),
            seeker: seeker.to_string(),
            question,
            options,
            max_rounds: rounds,
            roster: None,
            vote,
            voters: Vec::new(),
            round_secs,
            round: 1,
            round_start: seek.ts,
            answers: Vec::new(),
            withdrawals: Vec::new(),
            end: None,
            stopped: None,
            ignored: Vec::new(),
            last_ts: seek.ts,
        };
        for line in &lines[start + 1..] {
            match parse(&line.body) {
                Some((i, kind)) if i == id => council.apply(line, kind),
                _ => {}
            }
        }
        Some(council)
    }

    fn apply(&mut self, line: &Line, kind: Kind) {
        if self.end.is_some() {
            if kind == Kind::Close && self.can_stop() {
                self.stopped = Some(line.from.clone());
            }
            return;
        }
        let from_seeker = line.from == self.seeker;
        let idle = line.ts - self.last_ts >= self.idle_secs();
        match kind {
            Kind::Seek { .. } => return,
            Kind::Who(names) if from_seeker => {
                self.roster.get_or_insert_with(Vec::new).extend(names);
            }
            Kind::Voters(names) if from_seeker => self.add_voters(names),
            Kind::Round(n) if from_seeker && n == self.round + 1 && n <= self.max_rounds => {
                self.round = n;
                self.round_start = line.ts;
            }
            Kind::Reply {
                round,
                vote,
                option,
                text,
            } if round == self.round && line.to == self.seeker => {
                let answer = Answer {
                    seq: line.seq,
                    ts: line.ts,
                    round,
                    from: line.from.clone(),
                    vote,
                    option: option.map(|o| self.canonical(&o)),
                    text,
                };
                if !self.take_answer(answer) {
                    return;
                }
            }
            Kind::Withdraw { option } if line.to == self.seeker => {
                let option = self.canonical(&option);
                if self.vote.is_none() {
                    self.withdrawals.push((line.from.clone(), option, line.seq));
                } else if self.time_is_over(line.ts) {
                    return;
                } else {
                    self.drop_objection(&line.from, &option);
                }
            }
            Kind::Settled { round, option } if from_seeker => {
                if !self.votes_agree(round, &option) {
                    self.ignored
                        .push(format!("SETTLED R{round}: {option} (seq {})", line.seq));
                    return;
                }
                self.end = Some(End::Settled { round, option });
            }
            Kind::Unsettled { round, text } if from_seeker || idle => {
                self.end = Some(End::Unsettled { round, text });
            }
            Kind::Close => {
                self.end = Some(End::Closed {
                    by: line.from.clone(),
                });
            }
            _ => return,
        }
        self.last_ts = line.ts;
    }

    /// The option of the seek with this name (case does not count), or the name.
    pub fn canonical(&self, name: &str) -> String {
        let name = name.trim();
        self.options
            .iter()
            .find(|o| o.eq_ignore_ascii_case(name))
            .cloned()
            .unwrap_or_else(|| name.to_string())
    }

    /// True when the seek has an option with this name.
    pub fn has_option(&self, name: &str) -> bool {
        self.options
            .iter()
            .any(|o| o.eq_ignore_ascii_case(name.trim()))
    }

    /// Open: no end line, and a line in the last 2 hours (more with long rounds).
    pub fn is_open(&self, now: i64) -> bool {
        self.end.is_none() && now - self.last_ts < self.idle_secs()
    }

    /// The answers of one round that count.
    pub fn answers_of(&self, round: u8) -> impl Iterator<Item = &Answer> {
        self.answers
            .iter()
            .filter(move |a| a.round == round && self.is_voter(&a.from))
    }

    /// True when `agent` answered in the current round.
    pub fn answered(&self, agent: &str) -> bool {
        self.answers_of(self.round).any(|a| a.from == agent)
    }

    /// The voters, or the agents of the roster, that did not answer in the current round.
    pub fn waiting(&self) -> Vec<String> {
        if self.vote.is_some() {
            let silent = self.voters.iter().filter(|name| !self.answered(name));
            return silent.cloned().collect();
        }
        self.roster
            .iter()
            .flatten()
            .filter(|name| **name != self.seeker && !self.answered(name))
            .cloned()
            .collect()
    }

    /// The current round ended: each voter or each agent of the roster
    /// answered, or the time of the round passed.
    pub fn round_ended(&self, now: i64) -> bool {
        let known = if self.vote.is_some() {
            self.voters_complete()
        } else {
            self.roster.is_some()
        };
        (known && self.waiting().is_empty()) || self.time_is_over(now)
    }

    /// The objections that are open: an OBJECT stays open until its author
    /// sends WITHDRAW or AGREE for the same option. With voters: the OBJECT
    /// answers of the current round.
    pub fn open_objections(&self) -> Vec<&Answer> {
        if self.vote.is_some() {
            let current = self.answers_of(self.round);
            return current.filter(|a| a.vote == Vote::Object).collect();
        }
        self.answers
            .iter()
            .filter(|a| a.vote == Vote::Object && a.round <= self.round)
            .filter(|objection| {
                let closed_by_answer = self.answers.iter().any(|a| {
                    a.seq > objection.seq
                        && a.from == objection.from
                        && a.vote == Vote::Agree
                        && a.option == objection.option
                });
                let withdrawn = self.withdrawals.iter().any(|(from, option, seq)| {
                    *seq > objection.seq
                        && *from == objection.from
                        && Some(option) == objection.option.as_ref()
                });
                !closed_by_answer && !withdrawn
            })
            .collect()
    }

    /// The options with an AGREE in the current round, each with its count, in seek order.
    pub fn agreed(&self) -> Vec<(String, usize)> {
        self.options
            .iter()
            .map(|option| {
                let n = self
                    .answers_of(self.round)
                    .filter(|a| a.vote == Vote::Agree && a.option.as_ref() == Some(option))
                    .count();
                (option.clone(), n)
            })
            .filter(|(_, n)| *n > 0)
            .collect()
    }

    /// The rule of the round.
    pub fn outcome(&self) -> Outcome {
        if let Some(rule) = &self.vote {
            return self.vote_outcome(rule);
        }
        let objections = self.open_objections();
        let agreed = self.agreed();
        if !objections.is_empty() {
            return Outcome::Objection;
        }
        match agreed.as_slice() {
            [(option, _)] => Outcome::Settled(option.clone()),
            [] => Outcome::NoResult,
            _ => Outcome::Split,
        }
    }

    /// `agree yes 2; object 1; abstain 0; silent 1` for the current round.
    pub fn tally(&self) -> String {
        let count = |vote| {
            self.answers_of(self.round)
                .filter(|a| a.vote == vote)
                .count()
        };
        let agreed = self.agreed();
        let agree = if agreed.is_empty() {
            "agree 0".to_string()
        } else {
            let parts: Vec<String> = agreed.iter().map(|(o, n)| format!("{o} {n}")).collect();
            format!("agree {}", parts.join(", "))
        };
        let mut text = format!(
            "{agree}; object {}; abstain {}",
            count(Vote::Object),
            count(Vote::Abstain)
        );
        if self.roster.is_some() || self.vote.is_some() {
            text.push_str(&format!("; silent {}", self.waiting().len()));
        }
        text
    }

    /// `agent on option` for each open objection, or `none`.
    pub fn objection_list(&self) -> String {
        let open = self.open_objections();
        if open.is_empty() {
            return "none".into();
        }
        let parts: Vec<String> = open
            .iter()
            .map(|a| format!("{} on {}", a.from, a.option.as_deref().unwrap_or("-")))
            .collect();
        parts.join(", ")
    }
}

/// The rule of one round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// One option has an AGREE, no other option has one, no objection is open.
    /// With voters: this option has the quorum.
    Settled(String),
    /// Two or more options have an AGREE.
    Split,
    /// An objection is open.
    Objection,
    /// No AGREE.
    NoResult,
    /// With voters: no option has the quorum.
    NoQuorum,
    /// With voters: the log does not have the name of each voter.
    NoVoterList,
}

impl Outcome {
    pub fn reason(&self) -> &'static str {
        match self {
            Outcome::Settled(_) => "one option has an AGREE and no objection is open",
            Outcome::Split => "split: two or more options have an AGREE",
            Outcome::Objection => "an objection is open",
            Outcome::NoResult => "no result: no AGREE",
            Outcome::NoQuorum => "no option has the quorum",
            Outcome::NoVoterList => "the voter list is not complete",
        }
    }
}

/// The text cut to `max` characters, with `...` at the cut.
pub fn fit(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(max.saturating_sub(3)).collect();
    cut.push_str("...");
    cut
}

#[path = "council_lines.rs"]
mod lines;
pub use lines::*;

#[cfg(test)]
#[path = "council_tests.rs"]
mod tests;
