//! `coor status` and the listener rule of NeoTech/agent-swarm#268: an agent reports its loop state, and `coor monitor` sets `stopped` on HOLD, STOP or FREEZE and clears it on GO; wire format in docs/protocol.md ("Agent status"), RFC 3339 times.
use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::http::Client;
use crate::install::clock::utc_text;
use crate::message::{self, Reader};
use crate::{credentials, settings};
use serde_json::{json, Map, Value};
use std::time::{SystemTime, UNIX_EPOCH};

pub const USAGE: &str = "\
Usage: coor status set <state> [--until <time>] [--text <short text>] [--last-result <line>] [--watch <file>] [settings]
       coor status clear [--only <state>] [settings]
<state>: session, sleeping, limited, stopped, waiting or ready.
--until: an RFC 3339 time (2026-12-03T09:43:00Z) or a time from now (+20m, +2h).
--text and --last-result: the first line, at most 200 characters; a longer line is cut.
--last-result stays on the broker until a new one replaces it.
--watch <file>: only for `set session`. `coor monitor` reads the size of the file at each heartbeat. The broker marks
  the session as stalled when the file did not grow for 20 minutes (`[watch] stall_minutes` in config.toml; 0 = off).
  The path stays on this host; the broker gets only the age of the last growth.
clear --only <state>: clear only when the state is <state>.
";

/// Each state of the broker (worker/src/agent_status.ts).
pub const STATES: [&str; 6] = [
    "session", "sleeping", "limited", "stopped", "waiting", "ready",
];
/// The most characters of a text field (UTF-16 units, as the broker counts them).
const MAX_TEXT: usize = 200;

/// One parsed `coor status` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// POST the status body.
    Set(Value),
    /// POST the status body of a watched session, then keep the path of the file on this host (#387).
    SetWatched { body: Value, file: String },
    /// DELETE the state, optionally only from one state.
    Clear(Option<String>),
}

/// The first line of `value`, trimmed and cut to 200 characters. A token or an empty line is a usage error.
pub fn one_line(name: &str, value: &str) -> Result<String, CoorError> {
    let line = value.lines().next().unwrap_or("").trim();
    let line: String = line.chars().filter(|c| !c.is_control()).collect();
    // The token check reads the whole line: a cut could split a token and hide it.
    if message::contains_token(&line) {
        return Err(CoorError::Usage(format!(
            "--{name} holds a token; a token never goes to the broker"
        )));
    }
    if line.is_empty() {
        return Err(CoorError::Usage(format!("--{name} needs a text")));
    }
    if line.encode_utf16().count() <= MAX_TEXT {
        return Ok(line);
    }
    let mut cut = String::new();
    for c in line.chars() {
        if cut.encode_utf16().count() + c.len_utf16() > MAX_TEXT - 1 {
            break;
        }
        cut.push(c);
    }
    let mut cut = cut.trim_end().to_owned();
    cut.push('…');
    Ok(cut)
}

/// The `--until` time: RFC 3339 text as given (the broker checks it), or `+<n>m` / `+<n>h` from the clock of this machine.
pub fn until(value: &str, now_seconds: u64) -> Result<String, CoorError> {
    let bad =
        || CoorError::Usage("--until needs an RFC 3339 time or +<minutes>m or +<hours>h".into());
    if let Some(rest) = value.strip_prefix('+') {
        let (number, unit) = match (rest.strip_suffix('m'), rest.strip_suffix('h')) {
            (Some(number), _) => (number, 60),
            (_, Some(number)) => (number, 3_600),
            _ => return Err(bad()),
        };
        let count: u64 = number.parse().map_err(|_| bad())?;
        let seconds = count
            .checked_mul(unit)
            .filter(|s| *s <= 30 * 86_400)
            .ok_or_else(bad)?;
        return Ok(utc_text(now_seconds.saturating_add(seconds)));
    }
    let shape = value.len() <= 40
        && value.is_ascii()
        && value.as_bytes().get(10) == Some(&b'T')
        && (value.ends_with('Z') || value.rfind(['+', '-']).is_some_and(|i| i > 10));
    if shape {
        Ok(value.to_owned())
    } else {
        Err(bad())
    }
}

fn state(value: &str) -> Result<String, CoorError> {
    if STATES.contains(&value) {
        Ok(value.to_owned())
    } else {
        Err(CoorError::Usage(format!(
            "unknown state '{}'; use one of {}",
            message_safe(value),
            STATES.join(", ")
        )))
    }
}

fn message_safe(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).take(32).collect()
}

/// Parse the words after `coor status`. `None` means: print the help.
pub fn parse(
    args: &[String],
    now_seconds: u64,
) -> Result<Option<(Action, settings::Overrides)>, CoorError> {
    let mut overrides = settings::Overrides::default();
    let mut plain = Vec::new();
    let mut fields = Map::new();
    let mut only = None;
    let mut watch = None;
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        match word {
            Word::Plain(value) => plain.push(value),
            Word::Option(name, inline) if name == "help" => {
                no_value(&name, &inline)?;
                return Ok(None);
            }
            Word::Option(name, inline) => match name.as_str() {
                "until" => {
                    let value = words.value(&name, inline)?;
                    fields.insert("until".into(), json!(until(&value, now_seconds)?));
                }
                "text" | "last-result" => {
                    let value = words.value(&name, inline)?;
                    let key = if name == "text" {
                        "text"
                    } else {
                        "last_result"
                    };
                    fields.insert(key.into(), json!(one_line(&name, &value)?));
                }
                "only" => only = Some(state(&words.value(&name, inline)?)?),
                "watch" => watch = Some(crate::watch::absolute(&words.value(&name, inline)?)?),
                _ if settings_option(&mut overrides, &mut words, &name, inline.clone())? => {}
                _ => return Err(unknown("status", &name)),
            },
        }
    }
    let action = match plain.as_slice() {
        [] => return Ok(None),
        [verb, value] if verb == "set" && only.is_none() => {
            let state = state(value)?;
            fields.insert("state".into(), json!(state));
            match watch {
                Some(file) if state == "session" => {
                    fields.insert("watch".into(), json!(true));
                    Action::SetWatched {
                        body: Value::Object(fields),
                        file,
                    }
                }
                Some(_) => {
                    return Err(CoorError::Usage(
                        "--watch is only for `coor status set session`".into(),
                    ))
                }
                None => Action::Set(Value::Object(fields)),
            }
        }
        [verb] if verb == "clear" && fields.is_empty() && watch.is_none() => Action::Clear(only),
        _ => return Err(CoorError::Usage(USAGE.into())),
    };
    Ok(Some((action, overrides)))
}

/// Send one action to the broker. The answer is the status that the broker stored.
pub fn apply(client: &Client, action: &Action) -> Result<Value, CoorError> {
    match action {
        Action::Set(body) | Action::SetWatched { body, .. } => client.post_json("status", body),
        Action::Clear(None) => client.delete_json("status"),
        Action::Clear(Some(only)) => client.delete_json(&format!("status?only={only}")),
    }
}

/// Run `coor status`.
pub fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let Some((action, overrides)) = parse(args, now)? else {
        return Ok(format!("{USAGE}\n{SETTINGS_USAGE}"));
    };
    let settings = settings::load(&overrides, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let client = Client::new(&settings.endpoint, &settings.channel, &token);
    // Issue #387: the stall limit comes from config.toml; the path of the watch file never goes to the broker.
    let action = match action {
        Action::SetWatched { mut body, file } => {
            if settings.agent_id.is_none() {
                return Err(CoorError::Config(
                    "--watch needs an agent id: `coor monitor` sends the progress of the agent"
                        .into(),
                ));
            }
            body["stall_min"] = json!(crate::watch::stall_minutes(&settings.home)?);
            Action::SetWatched { body, file }
        }
        other => other,
    };
    let answer = apply(&client, &action)?;
    if let Some(agent) = settings.agent_id.as_deref() {
        let record = crate::watch::record_path(&settings.home, &settings.channel, agent);
        match &action {
            Action::SetWatched { file, .. } => crate::watch::save(&record, file)?,
            // A new status without a watch, or a clear, ends the watch of the old session.
            Action::Set(_) | Action::Clear(None) => crate::watch::forget(&record)?,
            Action::Clear(Some(_)) => {}
        }
    }
    // Issue #532: an agent that a pin holds says so.
    let pinned = crate::pin::status_line(&settings.home);
    let text = match (&action, answer["cleared"].as_bool()) {
        (Action::Clear(_), Some(false)) => "Status not changed.\n".into(),
        (Action::Clear(_), _) => "Status cleared.\n".into(),
        (Action::Set(_) | Action::SetWatched { .. }, _) => format!(
            "Status: {}\n",
            answer["status"]["state"].as_str().unwrap_or("set")
        ),
    };
    Ok(text + &pinned)
}

/// What a message to this agent does to its status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    /// HOLD, STOP, FREEZE or pause: set `stopped` with this text (`HOLD from <sender>`).
    Stop(String),
    /// GO or resume: clear the state if it is `stopped`.
    Go,
}

/// The stop words, in capitals. `pause` stops only as a typed command. This is the one list of them for the
/// status and for the preflight gate of `coor wrap` (#541).
pub fn is_stop_word(word: &str, command: bool) -> bool {
    matches!(word, "HOLD" | "STOP" | "FREEZE") || command && word == "PAUSE"
}

/// The first word of a text message, with no `: . , ! ;` after it.
pub fn first_word(body: &str) -> Option<&str> {
    let first = body.split_whitespace().next()?;
    Some(first.trim_end_matches([':', '.', ',', '!', ';']))
}

/// The listener rule. A message counts only when it is for this agent and from a different sender. A typed
/// command (direct, `all` or a group of this agent) `hold`, `stop`, `freeze` or `pause` stops, `go` or `resume`
/// clears; with arguments it must name this agent. A direct text message counts when its first word is `HOLD`,
/// `STOP`, `FREEZE` or `GO` in capitals (one of `: . , ! ;` after the word is allowed). A text message to `all`
/// or a group does not count: its text can name a different agent. The message is data: the monitor only
/// reports it, it obeys nothing.
pub fn signal(value: &Value, envelope: &message::Envelope, reader: &Reader) -> Option<Signal> {
    let agent = reader.agent_id.as_deref()?;
    let to_me = Reader {
        all: false,
        ..reader.clone()
    };
    if !to_me.wants(envelope) {
        return None;
    }
    let command = value["kind"] == "command";
    let word = match value["kind"].as_str() {
        Some("command") => {
            let args = value["command"]["args"].as_array()?;
            if !args.is_empty() && !args.iter().any(|a| a.as_str() == Some(agent)) {
                return None;
            }
            value["command"]["cmd"].as_str()?.to_ascii_uppercase()
        }
        Some("msg") if envelope.to == agent => first_word(value["body"].as_str()?)?.to_owned(),
        _ => return None,
    };
    match word.as_str() {
        stop if is_stop_word(stop, command) => {
            Some(Signal::Stop(format!("{word} from {}", envelope.from)))
        }
        "GO" => Some(Signal::Go),
        "RESUME" if command => Some(Signal::Go),
        _ => None,
    }
}

/// The broker action of a signal.
pub fn signal_action(signal: &Signal) -> Action {
    match signal {
        Signal::Stop(text) => Action::Set(json!({ "state": "stopped", "text": text })),
        Signal::Go => Action::Clear(Some("stopped".into())),
    }
}

/// Send the action of a signal. A failure is one diagnostic line for `coor monitor`, never an error.
pub fn report(client: &Client, signal: &Signal) -> Option<String> {
    let what = match signal {
        Signal::Stop(text) => format!("set the status stopped ({text})"),
        Signal::Go => "clear the status stopped".into(),
    };
    apply(client, &signal_action(signal))
        .err()
        .map(|err| format!("could not {what}: {err}"))
}

/// The status action of a preflight result (#265): a WAIT sets `waiting` with `preflight WAIT: <reason>`, a READY clears
/// `waiting` only. A READY never clears `stopped`, `limited` or `session`: those states have other owners.
pub fn preflight_action(wait_reason: Option<&str>) -> Action {
    match wait_reason {
        Some(reason) => {
            let text = one_line("text", &format!("preflight WAIT: {reason}"))
                .unwrap_or_else(|_| "preflight WAIT".into());
            Action::Set(json!({ "state": "waiting", "text": text }))
        }
        None => Action::Clear(Some("waiting".into())),
    }
}

/// Send the status of a preflight result. A failure is one diagnostic line, never an error: the result stands.
pub fn report_preflight(client: &Client, wait_reason: Option<&str>) -> Option<String> {
    apply(client, &preflight_action(wait_reason))
        .err()
        .map(|err| format!("could not report the preflight status: {err}"))
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod tests;
