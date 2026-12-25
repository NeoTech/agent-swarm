//! A council with named voters (NeoTech/agent-swarm#666): the voter list, the quorum, the last answer of a voter and the count; own design, docs/decisions/666-council-voters.md.

use super::{Answer, Council, End, Kind, Line, Outcome, Vote, IDLE_SECS, ROUND_SECS};

/// The fewest and the most voters of one council.
pub const MIN_VOTERS: usize = 2;
pub const MAX_VOTERS: usize = 20;
/// The shortest and the longest round that `--minutes` takes.
pub const MIN_MINUTES: i64 = 1;
pub const MAX_MINUTES: i64 = 1440;
/// The most councils with voters that are open on the channel at one time.
/// They do not count for the limit of the councils without voters.
pub const MAX_OPEN_VOTES: usize = 8;
/// A council with voters has the minute of its seek as its count, so that an
/// id does not come again while the log keeps the first one. A count from
/// here on is such a minute (1989 or later).
const FIRST_MINUTE: u32 = 10_000_000;
/// `status` looks for the seek this long before the minute of the id.
const SEEK_MARGIN_SECS: i64 = 3600;

/// How many voters must agree on one option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quorum {
    /// More than half of all voters, also of those that are silent.
    Majority,
    /// Each voter.
    All,
}

impl Quorum {
    pub fn word(self) -> &'static str {
        match self {
            Quorum::Majority => "majority",
            Quorum::All => "all",
        }
    }

    pub fn read(word: &str) -> Option<Quorum> {
        match word.trim() {
            "majority" => Some(Quorum::Majority),
            "all" => Some(Quorum::All),
            _ => None,
        }
    }
}

/// The vote rule of the SEEK line. The names come in the VOTERS lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoteRule {
    pub count: usize,
    pub quorum: Quorum,
}

impl VoteRule {
    /// The number of voters that must agree on one option.
    pub fn need(&self) -> usize {
        match self.quorum {
            Quorum::Majority => self.count / 2 + 1,
            Quorum::All => self.count,
        }
    }
}

/// The parts of a SEEK line after `rounds:`. Empty for the form of #413.
pub fn seek_parts(vote: Option<&VoteRule>, round_secs: i64) -> String {
    let mut text = String::new();
    if let Some(rule) = vote {
        text.push_str(&format!(
            " | voters: {} | quorum: {}",
            rule.count,
            rule.quorum.word()
        ));
    }
    if round_secs != ROUND_SECS {
        text.push_str(&format!(" | minutes: {}", round_secs / 60));
    }
    text
}

/// The count of the id of a new council with voters: the minute of the seek,
/// or one more than the last count of the seeker.
pub fn vote_count(last: u32, now: i64) -> u32 {
    let minute = u32::try_from(now / 60).unwrap_or(0).max(FIRST_MINUTE);
    minute.max(last.saturating_add(1))
}

/// The earliest time of the seek of this id, when the id has the time in it.
pub fn seek_after(id: &str) -> Option<i64> {
    let (_, count) = super::split_id(id)?;
    (count >= FIRST_MINUTE).then(|| i64::from(count) * 60 - SEEK_MARGIN_SECS)
}

/// True when this line is the SEEK line of the council.
pub fn is_seek_of(id: &str, line: &Line) -> bool {
    super::split_id(id).is_some_and(|(seeker, _)| seeker == line.from)
        && line.to == "all"
        && matches!(super::parse(&line.body), Some((ref i, Kind::Seek { .. })) if i == id)
}

impl Council {
    /// Names from a VOTERS line. The list is fixed when it has its count.
    pub(super) fn add_voters(&mut self, names: Vec<String>) {
        let count = self.vote.map_or(0, |rule| rule.count);
        for name in names {
            if self.voters.len() < count && !self.voters.contains(&name) {
                self.voters.push(name);
            }
        }
    }

    /// The log has the name of each voter.
    pub fn voters_complete(&self) -> bool {
        self.vote
            .is_some_and(|rule| self.voters.len() == rule.count)
    }

    /// The answer of this agent counts.
    pub fn is_voter(&self, agent: &str) -> bool {
        self.vote.is_none() || self.voters.iter().any(|name| name == agent)
    }

    /// Store an answer. Without voters the first answer of an agent in a
    /// round counts. With voters the last one before the end of the time
    /// counts. False when the answer came after that time.
    pub(super) fn take_answer(&mut self, answer: Answer) -> bool {
        let same = |a: &Answer| a.round == answer.round && a.from == answer.from;
        if self.vote.is_none() {
            if !self.answers.iter().any(same) {
                self.answers.push(answer);
            }
            return true;
        }
        if self.time_is_over(answer.ts) {
            return false;
        }
        self.answers.retain(|a| !same(a));
        self.answers.push(answer);
        true
    }

    /// The count has the line that `agent` sent after it read `before`: a
    /// newer answer, or no open objection on the option that it withdrew.
    pub fn has_line_of(&self, agent: &str, before: &Council, withdrawn: Option<&str>) -> bool {
        if let Some(option) = withdrawn {
            return !self.objects(agent, option);
        }
        let newest = |council: &Council| {
            let own = council.answers.iter().filter(|a| a.from == agent);
            own.map(|a| a.seq).max()
        };
        newest(self) > newest(before)
    }

    /// This agent has an open objection on the option.
    pub fn objects(&self, agent: &str, option: &str) -> bool {
        self.open_objections()
            .iter()
            .any(|a| a.from == agent && a.option.as_deref() == Some(option))
    }

    /// WITHDRAW with voters: the voter has no answer in this round any more.
    pub(super) fn drop_objection(&mut self, from: &str, option: &str) {
        let round = self.round;
        self.answers.retain(|a| {
            !(a.round == round
                && a.from == from
                && a.vote == Vote::Object
                && a.option.as_deref() == Some(option))
        });
    }

    /// The time of the current round is over.
    pub fn time_is_over(&self, now: i64) -> bool {
        now - self.round_start >= self.round_secs
    }

    /// A council with no line for this time is not open any more.
    pub fn idle_secs(&self) -> i64 {
        IDLE_SECS + (self.round_secs - ROUND_SECS).max(0)
    }

    /// The count of the votes of the current round.
    pub(super) fn vote_outcome(&self, rule: &VoteRule) -> Outcome {
        if !self.voters_complete() {
            return Outcome::NoVoterList;
        }
        // A quorum is more than half, so at most one option can have it.
        self.agreed()
            .into_iter()
            .find(|(_, n)| *n >= rule.need())
            .map_or(Outcome::NoQuorum, |(option, _)| Outcome::Settled(option))
    }

    /// A SETTLED line of the seeker counts only when the votes agree with it.
    pub(super) fn votes_agree(&self, round: u8, option: &str) -> bool {
        self.vote.is_none()
            || (round == self.round && self.outcome() == Outcome::Settled(self.canonical(option)))
    }

    /// Settled by its voters, and not stopped: a CLOSE stops it.
    pub fn can_stop(&self) -> bool {
        self.vote.is_some()
            && self.stopped.is_none()
            && matches!(self.end, Some(End::Settled { .. }))
    }

    /// The replies of agents that are not voters. They do not count.
    pub fn advice(&self) -> impl Iterator<Item = &Answer> {
        self.answers.iter().filter(|a| !self.is_voter(&a.from))
    }
}

#[cfg(test)]
#[path = "council_vote_tests.rs"]
mod tests;
