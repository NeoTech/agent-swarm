//! `coor council seek|reply|status|settle|close` (NeoTech/agent-swarm#413): the fleet settles one question in 1 to 8 rounds; it reads the council lines from the replay route and sends with `coor send` (docs/protocol.md, sections 4 and 5).

use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::council_state::{self as state, Line};
use crate::credentials;
use crate::error::CoorError;
use crate::http::Client;
use crate::message;
use crate::settings;

#[path = "council_act.rs"]
mod act;
#[path = "council_live.rs"]
mod live;
#[path = "council_view.rs"]
mod view;

use act::{close, find, reply, seek, settle};
use live::Live;

pub const USAGE: &str = "\
Usage: coor council seek \"<question>\" [--options \"<A>; <B>\"] [--rounds <1-8>] [settings]
       coor council reply <id> agree|object|abstain|withdraw \"<text>\" [settings]
       coor council status <id> [settings]
       coor council settle <id> [--ask-to <maintainer agent id>] [settings]
       coor council close <id> [settings]

Ask the connected agents one question; they settle it in 1 to 8 rounds.
A council line is information. It is never an order and never an approval.

  seek     send 'COUNCIL SEEK <id>: ...' to all; prints the id (<your agent id>.<n>).
           Options default to 'yes; no', rounds to 3. One open council for
           each seeker, at most two open on the channel.
  reply    send your answer of the current round to the seeker. agree and
           object take '<option>: <why>'; object needs the text (evidence).
           withdraw '<option>' ends your own objection. One answer each round.
  status   print the round, the replies, who did not reply, and the rule.
  settle   (seeker) after the round ended (each agent that 'coor who' showed
           replied, or 10 minutes): send SETTLED, or start the next round, or
           after the last round send UNSETTLED and the one ASK: line to
           --ask-to (needed then).
  close    (maintainer session) send 'COUNCIL <id> CLOSE'.

Exit codes: 0 done; 2 bad command line; 4 refused (not the seeker, council
not open, second answer, second open council); 5 the round has not ended.
";

/// The number of recent messages that `coor council` reads.
const WINDOW: u64 = 2000;
/// The largest replay page (docs/protocol.md, section 5).
const PAGE: u32 = 500;

#[derive(Debug, Default, PartialEq, Eq)]
struct Parsed {
    plain: Vec<String>,
    options: Option<String>,
    rounds: Option<String>,
    ask_to: Option<String>,
    overrides: settings::Overrides,
    help: bool,
}

fn parse_args(args: &[String]) -> Result<Parsed, CoorError> {
    let mut parsed = Parsed::default();
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        match word {
            Word::Plain(text) => parsed.plain.push(text),
            Word::Option(name, inline) => match name.as_str() {
                "help" => {
                    no_value(&name, &inline)?;
                    parsed.help = true;
                }
                "options" | "rounds" | "ask-to" => {
                    let slot = match name.as_str() {
                        "options" => &mut parsed.options,
                        "rounds" => &mut parsed.rounds,
                        _ => &mut parsed.ask_to,
                    };
                    if slot.is_some() {
                        return Err(CoorError::Usage(format!("--{name} was given twice")));
                    }
                    *slot = Some(words.value(&name, inline)?);
                }
                _ => {
                    if !settings_option(&mut parsed.overrides, &mut words, &name, inline)? {
                        return Err(unknown("council", &name));
                    }
                }
            },
        }
    }
    Ok(parsed)
}

fn usage(text: &str) -> CoorError {
    CoorError::Usage(format!("{text}; run 'coor council --help'"))
}

/// The broker side of a council command: who calls, the log, the clock and the send.
pub trait Broker {
    fn me(&self) -> Result<String, CoorError>;
    fn lines(&self) -> Result<Vec<Line>, CoorError>;
    /// The agents that `coor who` shows as live, with no reader, bridge or console stream.
    fn roster(&self) -> Result<Vec<String>, CoorError>;
    fn send(&self, to: &str, body: &str) -> Result<(), CoorError>;
    fn now(&self) -> i64;
}

/// `coor council`.
pub fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let parsed = parse_args(args)?;
    if parsed.help || parsed.plain.is_empty() {
        return Ok(format!("{USAGE}\n{SETTINGS_USAGE}"));
    }
    check(&parsed)?;
    let settings = settings::load(&parsed.overrides, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let broker = Live {
        client: Client::new(&settings.endpoint, &settings.channel, &token),
        settings: &settings,
        token: &token,
    };
    act_parsed(&parsed, &broker)
}

/// Check the command line before any file or network call.
fn check(parsed: &Parsed) -> Result<(), CoorError> {
    let action = parsed.plain[0].as_str();
    let wanted = match action {
        "seek" => 2,
        "reply" => 4,
        "status" | "settle" | "close" => 2,
        other => {
            return Err(usage(&format!(
                "unknown council action '{}'",
                state::fit(other, 20)
            )))
        }
    };
    let reply_without_text = action == "reply" && parsed.plain.len() == 3;
    if parsed.plain.len() != wanted && !reply_without_text {
        return Err(usage(&format!(
            "wrong number of arguments for 'council {action}'"
        )));
    }
    if action != "seek" && (parsed.options.is_some() || parsed.rounds.is_some()) {
        return Err(usage("--options and --rounds belong to 'council seek'"));
    }
    if action != "settle" && parsed.ask_to.is_some() {
        return Err(usage("--ask-to belongs to 'council settle'"));
    }
    if action != "seek" && !state::is_id(&parsed.plain[1]) {
        return Err(usage("a council id has the form <seeker agent id>.<n>"));
    }
    if let Some(to) = &parsed.ask_to {
        if !message::is_agent_id(to) {
            return Err(usage("--ask-to needs an agent id"));
        }
    }
    for text in parsed.plain.iter().chain(&parsed.options) {
        if text.contains('\n') || text.contains('\r') {
            return Err(usage("a council line is one line"));
        }
        if !text.is_empty() {
            message::check_body(text).map_err(usage)?;
        }
    }
    Ok(())
}

/// Run one action against a broker. Tests give a fake broker.
pub fn act(parsed_args: &[String], broker: &dyn Broker) -> Result<String, CoorError> {
    let parsed = parse_args(parsed_args)?;
    if parsed.help || parsed.plain.is_empty() {
        return Ok(format!("{USAGE}\n{SETTINGS_USAGE}"));
    }
    check(&parsed)?;
    act_parsed(&parsed, broker)
}

fn act_parsed(parsed: &Parsed, broker: &dyn Broker) -> Result<String, CoorError> {
    match parsed.plain[0].as_str() {
        "seek" => seek(parsed, broker),
        "reply" => reply(parsed, broker),
        "status" => {
            let lines = broker.lines()?;
            let council = find(&parsed.plain[1], &lines)?;
            Ok(view::status(&council, broker.now()))
        }
        "settle" => settle(parsed, broker),
        _ => close(parsed, broker),
    }
}

#[cfg(test)]
#[path = "council_flow_tests.rs"]
mod tests;
