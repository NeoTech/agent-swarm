//! The host snapshot over coor (NeoTech/agent-swarm#364): the heartbeat report of `coor monitor`, the answer to a `metrics` command, and `coor metrics <agent id>`; wire format in docs/protocol.md, section 29.

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::http::Client;
use crate::message::{self, Envelope, Reader};
use crate::settings::{self, Settings};
use crate::{credentials, features, host, host_free};

/// The broker feature of the host route.
pub const FEATURE: &str = "host-metrics";
/// The command name of a poll.
pub const COMMAND: &str = "metrics";
/// The default wait of `coor metrics` for a fresh snapshot.
pub const DEFAULT_TIMEOUT: u64 = 60;
/// A poll older than this is not answered: a replay after a restart must not send old answers.
pub const MAX_POLL_AGE: Duration = Duration::from_secs(15 * 60);

const USAGE: &str = "\
Usage: coor metrics <agent id> [--timeout <seconds>] [--json] [--jq <expression>] [settings]

Ask one agent for a fresh host snapshot and print it. The agent measures now
and answers. The order is the command 'metrics' (REQ metrics <agent id>): a
web console login, an admin or coordinator token, or the holder of
coordinator:main can send it. The answer goes to the asker.
  --timeout <s>  wait at most this long for the snapshot (default 60, 1 to 600)
  --json         print the snapshot as JSON
  --jq <expression>
                 filter the JSON snapshot (it implies --json). The poll goes
                 out before the filter runs: a filter that fails on the
                 snapshot exits 1, and the poll stays answered
";

/// True when the message is a poll for this agent: the command `metrics` with exactly this
/// agent id as its argument, or a direct `metrics` command with no argument.
pub fn is_poll(value: &Value, envelope: &Envelope, reader: &Reader) -> bool {
    let Some(agent) = reader.agent_id.as_deref() else {
        return false;
    };
    if value["kind"] != "command" || value["command"]["cmd"] != COMMAND {
        return false;
    }
    match value["command"]["args"].as_array().map(Vec::as_slice) {
        Some([only]) => only.as_str() == Some(agent),
        Some([]) => envelope.to == agent,
        _ => false,
    }
}

/// The address of the answer: the asker when it is an agent id, else `all` (a web console login).
pub fn answer_to(from: &str) -> &str {
    if message::is_agent_id(from) {
        from
    } else {
        "all"
    }
}

/// The age of a message from its broker time, by the clock of this host. `None` for a bad time.
fn age(ts: &str) -> Option<Duration> {
    let then: jiff::Timestamp = ts.parse().ok()?;
    let seconds = jiff::Timestamp::now().as_second() - then.as_second();
    Some(Duration::from_secs(u64::try_from(seconds).unwrap_or(0)))
}

/// The snapshot of this host now. With `free`, it also asks the build queue of the host for the
/// number of builds that it can start (#679). The second value says why there is no such number.
fn body(
    settings: &Settings,
    reply_to: Option<u64>,
    free: bool,
) -> Result<(Value, Option<String>), CoorError> {
    let agent = settings
        .agent_id
        .as_deref()
        .ok_or_else(|| CoorError::Config("no agent id: the host snapshot needs one".into()))?;
    let mut body = host::measure(&settings.home, &settings.channel, agent, reply_to)?;
    let source = host::load_config(&settings.home)?.free_builds;
    let why = match source.filter(|_| free).map(|source| source.read()) {
        None => None,
        Some(Ok(builds)) => {
            body["free_builds"] = json!(builds);
            None
        }
        Some(Err(why)) => Some(format!("no number of free builds: {why}")),
    };
    Ok((body, why))
}

/// Send one snapshot. The answer is the stored view of the broker, and why the number of free
/// builds is not in it.
pub fn report(
    client: &Client,
    settings: &Settings,
    reply_to: Option<u64>,
    free: bool,
) -> Result<(Value, Option<String>), CoorError> {
    let (body, why) = body(settings, reply_to, free)?;
    let answer = client.post_json("host", &body)?;
    Ok((answer["snapshot"].clone(), why))
}

/// The host snapshot state of one `coor monitor` (#364): on or off for the connection, and a
/// poll seen in the message that is being delivered. Each method gives a note, never an error.
#[derive(Debug, Default)]
pub struct MonitorHost {
    on: bool,
    /// True when the broker takes the number of free builds (#679).
    free: bool,
    /// The last note about a missing number of free builds: the same note is not repeated.
    told: Option<String>,
    poll: Option<(u64, String, String)>,
}

impl MonitorHost {
    /// At each connect: on when the broker lists the feature, the settings have an agent id
    /// and `[host] report` is not `false`.
    pub fn connect(&mut self, health: &Value, settings: &Settings) -> Option<String> {
        self.on = false;
        let listed = |name| {
            matches!(
                features::support(health, name),
                Ok(features::Support::Listed)
            )
        };
        self.free = listed(host_free::FEATURE);
        if !listed(FEATURE) || settings.agent_id.is_none() {
            return None;
        }
        match host::reports(&settings.home) {
            Ok(on) => {
                self.on = on;
                None
            }
            Err(err) => Some(format!("no host snapshot: {err}")),
        }
    }

    /// True when the connection sends heartbeat snapshots.
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// One heartbeat snapshot. A refusal of the route (403 or 404) turns it off for the connection.
    pub fn beat(&mut self, client: &Client, settings: &Settings) -> Option<String> {
        if !self.on {
            return None;
        }
        let err = match report(client, settings, None, self.free) {
            Ok((_, why)) => return self.tell(why),
            Err(err) => err,
        };
        if matches!(
            err,
            CoorError::Refused {
                status: 403 | 404,
                ..
            }
        ) {
            self.on = false;
        }
        Some(format!("could not send the host snapshot: {err}"))
    }

    /// The note about a missing number of free builds, when it is not the last one again.
    fn tell(&mut self, why: Option<String>) -> Option<String> {
        if self.told == why {
            return None;
        }
        self.told.clone_from(&why);
        why
    }

    /// Keep a poll for this agent from the message that is being delivered.
    /// A poll kept from an earlier message that did not finish delivery is dropped here.
    pub fn see(&mut self, value: &Value, envelope: &Envelope, reader: &Reader) {
        self.poll = is_poll(value, envelope, reader).then(|| {
            let ts = value["ts"].as_str().unwrap_or("").to_owned();
            (envelope.seq, envelope.from.clone(), ts)
        });
    }

    /// Answer the kept poll after the cursor moved; a failure never stops delivery.
    pub fn answer(&mut self, client: &Client, settings: &Settings, seq: u64) -> Option<String> {
        let (poll, from, ts) = self.poll.take()?;
        if poll != seq {
            return None;
        }
        let err = answer(client, settings, seq, &from, &ts, self.free).err()?;
        Some(format!("metrics poll {seq}: {err}"))
    }
}

/// Answer a poll: measure now, store the snapshot with `reply_to`, then send one message to the asker
/// with the retry key `metrics-<seq>`, so that a second run sends no second message.
pub fn answer(
    client: &Client,
    settings: &Settings,
    seq: u64,
    from: &str,
    ts: &str,
    free: bool,
) -> Result<(), CoorError> {
    if let Some(age) = age(ts).filter(|age| *age > MAX_POLL_AGE) {
        return Err(CoorError::Protocol(format!(
            "not answered: the poll is {} s old by the clock of this host (limit {} s)",
            age.as_secs(),
            MAX_POLL_AGE.as_secs()
        )));
    }
    let (text, snapshot) = match host::reports(&settings.home) {
        Ok(false) => ("METRICS refused: host report off".to_owned(), None),
        Ok(true) => match report(client, settings, Some(seq), free) {
            // The heartbeat tells why a number of free builds is missing.
            Ok((view, _)) => (format!("METRICS {}", host::summary(&view)), Some(view)),
            // Fixed words only: an error text can hold a path of this host.
            Err(_) => ("METRICS failed: no snapshot".to_owned(), None),
        },
        Err(_) => ("METRICS failed: bad [host] config".to_owned(), None),
    };
    let reply = json!({"to": answer_to(from), "kind": "msg", "body": text, "nonce": format!("metrics-{seq}"), "reply_to": seq});
    client.post_json("messages", &reply)?;
    if snapshot.is_none() {
        return Err(CoorError::Protocol(format!(
            "the metrics poll {seq} got no snapshot: {text}"
        )));
    }
    Ok(())
}

/// The words of `coor metrics`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub agent: String,
    pub timeout: u64,
    pub json: bool,
    /// `--jq` (#393): the filter of the JSON snapshot; it implies `json`.
    pub jq: Option<String>,
}

/// Parse the words after `coor metrics`. `None` means: print the help.
pub fn parse(args: &[String]) -> Result<Option<(Request, settings::Overrides)>, CoorError> {
    let mut flags = settings::Overrides::default();
    let (mut agent, mut timeout, mut json, mut jq) = (None, DEFAULT_TIMEOUT, false, None);
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        match word {
            Word::Plain(value) if agent.is_none() => agent = Some(value),
            Word::Plain(_) => {
                return Err(CoorError::Usage("coor metrics takes one agent id".into()))
            }
            Word::Option(name, inline) => match name.as_str() {
                "help" => {
                    no_value(&name, &inline)?;
                    return Ok(None);
                }
                "json" => {
                    no_value(&name, &inline)?;
                    json = true;
                }
                "jq" => crate::jq::option(&mut jq, &mut words, inline)?,
                "timeout" => {
                    timeout = words
                        .value(&name, inline)?
                        .parse()
                        .ok()
                        .filter(|t| (1..=600).contains(t))
                        .ok_or_else(|| {
                            CoorError::Usage("--timeout must be 1 to 600 seconds".into())
                        })?;
                }
                _ if settings_option(&mut flags, &mut words, &name, inline.clone())? => {}
                _ => return Err(unknown("metrics", &name)),
            },
        }
    }
    let Some(agent) = agent else {
        return Ok(None);
    };
    if !message::is_agent_id(&agent) {
        return Err(CoorError::Usage("coor metrics needs an agent id".into()));
    }
    Ok(Some((
        Request {
            agent,
            timeout,
            json: json || jq.is_some(),
            jq,
        },
        flags,
    )))
}

/// The snapshot that answers the poll `seq`, if the read has it.
/// The newest snapshot, then the kept poll answers (`answers`), so that a later heartbeat
/// snapshot does not hide the answer.
pub fn fresh(read: &Value, seq: u64) -> Option<&Value> {
    let answers = read["answers"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    std::iter::once(&read["snapshot"])
        .chain(answers)
        .find(|snapshot| snapshot["reply_to"].as_u64() == Some(seq))
}

/// Wait for the snapshot of the poll `seq`. `read` gets the stored snapshot of the agent.
pub fn wait_for(
    seq: u64,
    timeout: Duration,
    pause: Duration,
    read: &mut dyn FnMut() -> Result<Value, CoorError>,
) -> Result<Value, Option<Value>> {
    let end = Instant::now() + timeout;
    let mut last = None;
    loop {
        match read() {
            Ok(value) => {
                if let Some(snapshot) = fresh(&value, seq) {
                    return Ok(snapshot.clone());
                }
                last = Some(value["snapshot"].clone()).filter(|s| !s.is_null());
            }
            Err(err) => eprintln!("coor metrics: {err}"),
        }
        if Instant::now() + pause > end {
            return Err(last);
        }
        std::thread::sleep(pause);
    }
}

/// The timeout error: it names the last snapshot and its stale mark, never a guess.
pub fn timeout_error(agent: &str, timeout: u64, last: Option<&Value>) -> CoorError {
    let known = match last {
        None => "the broker has no snapshot of it".to_owned(),
        Some(view) => format!(
            "its last snapshot is {} s old{}",
            view["age_ms"].as_u64().unwrap_or(0) / 1000,
            if view["stale"] == true {
                " (stale)"
            } else {
                ""
            }
        ),
    };
    CoorError::BrokerUnreachable(format!(
        "no fresh host snapshot from {agent} within {timeout} s; {known}"
    ))
}

/// Run `coor metrics`.
pub fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let Some((request, flags)) = parse(args)? else {
        return Ok(format!("{USAGE}\n{SETTINGS_USAGE}"));
    };
    let settings = settings::load(&flags, env)?;
    features::require_on(&settings.endpoint, FEATURE)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let client = Client::new(&settings.endpoint, &settings.channel, &token);
    let nonce = message::new_nonce().map_err(CoorError::Io)?;
    let order = json!({
        "to": request.agent,
        "kind": "command",
        "command": {"cmd": COMMAND, "args": [request.agent]},
        "body": format!("REQ metrics {}", request.agent),
        "nonce": nonce,
    });
    let stored = client.post_json("messages", &order)?;
    let seq = stored["seq"]
        .as_u64()
        .ok_or_else(|| CoorError::Protocol("the broker answer has no seq".into()))?;
    let path = format!("host?agent={}", request.agent);
    let mut read = || client.get_json(&path);
    let wait = Duration::from_secs(request.timeout);
    match wait_for(seq, wait, Duration::from_secs(2), &mut read) {
        Ok(snapshot) if request.json => {
            crate::jq::filter_text(request.jq.as_deref(), format!("{snapshot}\n"))
        }
        Ok(snapshot) => Ok(format!("{} {}\n", request.agent, host::summary(&snapshot))),
        Err(last) => Err(timeout_error(
            &request.agent,
            request.timeout,
            last.as_ref(),
        )),
    }
}

#[cfg(test)]
#[path = "host_poll_tests.rs"]
mod tests;
