//! The lines that `coor council` sends (NeoTech/agent-swarm#413): each one under 200 characters, in the forms of the issue and of "The Council" in NeoTech/Camcraft docs/process/roles.md.

use super::{fit, Council, Vote, MAX_LINE};

/// `COUNCIL SEEK <id>: <question> | options: A; B | rounds: N`, or an error text.
pub fn seek_line(
    id: &str,
    question: &str,
    options: &[String],
    rounds: u8,
) -> Result<String, String> {
    let line = format!(
        "COUNCIL SEEK {id}: {question} | options: {} | rounds: {rounds}",
        options.join("; ")
    );
    if line.chars().count() > MAX_LINE {
        return Err(format!(
            "the seek line has {} characters; a council line has fewer than 200: shorten the question or the options, and put the evidence on GitHub",
            line.chars().count()
        ));
    }
    Ok(line)
}

/// `COUNCIL <id> WHO: a b c` lines, each under 200 characters. One line with
/// no name when the roster is empty.
pub fn who_lines(id: &str, names: &[String]) -> Vec<String> {
    let head = format!("COUNCIL {id} WHO:");
    let mut lines = Vec::new();
    let mut line = head.clone();
    for name in names {
        if line.len() + 1 + name.len() > MAX_LINE && line != head {
            lines.push(std::mem::replace(&mut line, head.clone()));
        }
        line.push(' ');
        line.push_str(name);
    }
    lines.push(line);
    lines
}

/// `COUNCIL <id> R<n> AGREE <option>: <text>`, `... OBJECT <option>: <text>`
/// or `... ABSTAIN: <text>`, or an error text.
pub fn reply_line(
    id: &str,
    round: u8,
    vote: Vote,
    option: Option<&str>,
    text: &str,
) -> Result<String, String> {
    let mut line = format!("COUNCIL {id} R{round} {}", vote.word());
    if let Some(option) = option {
        line.push(' ');
        line.push_str(option);
    }
    if !text.is_empty() {
        line.push_str(": ");
        line.push_str(text);
    }
    if line.chars().count() > MAX_LINE {
        return Err(format!(
            "the reply line has {} characters; a council line has fewer than 200: shorten the text, and put the evidence on GitHub",
            line.chars().count()
        ));
    }
    Ok(line)
}

/// `COUNCIL <id> R<n> WITHDRAW <option>`.
pub fn withdraw_line(id: &str, round: u8, option: &str) -> Result<String, String> {
    let line = format!("COUNCIL {id} R{round} WITHDRAW {option}");
    if line.chars().count() > MAX_LINE {
        return Err("the withdraw line is too long".into());
    }
    Ok(line)
}

/// `COUNCIL <id> ROUND <n+1>: <tally> | open objections: <list>`.
pub fn round_line(council: &Council, reason: &str) -> String {
    fit(
        &format!(
            "COUNCIL {} ROUND {}: {reason}; {} | open objections: {}",
            council.id,
            council.round + 1,
            council.tally(),
            council.objection_list()
        ),
        MAX_LINE,
    )
}

/// `COUNCIL <id> SETTLED R<n>: <option> | <rule>`.
/// The option stays whole (`seek` refuses an option that does not fit); the
/// tally comes last and is left out when the line is too long for it.
pub fn settled_line(council: &Council, option: &str) -> String {
    let line = format!(
        "COUNCIL {} SETTLED R{}: {option}{SETTLED_RULE}",
        council.id, council.round
    );
    let tally = format!(" ({})", council.tally());
    if line.chars().count() + tally.chars().count() <= MAX_LINE {
        format!("{line}{tally}")
    } else {
        line
    }
}

/// The rule text of a SETTLED line.
const SETTLED_RULE: &str = " | one AGREE option, no open objection";

/// True when the SETTLED line of council `id` can hold this option whole.
pub fn settled_fits(id: &str, option: &str) -> bool {
    format!("COUNCIL {id} SETTLED R8: {option}{SETTLED_RULE}")
        .chars()
        .count()
        <= MAX_LINE
}

/// `COUNCIL <id> UNSETTLED R<n>: ASK sent`.
pub fn unsettled_line(council: &Council) -> String {
    format!(
        "COUNCIL {} UNSETTLED R{}: ASK sent",
        council.id, council.round
    )
}

/// The one `ASK:` line to the maintainer session after the last round.
pub fn ask_line(council: &Council) -> String {
    fit(
        &format!(
            "ASK: council {} unsettled after R{}: {} | {} | objections: {}",
            council.id,
            council.round,
            council.question,
            council.tally(),
            council.objection_list()
        ),
        MAX_LINE,
    )
}

/// `COUNCIL <id> CLOSE`.
pub fn close_line(id: &str) -> String {
    format!("COUNCIL {id} CLOSE")
}
