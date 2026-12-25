//! The five actions of `coor council` (NeoTech/agent-swarm#413): seek, reply, status, settle and close, with the refusals of the issue and of "The Council" in NeoTech/Camcraft docs/process/roles.md.

use super::{usage, view, Broker, Parsed, WINDOW};
use crate::council_state::{self as state, Council, End, Outcome, Quorum, Vote, VoteRule};
use crate::error::CoorError;
use crate::message;

pub(super) fn find(id: &str, broker: &dyn Broker) -> Result<Council, CoorError> {
    Council::from_log(id, &broker.lines_of(id)?).ok_or_else(|| {
        CoorError::Usage(match state::seek_after(id) {
            Some(_) => format!("no council {id} in the messages that the broker keeps (14 days)"),
            None => format!("no council {id} in the last {WINDOW} messages of the channel"),
        })
    })
}

/// The voters, the quorum and the time of a round, from the command line.
fn vote_options(parsed: &Parsed) -> Result<(Vec<String>, Option<VoteRule>, i64), CoorError> {
    let round_secs = match &parsed.minutes {
        None => state::ROUND_SECS,
        Some(text) => text
            .parse::<i64>()
            .ok()
            .filter(|n| (state::MIN_MINUTES..=state::MAX_MINUTES).contains(n))
            .map(|n| n * 60)
            .ok_or_else(|| usage("--minutes needs a whole number from 1 to 1440"))?,
    };
    let Some(list) = &parsed.voters else {
        return Ok((Vec::new(), None, round_secs));
    };
    let mut voters: Vec<String> = Vec::new();
    for name in list
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|name| !name.is_empty())
    {
        if !message::is_agent_id(name) {
            return Err(usage(&format!(
                "--voters: '{}' is not an agent id",
                state::fit(name, 40)
            )));
        }
        if voters.iter().any(|voter| voter == name) {
            return Err(usage(&format!("--voters names {name} twice")));
        }
        voters.push(name.to_string());
    }
    if !(state::MIN_VOTERS..=state::MAX_VOTERS).contains(&voters.len()) {
        return Err(usage("--voters needs 2 to 20 agent ids"));
    }
    let quorum = match &parsed.quorum {
        None => Quorum::All,
        Some(word) => Quorum::read(word).ok_or_else(|| usage("--quorum is 'all' or 'majority'"))?,
    };
    let count = voters.len();
    Ok((voters, Some(VoteRule { count, quorum }), round_secs))
}

fn refused(text: String) -> CoorError {
    CoorError::NotHolder(text)
}

fn not_open(council: &Council, now: i64) -> Option<CoorError> {
    (!council.is_open(now)).then(|| {
        refused(format!(
            "the council {} is not open: {}",
            council.id,
            view::end_text(council)
        ))
    })
}

pub(super) fn seek(parsed: &Parsed, broker: &dyn Broker) -> Result<String, CoorError> {
    let question = parsed.plain[1].trim();
    if question.is_empty() || question.contains('|') {
        return Err(usage(
            "the question must not be empty and must not contain '|'",
        ));
    }
    let options = match &parsed.options {
        None => state::DEFAULT_OPTIONS
            .iter()
            .map(|o| o.to_string())
            .collect(),
        Some(list) => {
            if list.contains('|') || list.contains(':') {
                return Err(usage("an option must not contain '|' or ':'"));
            }
            state::split_options(list)
        }
    };
    if options.is_empty() {
        return Err(usage(
            "--options needs at least one option, separated by ';'",
        ));
    }
    // Two equal options would split each AGREE: the council could not settle.
    for (n, option) in options.iter().enumerate() {
        if options[..n].iter().any(|o| o.eq_ignore_ascii_case(option)) {
            return Err(usage(&format!(
                "the option '{}' is given twice",
                state::fit(option, 40)
            )));
        }
    }
    let rounds = match &parsed.rounds {
        None => state::DEFAULT_ROUNDS,
        Some(text) => text
            .parse::<u8>()
            .ok()
            .filter(|n| (state::MIN_ROUNDS..=state::MAX_ROUNDS).contains(n))
            .ok_or_else(|| usage("--rounds needs a whole number from 1 to 8"))?,
    };
    let (voters, vote, round_secs) = vote_options(parsed)?;
    let me = broker.me()?;
    let lines = broker.lines()?;
    let now = broker.now();
    let mut ids: Vec<String> = Vec::new();
    let mut count = 0;
    for line in &lines {
        if let Some((id, state::Kind::Seek { .. })) = state::parse(&line.body) {
            let Some((seeker, n)) = state::split_id(&id) else {
                continue;
            };
            if seeker == me && line.from == me {
                count = count.max(n);
            }
            // A council is built once for each id, also when its seek repeats.
            if line.from == seeker && !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    let next = match vote {
        None => count + 1,
        Some(_) => state::vote_count(count, now),
    };
    let id = format!("{me}.{next}");
    let parts = state::seek_parts(vote.as_ref(), round_secs);
    let line =
        state::seek_line(&id, question, &options, rounds, &parts).map_err(CoorError::Usage)?;
    // The SETTLED line must hold each option whole.
    if let Some(long) = options
        .iter()
        .find(|o| !state::settled_fits(&id, o, vote.as_ref()))
    {
        return Err(usage(&format!(
            "the option '{}' is too long for the SETTLED line (under 200 characters); shorten it",
            state::fit(long, 40)
        )));
    }
    // After the SEEK line the council is open, also when the next line fails.
    let half_sent = |cause: CoorError| CoorError::HalfSent {
        done: format!(
            "the council {id} is open, but its list of agents can be incomplete; \
             run coor council close {id} before you seek again"
        ),
        cause: Box::new(cause),
    };
    let open: Vec<Council> = ids
        .iter()
        .filter_map(|id| Council::from_log(id, &lines))
        .filter(|council| council.is_open(now) && council.vote.is_some() == vote.is_some())
        .collect();
    if vote.is_some() {
        if open.len() >= state::MAX_OPEN_VOTES {
            return Err(refused(format!(
                "{} councils with voters are open on the channel",
                open.len()
            )));
        }
        broker.send("all", &line)?;
        for names in state::voter_lines(&id, &voters) {
            broker.send(&me, &names).map_err(half_sent)?;
        }
        return Ok(format!("{id}\n"));
    }
    if let Some(mine) = open.iter().find(|c| c.seeker == me) {
        return Err(refused(format!(
            "you have an open council: {}; settle or close it first",
            mine.id
        )));
    }
    if open.len() >= 2 {
        let ids: Vec<&str> = open.iter().map(|c| c.id.as_str()).collect();
        return Err(refused(format!(
            "two councils are open on the channel: {}",
            ids.join(", ")
        )));
    }
    let roster: Vec<String> = broker.roster()?.into_iter().filter(|a| *a != me).collect();
    broker.send("all", &line)?;
    for who in state::who_lines(&id, &roster) {
        broker.send(&me, &who).map_err(half_sent)?;
    }
    Ok(format!("{id}\n"))
}

pub(super) fn reply(parsed: &Parsed, broker: &dyn Broker) -> Result<String, CoorError> {
    let id = &parsed.plain[1];
    let word = parsed.plain[2].as_str();
    let text = parsed.plain.get(3).map(|t| t.trim()).unwrap_or("");
    let me = broker.me()?;
    let council = find(id, broker)?;
    let now = broker.now();
    if let Some(err) = not_open(&council, now) {
        return Err(err);
    }
    if council.vote.is_some() && council.time_is_over(now) {
        return Err(refused(format!(
            "the time of round R{} of {id} is over; the answer would not count",
            council.round
        )));
    }
    let pick = |name: &str| -> Result<String, CoorError> {
        if council.has_option(name) {
            Ok(council.canonical(name))
        } else {
            Err(usage(&format!(
                "'{}' is not an option of {id}; the options are: {}",
                state::fit(name, 40),
                council.options.join("; ")
            )))
        }
    };
    let mut withdrawn = None;
    let line = match word {
        "withdraw" => {
            let option = pick(text)?;
            if !council.objects(&me, &option) {
                return Err(refused(format!(
                    "you have no open objection on '{option}' in {id}"
                )));
            }
            let line = state::withdraw_line(id, council.round, &option);
            withdrawn = Some(option);
            line
        }
        "agree" | "object" | "abstain" => {
            if council.vote.is_none() && council.answered(&me) {
                return Err(refused(format!(
                    "you answered in round R{} of {id}; one answer each round",
                    council.round
                )));
            }
            let vote = match word {
                "agree" => Vote::Agree,
                "object" => Vote::Object,
                _ => Vote::Abstain,
            };
            let (option, why) = match vote {
                Vote::Abstain => (None, text.to_string()),
                _ => {
                    let (name, why) = text.split_once(':').unwrap_or((text, ""));
                    let option = match (name.trim(), council.options.as_slice()) {
                        ("", [only]) => only.clone(),
                        ("", _) => {
                            return Err(usage(&format!(
                                "name the option: '<option>: <why>'; the options are: {}",
                                council.options.join("; ")
                            )))
                        }
                        (name, _) => pick(name)?,
                    };
                    (Some(option), why.trim().to_string())
                }
            };
            if vote == Vote::Object && why.is_empty() {
                return Err(usage(
                    "an objection needs its evidence: '<option>: <rule, file, PR or reading>'",
                ));
            }
            state::reply_line(id, council.round, vote, option.as_deref(), &why)
        }
        other => {
            return Err(usage(&format!(
                "the answer is agree, object, abstain or withdraw, not '{}'",
                state::fit(other, 20)
            )))
        }
    }
    .map_err(CoorError::Usage)?;
    broker.send(&council.seeker, &line)?;
    // A ROUND or end line that reached the broker first makes the reply void.
    let after = find(id, broker)?;
    if after.round != council.round || after.end.is_some() {
        return Ok(format!(
            "{line}\nnote: the council moved on before your reply reached the broker ({}); the reply does not count; run coor council status {id}\n",
            if after.end.is_some() {
                view::end_text(&after)
            } else {
                format!("round R{} started", after.round)
            }
        ));
    }
    if after.voters_complete() && !after.is_voter(&me) {
        return Ok(format!(
            "{line}\nnote: you are not a voter of {id}; the reply is advice and does not count\n"
        ));
    }
    // The count uses the broker time; the check before the send had the local clock.
    if !after.has_line_of(&me, &council, withdrawn.as_deref()) {
        return Ok(format!(
            "{line}\nnote: the time of round R{} was over when your reply reached the broker; the reply does not count; run coor council status {id}\n",
            council.round
        ));
    }
    Ok(format!("{line}\n"))
}

pub(super) fn settle(parsed: &Parsed, broker: &dyn Broker) -> Result<String, CoorError> {
    let id = &parsed.plain[1];
    let me = broker.me()?;
    let council = find(id, broker)?;
    let now = broker.now();
    if council.seeker != me {
        return Err(refused(format!(
            "only the seeker {} settles {id}",
            council.seeker
        )));
    }
    if let Some(err) = not_open(&council, now) {
        return Err(err);
    }
    if council.vote.is_some() && !council.voters_complete() {
        return Err(refused(format!(
            "the log does not have the name of each voter of {id}; run coor council close {id} and seek again"
        )));
    }
    if !council.round_ended(now) {
        return Err(CoorError::NoWork(format!(
            "round R{} of {id} has not ended: it waits for {}; it ends at {} at the latest",
            council.round,
            view::waiting_text(&council),
            crate::merge_audit::format_time(council.round_start + council.round_secs)
        )));
    }
    let outcome = council.outcome();
    let mut sent = Vec::new();
    match &outcome {
        Outcome::Settled(option) => {
            sent.push(("all".to_string(), state::settled_line(&council, option)))
        }
        _ if council.round < council.max_rounds => {
            sent.push((
                "all".to_string(),
                state::round_line(&council, outcome.reason()),
            ));
        }
        _ => {
            let Some(to) = &parsed.ask_to else {
                return Err(usage(&format!(
                    "R{} is the last round of {id} and it did not settle ({}); give --ask-to <maintainer agent id> so that coor sends the one ASK: line",
                    council.round,
                    outcome.reason()
                )));
            };
            sent.push(("all".to_string(), state::unsettled_line(&council)));
            sent.push((to.clone(), state::ask_line(&council)));
        }
    }
    let mut out = String::new();
    for (to, line) in sent {
        broker.send(&to, &line)?;
        out.push_str(&line);
        out.push('\n');
    }
    // A CLOSE or an answer that reached the broker first can make the line void.
    let after = find(id, broker)?;
    if matches!(after.end, Some(End::Closed { .. })) || after.stopped.is_some() {
        let asked = match outcome {
            Outcome::Settled(_) => "",
            _ if council.round < council.max_rounds => "",
            _ => "; the ASK: line was sent",
        };
        return Err(refused(format!(
            "the line of settle does not stand; the council {id} is {}{asked}",
            view::end_text(&after)
        )));
    }
    if after.end.is_none() && matches!(outcome, Outcome::Settled(_)) {
        return Err(CoorError::NoWork(format!(
            "a voter changed its answer before the SETTLED line of {id}; the line does not count; run coor council settle {id} again"
        )));
    }
    Ok(out)
}

pub(super) fn close(parsed: &Parsed, broker: &dyn Broker) -> Result<String, CoorError> {
    let id = &parsed.plain[1];
    let council = find(id, broker)?;
    // A settled council with voters can be stopped: its decision can wait
    // for a day (#666).
    if !council.can_stop() {
        if let Some(err) = not_open(&council, broker.now()) {
            return Err(err);
        }
    }
    let line = state::close_line(id);
    broker.send("all", &line)?;
    Ok(format!("{line}\n"))
}
