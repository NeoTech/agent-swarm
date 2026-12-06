//! `coor monitor`: one stdout line for each message, cursor replay, reconnect with backoff, heartbeat; behaviour from NeoTech/agent-swarm#3 and docs/protocol.md (sections 5 and 8).

use std::io::Write;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::credentials::Token;
use crate::cursor::{self, Cursor};
use crate::error::{one_line, CoorError};
use crate::http::{self, Client};
use crate::message::{self, Reader, Refusal};
use crate::settings::Settings;
use crate::status;
use crate::{features, host_poll};
use crate::stream::{Incoming, Stream};

#[path = "monitor_replay.rs"]
mod replay;
use replay::CatchUp;

/// The longest wait of one read. It bounds the time to see a dead stream.
const MAX_READ_WAIT: Duration = Duration::from_secs(30);

/// The times of the monitor loop. Tests use short values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timings {
    /// The time between heartbeats (docs/protocol.md: 5 minutes).
    pub heartbeat: Duration,
    /// The first wait before a reconnect.
    pub backoff_min: Duration,
    /// The longest wait before a reconnect.
    pub backoff_max: Duration,
    /// The limit of the TCP connection and of the stream handshake.
    pub connect: Duration,
}

impl Default for Timings {
    fn default() -> Timings {
        Timings {
            heartbeat: Duration::from_secs(300),
            backoff_min: Duration::from_secs(1),
            backoff_max: Duration::from_secs(60),
            connect: Duration::from_secs(15),
        }
    }
}

/// What `coor monitor` does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MonitorOptions {
    /// Stop after this number of printed messages (`--once` is 1).
    pub limit: Option<u64>,
    /// Print each message of the channel, not only the ones for this agent.
    pub all: bool,
    /// Set the cursor to this sequence number before the start.
    pub from: Option<u64>,
    pub timings: Timings,
    /// `coor agent run` (#330): a cursor that the stream refuses as too far
    /// behind jumps forward to the last page and names the skipped range.
    pub skip_backlog: bool,
    /// `coor agent run` (#330): send no status change on HOLD or GO; the
    /// loop sets the status by its own scope rules.
    pub no_status: bool,
}

struct Session<'a> {
    settings: &'a Settings,
    token: &'a Token,
    client: Client,
    cursor: Cursor,
    reader: Reader,
    timings: &'a Timings,
    skip_backlog: bool,
    no_status: bool,
    remaining: Option<u64>,
    /// True when the last connection gave one frame or more. Only then the
    /// reconnect wait starts again at its smallest value, so a broker that
    /// accepts and then drops each connection does not get a request storm.
    healthy: bool,
    /// Issue #364: send a host snapshot at the connect and at each heartbeat. Off when the
    /// broker does not list `host-metrics`, the agent has no id, or `[host] report = false`.
    host: bool,
    out: &'a mut dyn Write,
    diag: &'a mut dyn Write,
}

/// Run the monitor. It returns `Ok` only when `limit` messages were printed.
/// A lost connection is not an error: the monitor writes one diagnostic line
/// and connects again. An error that a new attempt cannot repair (a refused
/// token, a bad cursor file, a second monitor on the same cursor, a message
/// of a newer protocol, a closed stdout) ends the monitor.
pub fn run(
    settings: &Settings,
    token: &Token,
    options: &MonitorOptions,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    let mut cursor = Cursor::open(&settings.home, &settings.channel)?;
    if let Some(from) = options.from {
        cursor.set(from)?;
    }
    let mut session = Session {
        settings,
        token,
        client: Client::new(&settings.endpoint, &settings.channel, token),
        cursor,
        reader: Reader {
            agent_id: settings.agent_id.clone(),
            groups: settings.groups.clone(),
            all: options.all,
        },
        timings: &options.timings,
        skip_backlog: options.skip_backlog,
        no_status: options.no_status,
        remaining: options.limit,
        healthy: false,
        host: false,
        out,
        diag,
    };
    if session.remaining == Some(0) {
        return Ok(());
    }
    if let Some(warning) = cursor::folder_warning(&settings.home) {
        session.note(&warning);
    }
    let mut backoff = options.timings.backoff_min;
    loop {
        session.healthy = false;
        let err = match session.connect_and_read() {
            Ok(()) => return Ok(()),
            Err(err) => err,
        };
        // A cursor far behind: page the backlog, then subscribe again (#318).
        let err = if replay::is_backlog_refusal(&err) {
            match session.catch_up() {
                Ok(CatchUp::Done) => return Ok(()),
                Ok(CatchUp::Moved) => continue,
                Ok(CatchUp::Stuck) => {
                    session.note("the catch-up with replay pages did not move the cursor");
                    err
                }
                Err(catch_up_err) => catch_up_err,
            }
        } else {
            err
        };
        if !err.is_transient() {
            if let Some(hint) = cursor::too_large_hint(&err, session.cursor.path()) {
                for line in hint.lines() {
                    session.note(line);
                }
            }
            return Err(err);
        }
        if session.healthy {
            backoff = options.timings.backoff_min;
        }
        let wait = with_jitter(backoff, options.timings.backoff_max);
        session.note(&format!(
            "{err}; the next attempt is in {:.1} s",
            wait.as_secs_f64()
        ));
        std::thread::sleep(wait);
        backoff = (backoff * 2).min(options.timings.backoff_max);
    }
}

/// Add at most 25 % to a wait, so that many monitors do not connect at the
/// same moment after a broker restart.
fn with_jitter(wait: Duration, max: Duration) -> Duration {
    let mut byte = [0u8; 1];
    match getrandom::fill(&mut byte) {
        Ok(()) => jittered_wait(wait, max, byte[0]),
        Err(_) => wait.min(max),
    }
}

impl Session<'_> {
    fn note(&mut self, text: &str) {
        // A failed write to stderr must not stop the monitor.
        let _ = writeln!(self.diag, "coor monitor: {}", one_line(text));
        let _ = self.diag.flush();
    }

    fn flush_outbox(&mut self) {
        if let Err(err) =
            crate::outbox::flush_limit(self.settings, self.token, &mut std::io::sink(), 1)
        {
            self.note(&format!("pending sends remain: {err}"));
        }
    }

    /// True when this connection sends host snapshots (#364).
    fn wants_host(&mut self, health: &Value) -> bool {
        let listed = matches!(
            features::support(health, host_poll::FEATURE),
            Ok(features::Support::Listed)
        );
        if !listed || self.settings.agent_id.is_none() {
            return false;
        }
        match crate::host::reports(&self.settings.home) {
            Ok(on) => on,
            Err(err) => {
                self.note(&format!("no host snapshot: {err}"));
                false
            }
        }
    }

    /// Send one host snapshot. A refusal of the route turns the snapshot off for this connection.
    fn host_heartbeat(&mut self) {
        if !self.host {
            return;
        }
        if let Err(err) = host_poll::report(&self.client, self.settings, None) {
            if matches!(err, CoorError::Refused { status: 403 | 404, .. }) {
                self.host = false;
            }
            self.note(&format!("could not send the host snapshot: {err}"));
        }
    }

    fn position(&self) -> u64 {
        self.cursor.get().unwrap_or(0)
    }

    /// One connection: subscribe after the cursor, then read until the
    /// connection ends (`Err`) or the message limit is reached (`Ok`).
    fn connect_and_read(&mut self) -> Result<(), CoorError> {
        let health = http::compatible_health(&self.settings.endpoint)?;
        self.host = self.wants_host(&health);
        if self.cursor.get().is_none() {
            // First run for this channel: start at the newest message. The
            // broker supplies an earlier position for an unread direct message.
            let page = self.client.replay(0, 1)?;
            self.cursor.set(page.inbox_after.unwrap_or(page.last_seq))?;
            if page.inbox_after.is_some() && self.fill_gap(page.last_seq + 1)? {
                return Ok(());
            }
        }
        let mut stream = Stream::connect(
            &self.settings.endpoint,
            &self.settings.channel,
            self.token,
            self.timings.connect,
        )?;
        stream.send_json(&json!({"op": "subscribe", "after": self.position()}))?;
        self.flush_outbox();
        self.host_heartbeat();
        let idle_limit = self.timings.heartbeat * 2 + self.timings.connect;
        let mut last_seen = Instant::now();
        let mut next_heartbeat = Instant::now() + self.timings.heartbeat;
        loop {
            let now = Instant::now();
            if now >= next_heartbeat {
                stream.send_json(&json!({"op": "heartbeat"}))?;
                stream.ping()?;
                self.flush_outbox();
                self.host_heartbeat();
                next_heartbeat = now + self.timings.heartbeat;
            }
            if now.duration_since(last_seen) > idle_limit {
                return Err(CoorError::BrokerUnreachable(
                    "the broker did not answer two heartbeats".into(),
                ));
            }
            let wait = next_heartbeat
                .saturating_duration_since(now)
                .min(MAX_READ_WAIT);
            match stream.read(wait)? {
                Incoming::Idle => {}
                Incoming::Alive => {
                    self.healthy = true;
                    last_seen = Instant::now();
                }
                Incoming::Closed => {
                    return Err(CoorError::BrokerUnreachable(
                        "the broker closed the stream".into(),
                    ))
                }
                Incoming::Text(text) => {
                    self.healthy = true;
                    last_seen = Instant::now();
                    if self.on_frame(&text)? {
                        return Ok(());
                    }
                }
            }
        }
    }

    /// Handle one text frame. `Ok(true)` means: the message limit is reached.
    fn on_frame(&mut self, text: &str) -> Result<bool, CoorError> {
        let value: Value = match serde_json::from_str(text) {
            Ok(value) => value,
            Err(_) => {
                self.note("dropped a stream frame that is not JSON");
                return Ok(false);
            }
        };
        if let Some(error) = value.get("error") {
            return Err(stream_error(error, self.token));
        }
        if value["op"] == "subscribed" {
            // Older v1 brokers omit the field. Their health check still applies.
            if let Some(protocol) = value.get("protocol") {
                http::check_protocol(protocol)?;
            }
            return Ok(false);
        }
        let Some(seq) = message::seq_of(&value) else {
            if value.get("seq").is_some() {
                self.note("dropped a stream frame with a bad 'seq'");
            }
            // A frame without 'seq' is an answer to a heartbeat or a
            // subscribe. It is not a message.
            return Ok(false);
        };
        if seq <= self.position() {
            return Ok(false);
        }
        if seq > self.position() + 1 && self.fill_gap(seq)? {
            return Ok(true);
        }
        if seq <= self.position() {
            return Ok(false);
        }
        self.deliver(seq, &value)
    }

    /// Print one message if it is for this reader, then move the cursor.
    /// The cursor is written after the print: a crash between the two can
    /// repeat a line, but cannot lose one. A message that only a newer coor
    /// can read stops the monitor and does not move the cursor, so the
    /// newer coor gets it after the update.
    fn deliver(&mut self, seq: u64, value: &Value) -> Result<bool, CoorError> {
        let (mut printed, mut signal, mut poll) = (false, None, None);
        match message::parse_envelope(value, &self.settings.channel) {
            Ok(envelope) => {
                if !self.no_status {
                    signal = status::signal(value, &envelope, &self.reader);
                }
                if host_poll::is_poll(value, &envelope, &self.reader) {
                    poll = Some((envelope.from.clone(), value["ts"].as_str().unwrap_or("").to_owned()));
                }
                if self.reader.wants(&envelope) {
                    writeln!(self.out, "{}", if value["kind"] == "ack" {
                        format!("ack {} by {}", value["reply_to"], envelope.from)
                    } else { envelope.line })
                        .and_then(|()| self.out.flush())
                        .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))?;
                    printed = true;
                }
            }
            Err(Refusal::Unsupported(reason)) => {
                return Err(CoorError::Version(format!(
                    "cannot read the message {seq}: {reason}; update coor and start the monitor again; the cursor stays at {}",
                    self.position()
                )))
            }
            Err(Refusal::Malformed(reason)) => {
                self.note(&format!("refused the message {seq}: {reason}"))
            }
        }
        self.cursor.advance(seq)?;
        // Issue #268: after the cursor moves, so a broker that refuses the status cannot stop delivery.
        if let Some(note) = signal.and_then(|s| status::report(&self.client, &s)) {
            self.note(&note);
        }
        // Issue #364: answer a poll after the cursor moves; a failure never stops delivery.
        if let Some((from, ts)) = poll {
            if let Err(err) = host_poll::answer(&self.client, self.settings, seq, &from, &ts) {
                self.note(&format!("metrics poll {seq}: {err}"));
            }
        }
        if printed {
            if let Some(left) = self.remaining.as_mut() {
                *left = left.saturating_sub(1);
                return Ok(*left == 0);
            }
        }
        Ok(false)
    }
}

/// Turn an error frame of the stream into an error. The code of the frame
/// selects the HTTP status of docs/protocol.md ("Errors").
fn stream_error(error: &Value, token: &Token) -> CoorError {
    let field = |key: &str| {
        error
            .get(key)
            .and_then(Value::as_str)
            .map(|text| token.scrub(text))
    };
    let code = field("code").unwrap_or_else(|| "unknown".into());
    let status = match code.as_str() {
        "bad_request" | "bad_channel" => 400,
        "unauthorized" => 401,
        "forbidden" => 403,
        "not_found" => 404,
        "too_large" => 413,
        "rate_limited" => 429,
        "not_implemented" => 501,
        _ => 500,
    };
    CoorError::Refused {
        status,
        code,
        message: field("message").unwrap_or_else(|| "no error text".into()),
    }
}

fn jittered_wait(wait: Duration, max: Duration, sample: u8) -> Duration {
    (wait + wait.mul_f64(f64::from(sample) / 1024.0)).min(max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_delay_never_exceeds_sixty_seconds_after_jitter() {
        let cap = Timings::default().backoff_max;
        assert_eq!(jittered_wait(Duration::from_secs(55), cap, u8::MAX), cap);
        assert_eq!(jittered_wait(cap, cap, u8::MAX), cap);
        assert!(jittered_wait(Duration::from_secs(1), cap, u8::MAX) > Duration::from_secs(1));
    }
}
