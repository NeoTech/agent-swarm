//! `coor queue build take|release|list` of NeoTech/agent-swarm#389: the build slots of docs/protocol.md (section 30), the wait for a place in the line and the result file. The wire format is the broker route `.../build`.
use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::http::Client;
use crate::queue_build_text::{format_list, format_release, format_slot, is_host_label, slot_of};
use crate::{credentials, settings};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const USAGE: &str = "\
Usage: coor queue build take [--host <label> | --any] [--wait [--timeout <seconds>]] [--result-file <path>] [--json] [settings]
       coor queue build release [--json] [settings]
       coor queue build list [--json] [--jq <expression>] [settings]
take:    ask for a build slot (the lease file:build/<host>/<n>). Exit 0 and the slot on one line when you hold it.
         Without --wait a full fleet is exit 5 (no slot now). With --wait the command asks again every 5 seconds
         and holds a place in the waiting line (first come first served) until it gets a slot or the timeout
         ends it (exit 5; default 900 seconds, at most 86400).
         Keep the slot with 'coor lease heartbeat' (or the monitor) while the build runs.
         --result-file <path>: write the state to this file as JSON for an agent that does not read the output:
         {\"state\":\"waiting\",\"position\":N,\"waited_s\":S}, then {\"state\":\"granted\",\"key\":...,\"host\":...,
         \"slot\":N,\"lease_id\":...,\"expires_at\":...} or {\"state\":\"timeout\"} or {\"state\":\"refused\",\"code\":...}.
         The file never holds a token.
release: free your slot and leave the waiting line. Nothing to free is not an error.
list:    the hosts with limit, maximum and used slots, who holds each slot, and the waiting line.
         --jq <expression> filters the JSON answer of list (it implies --json); take and release refuse it.
The host decides its limit: [host] build_limit in config.toml is \"off\" (the default: no limit, a slot is only a
record of who builds where), a number, or \"load\" (the broker sets the limit from the load of the host).
A slot does not run the build.
";

/// The time between two asks of a waiting agent. The broker drops a waiting entry after 120 seconds without an ask.
pub const POLL: Duration = Duration::from_secs(5);
pub const DEFAULT_WAIT_SECS: u64 = 900;
pub const MAX_WAIT_SECS: u64 = 86_400;

/// One parsed `take`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Take {
    pub host: Option<String>,
    pub any: bool,
    pub wait: bool,
    pub timeout_secs: u64,
    pub result_file: Option<PathBuf>,
    pub json: bool,
}

/// One parsed `coor queue build` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Take(Take),
    Release(bool),
    List(bool),
}

/// Parse the words after `coor queue build`. `None` means: print the help.
#[cfg(test)]
pub fn parse(args: &[String]) -> Result<Option<(Action, settings::Overrides)>, CoorError> {
    Ok(parse_jq(args)?.map(|(action, overrides, _)| (action, overrides)))
}

/// One parsed `coor queue build` command with the `--jq` expression of `list` (#393).
pub type Parsed = (Action, settings::Overrides, Option<String>);

/// Parse the words after `coor queue build` with `--jq`. Only `list` takes it, and it implies `--json`.
pub fn parse_jq(args: &[String]) -> Result<Option<Parsed>, CoorError> {
    let mut jq = None;
    let mut overrides = settings::Overrides::default();
    let mut plain = Vec::new();
    let mut take = Take {
        host: None,
        any: false,
        wait: false,
        timeout_secs: DEFAULT_WAIT_SECS,
        result_file: None,
        json: false,
    };
    let (mut any, mut timeout_set) = (false, false);
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        match word {
            Word::Plain(value) => plain.push(value),
            Word::Option(name, inline) => match name.as_str() {
                "help" => {
                    no_value(&name, &inline)?;
                    return Ok(None);
                }
                "json" | "any" | "wait" => {
                    no_value(&name, &inline)?;
                    match name.as_str() {
                        "json" => take.json = true,
                        "any" => any = true,
                        _ => take.wait = true,
                    }
                }
                "host" => {
                    let host = words.value(&name, inline)?;
                    if !is_host_label(&host) {
                        return Err(CoorError::Usage(
                            "--host needs a host label: a-z, 0-9 and -, at most 32 characters"
                                .into(),
                        ));
                    }
                    take.host = Some(host);
                }
                "timeout" => {
                    let text = words.value(&name, inline)?;
                    take.timeout_secs = text
                        .parse::<u64>()
                        .ok()
                        .filter(|n| (1..=MAX_WAIT_SECS).contains(n))
                        .ok_or_else(|| {
                            CoorError::Usage(format!(
                                "--timeout needs a number of seconds from 1 to {MAX_WAIT_SECS}"
                            ))
                        })?;
                    timeout_set = true;
                }
                "result-file" => {
                    take.result_file = Some(PathBuf::from(words.value(&name, inline)?));
                }
                "jq" => crate::jq::option(&mut jq, &mut words, inline)?,
                _ => {
                    if !settings_option(&mut overrides, &mut words, &name, inline)? {
                        return Err(unknown("queue build", &name));
                    }
                }
            },
        }
    }
    take.any = any;
    if any && take.host.is_some() {
        return Err(CoorError::Usage("use --host or --any, not both".into()));
    }
    if timeout_set && !take.wait {
        return Err(CoorError::Usage("--timeout needs --wait".into()));
    }
    let is_take = plain.first().is_some_and(|v| v == "take");
    if !is_take
        && (any || take.host.is_some() || take.wait || timeout_set || take.result_file.is_some())
    {
        return Err(CoorError::Usage(
            "--host, --any, --wait, --timeout and --result-file belong to 'take'".into(),
        ));
    }
    // #393: take and release change the slots first; only list takes --jq.
    if jq.is_some() && !matches!(plain.as_slice(), [verb] if verb == "list") {
        return Err(crate::jq::only_for("coor queue build list"));
    }
    let action = match plain.as_slice() {
        [] => return Ok(None),
        [verb] if verb == "take" => Action::Take(take),
        [verb] if verb == "release" => Action::Release(take.json),
        [verb] if verb == "list" => Action::List(take.json || jq.is_some()),
        _ => return Err(CoorError::Usage(USAGE.into())),
    };
    Ok(Some((action, overrides, jq)))
}

/// The broker calls of `take` and `release`. A test gives a fake.
pub trait Broker {
    fn take(&self, body: &Value) -> Result<Value, CoorError>;
    /// Free the slot of the caller and leave the line (`DELETE .../build`). Only `release` and a slot that the command itself holds use it.
    fn leave(&self) -> Result<Value, CoorError>;
    /// Leave the line only (`DELETE .../build?scope=line`). It never frees a slot, so an error path of `take` uses it: a refusal such as `build_held` says that the caller holds a slot.
    fn leave_line(&self) -> Result<Value, CoorError>;
}

impl Broker for Client {
    fn take(&self, body: &Value) -> Result<Value, CoorError> {
        self.post_json("build", body)
    }
    fn leave(&self) -> Result<Value, CoorError> {
        self.delete_json("build")
    }
    fn leave_line(&self) -> Result<Value, CoorError> {
        self.delete_json("build?scope=line")
    }
}

/// Write the result file in one step: a temporary file next to it, then a rename. A reader never sees half a file.
pub fn write_result(path: &Path, state: &Value) -> Result<(), CoorError> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    let text = format!("{state}\n");
    let io = |what: &str, err: std::io::Error| {
        CoorError::Io(format!(
            "cannot {what} the result file {}: {err}",
            path.display()
        ))
    };
    std::fs::write(&temporary, text).map_err(|err| io("write", err))?;
    std::fs::rename(&temporary, path).map_err(|err| io("replace", err))
}

fn put(take: &Take, state: Value) -> Result<(), CoorError> {
    take.result_file
        .as_deref()
        .map_or(Ok(()), |path| write_result(path, &state))
}

/// A full fleet is "no work now" (exit 5): the caller asks again. Other refusals stay as they are.
fn map_error(err: CoorError) -> CoorError {
    match &err {
        CoorError::Refused { code, .. } if code == "build_full" => {
            CoorError::NoWork(err.to_string())
        }
        _ => err,
    }
}

/// Take a slot. With `wait` it asks again after each `poll` until it has a slot or `timeout_secs` have passed (the
/// sum of the waits; the clock is not read). `note` gets one progress line for each ask that is queued.
pub fn take_slot(
    broker: &dyn Broker,
    take: &Take,
    sleep: &dyn Fn(Duration),
    note: &mut dyn FnMut(&str),
) -> Result<Value, CoorError> {
    let mut body = json!({});
    if let Some(host) = &take.host {
        body["host"] = json!(host);
    }
    if take.any {
        body["any"] = json!(true);
    }
    if take.wait {
        body["wait"] = json!(true);
    }
    let mut waited = 0u64;
    loop {
        let answer = match broker.take(&body) {
            Ok(answer) => answer,
            // A lost answer of a waiting agent: the entry stays 120 seconds, so ask again.
            Err(err) if take.wait && err.is_transient() && waited < take.timeout_secs => {
                note(&format!("coor queue build: {err}; asking again"));
                sleep(POLL);
                waited += POLL.as_secs();
                continue;
            }
            Err(err) => {
                // Leave the line first, so a result file that cannot be written does not keep the entry.
                if take.wait {
                    let _ = broker.leave_line();
                }
                if let CoorError::Refused { code, .. } = &err {
                    // The refusal is the error to report; a result file error must not hide it.
                    if let Err(io) = put(take, json!({"state": "refused", "code": code})) {
                        note(&io.to_string());
                    }
                }
                return Err(map_error(err));
            }
        };
        if answer["queued"] != true {
            let slot = match slot_of(&answer) {
                Ok(slot) => slot,
                Err(err) => {
                    // The answer is not a slot that this command can name: free what the broker may have given.
                    let _ = broker.leave();
                    return Err(err);
                }
            };
            let state = json!({"state": "granted", "key": slot.key, "host": slot.host,
                "slot": slot.n, "lease_id": slot.lease_id, "expires_at": slot.expires_at});
            // A slot that the result file cannot report must not stay held: free it, then say why.
            if let Err(err) = put(take, state) {
                let _ = broker.leave();
                return Err(err);
            }
            return Ok(answer);
        }
        let position = answer["position"]
            .as_u64()
            .filter(|p| *p >= 1)
            .ok_or_else(|| {
                CoorError::Protocol("the build answer has no valid place in the line".into())
            })?;
        if !take.wait {
            let _ = broker.leave_line();
            return Err(CoorError::Protocol(
                "the broker queued a take that did not wait".into(),
            ));
        }
        if waited >= take.timeout_secs {
            let _ = broker.leave_line();
            put(take, json!({"state": "timeout", "waited_s": waited}))?;
            return Err(CoorError::NoWork(format!(
                "no build slot after {waited} seconds; you left the waiting line"
            )));
        }
        let state = json!({"state": "waiting", "position": position, "waited_s": waited});
        // A result file that cannot be written ends the command: leave the line, so a dead entry does not hold the head.
        if let Err(err) = put(take, state) {
            let _ = broker.leave_line();
            return Err(err);
        }
        note(&format!("coor queue build: place {position} in the line"));
        sleep(POLL);
        waited += POLL.as_secs();
    }
}

fn print(answer: &Value, token: &crate::credentials::Token) -> Result<String, CoorError> {
    let text = serde_json::to_string(answer)
        .map_err(|_| CoorError::Protocol("cannot print the build answer".into()))?;
    Ok(format!("{}\n", token.scrub(&text)))
}

/// Run `coor queue build`.
pub fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let Some((action, overrides, jq)) = parse_jq(args)? else {
        return Ok(format!("{USAGE}\n{SETTINGS_USAGE}"));
    };
    let settings = settings::load(&overrides, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let client = Client::new(&settings.endpoint, &settings.channel, &token);
    match action {
        Action::Take(take) => {
            let answer = take_slot(&client, &take, &std::thread::sleep, &mut |line| {
                eprintln!("{}", crate::shown::shown(&token.scrub(line)))
            })?;
            if take.json {
                return print(&answer, &token);
            }
            Ok(token.scrub(&format_slot(&slot_of(&answer)?)))
        }
        Action::Release(json) => {
            let answer = client.leave()?;
            if json {
                return print(&answer, &token);
            }
            Ok(format_release(&answer)?)
        }
        Action::List(json) => {
            let answer = client.get_json("build")?;
            if json {
                return crate::jq::filter_text(jq.as_deref(), print(&answer, &token)?);
            }
            Ok(format_list(&answer)?)
        }
    }
}

#[cfg(test)]
#[path = "queue_build_tests.rs"]
mod tests;
