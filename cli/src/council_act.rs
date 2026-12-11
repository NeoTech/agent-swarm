//! The five actions of `coor council` (NeoTech/agent-swarm#413): seek, reply, status, settle and close, with the refusals of the issue and of "The Council" in NeoTech/Camcraft docs/process/roles.md.

use super::{usage, view, Broker, Parsed, WINDOW};
use crate::council_state::{self as state, Council, Line, Outcome, Vote};
use crate::error::CoorError;

pub(super) fn find(id: &str, lines: &[Line]) -> Result<Council, CoorError> {
    Council::from_log(id, lines).ok_or_else(|| {
        CoorError::Usage(format!(
            "no council {id} in the last {WINDOW} messages of the channel"
        ))
    })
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
    let id = format!("{me}.{}", count + 1);
    let line = state::seek_line(&id, question, &options, rounds).map_err(CoorError::Usage)?;
    // The SETTLED line must hold each option whole.
    if let Some(long) = options.iter().find(|o| !state::settled_fits(&id, o)) {
        return Err(usage(&format!(
            "the option '{}' is too long for the SETTLED line (under 200 characters); shorten it",
            state::fit(long, 40)
        )));
    }
    let open: Vec<Council> = ids
        .iter()
        .filter_map(|id| Council::from_log(id, &lines))
        .filter(|council| council.is_open(now))
        .collect();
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
        broker.send(&me, &who)?;
    }
    Ok(format!("{id}\n"))
}

pub(super) fn reply(parsed: &Parsed, broker: &dyn Broker) -> Result<String, CoorError> {
    let id = &parsed.plain[1];
    let word = parsed.plain[2].as_str();
    let text = parsed.plain.get(3).map(|t| t.trim()).unwrap_or("");
    let me = broker.me()?;
    let lines = broker.lines()?;
    let council = find(id, &lines)?;
    if let Some(err) = not_open(&council, broker.now()) {
        return Err(err);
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
    let line = match word {
        "withdraw" => {
            let option = pick(text)?;
            let own = council
                .open_objections()
                .iter()
                .any(|a| a.from == me && a.option.as_deref() == Some(option.as_str()));
            if !own {
                return Err(refused(format!(
                    "you have no open objection on '{option}' in {id}"
                )));
            }
            state::withdraw_line(id, council.round, &option)
        }
        "agree" | "object" | "abstain" => {
            if council.answered(&me) {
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
    let after = find(id, &broker.lines()?)?;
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
    Ok(format!("{line}\n"))
}

pub(super) fn settle(parsed: &Parsed, broker: &dyn Broker) -> Result<String, CoorError> {
    let id = &parsed.plain[1];
    let me = broker.me()?;
    let lines = broker.lines()?;
    let council = find(id, &lines)?;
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
    if !council.round_ended(now) {
        return Err(CoorError::NoWork(format!(
            "round R{} of {id} has not ended: it waits for {}; it ends at {} at the latest",
            council.round,
            view::waiting_text(&council),
            crate::merge_audit::format_time(council.round_start + state::ROUND_SECS)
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
    Ok(out)
}

pub(super) fn close(parsed: &Parsed, broker: &dyn Broker) -> Result<String, CoorError> {
    let id = &parsed.plain[1];
    let lines = broker.lines()?;
    let council = find(id, &lines)?;
    if let Some(err) = not_open(&council, broker.now()) {
        return Err(err);
    }
    let line = state::close_line(id);
    broker.send("all", &line)?;
    Ok(format!("{line}\n"))
}
