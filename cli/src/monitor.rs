//! `coor monitor`: one stdout line for each message, cursor replay, reconnect with backoff, heartbeat; behaviour from NeoTech/agent-swarm#3 and docs/protocol.md (sections 5 and 8).

use std::io::Write;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::client_kind::ClientKind;
use crate::credentials::Token;
use crate::cursor::{self, Cursor};
use crate::error::{one_line, CoorError};
use crate::host_poll;
use crate::http::{self, Client};
use crate::jq::Jq;
use crate::message::{self, Reader, Refusal};
use crate::settings::Settings;
use crate::status;
use crate::stream::{Incoming, Stream};

#[path = "monitor_error.rs"]
mod error_frame;
#[path = "monitor_hold.rs"]
mod hold;
#[path = "monitor_jitter.rs"]
mod jitter;
#[path = "monitor_print.rs"]
mod print;
#[path = "monitor_replay.rs"]
mod replay;
use jitter::with_jitter;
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
    /// `--max-backlog` (#516): the most messages that a start replays.
    pub max_backlog: Option<u64>,
    pub timings: Timings,
    /// `coor agent run` (#330): a cursor that the stream refuses as too far
    /// behind jumps forward to the last page and names the skipped range. A
    /// folder with no cursor starts at the newest message (#436).
    pub skip_backlog: bool,
    /// `coor agent run` (#330): send no status change on HOLD or GO; the
    /// loop sets the status by its own scope rules.
    pub no_status: bool,
    /// `--jq` (#393): print the results of this expression, not the line of the message.
    pub jq: Option<String>,
    /// The kind of client that the stream names (#463): `coor monitor` by default.
    pub client_kind: ClientKind,
    /// `--release-on-hold` (#528): release the work leases and the build slots while a
    /// stopping hold is in force and no session watch record exists.
    pub release_on_hold: bool,
}

struct Session<'a> {
    jq: Option<Jq>,
    settings: &'a Settings,
    token: &'a Token,
    client: Client,
    cursor: Cursor,
    /// `--from` (#516): the position that the first start commits to the
    /// cursor, after the `--max-backlog` check. `None` after the commit.
    from: Option<u64>,
    reader: Reader,
    timings: &'a Timings,
    backlog: replay::Backlog,
    no_status: bool,
    client_kind: ClientKind,
    remaining: Option<u64>,
    /// True when the last connection gave one frame or more. Only then the
    /// reconnect wait starts again at its smallest value, so a broker that
    /// accepts and then drops each connection does not get a request storm.
    healthy: bool,
    /// Issue #364: the host snapshot at the connect and at each heartbeat, and the poll answer.
    host: host_poll::MonitorHost,
    /// Issue #387: the progress of the watch file of the session, at each heartbeat.
    watch: crate::watch::MonitorWatch,
    /// Issue #528: the stopping holds of `--release-on-hold`.
    hold: hold::HoldRelease,
    out: &'a mut dyn Write,
    diag: &'a mut dyn Write,
}

/// Run the monitor. It returns `Ok` only when `limit` messages were printed.
/// A lost connection is not an error: the monitor writes one diagnostic line and connects again.
/// An error that a new attempt cannot repair (a refused token, a bad cursor file, a second monitor
/// on the same cursor, a message of a newer protocol, a closed stdout) ends the monitor.
pub fn run(
    settings: &Settings,
    token: &Token,
    options: &MonitorOptions,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    let jq = options.jq.as_deref().map(Jq::compile).transpose()?;
    let cursor = Cursor::open(&settings.home, &settings.channel)?;
    let mut session = Session {
        from: options.from,
        jq,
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
        backlog: replay::Backlog::of(options.skip_backlog, options.max_backlog),
        no_status: options.no_status,
        client_kind: options.client_kind.clone(),
        remaining: options.limit,
        healthy: false,
        host: host_poll::MonitorHost::default(),
        watch: crate::watch::MonitorWatch::default(),
        hold: hold::HoldRelease::new(options.release_on_hold, settings)?,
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

    /// Issue #364: one host snapshot; a failure is a note.
    fn host_beat(&mut self) {
        if let Some(note) = self.host.beat(&self.client, self.settings) {
            self.note(&note);
        }
    }

    /// Issue #387: the age of the last growth of the watch file; a failure is a note.
    fn watch_beat(&mut self) {
        if let Some(note) = self.watch.beat(&self.client, self.settings) {
            self.note(&note);
        }
    }

    fn position(&self) -> u64 {
        self.cursor.get().unwrap_or(0)
    }

    /// One connection: subscribe after the cursor, then read until the
    /// connection ends (`Err`) or the message limit is reached (`Ok`).
    fn connect_and_read(&mut self) -> Result<(), CoorError> {
        let health = http::compatible_health(&self.settings.endpoint)?;
        if let Some(note) = self.host.connect(&health, self.settings) {
            self.note(&note);
        }
        if self.start_position()? {
            return Ok(());
        }
        let mut stream = Stream::connect(
            &self.settings.endpoint,
            &self.settings.channel,
            self.token,
            self.timings.connect,
            &self.client_kind,
            crate::pin::header(&self.settings.home).as_deref(),
        )?;
        self.hold.connected();
        stream.send_json(&json!({"op": "subscribe", "after": self.position()}))?;
        self.flush_outbox();
        self.host_beat();
        self.watch_beat();
        let idle_limit = self.timings.heartbeat * 2 + self.timings.connect;
        let mut last_seen = Instant::now();
        let mut next_heartbeat = Instant::now() + self.timings.heartbeat;
        loop {
            let now = Instant::now();
            if now >= next_heartbeat {
                // Issue #528: before the heartbeat, which renews each lease that is left.
                self.hold_beat();
                stream.send_json(&json!({"op": "heartbeat"}))?;
                stream.ping()?;
                self.flush_outbox();
                self.host_beat();
                self.watch_beat();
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
            return Err(error_frame::stream_error(error, self.token));
        }
        if value["op"] == "subscribed" {
            // Older v1 brokers omit the field. Their health check still applies.
            if let Some(protocol) = value.get("protocol") {
                http::check_protocol(protocol)?;
            }
            // Issue #528: no release on hold before the replay up to `last_seq` is read.
            if let Some(note) = self.hold.subscribed(&value) {
                self.note(&note);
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
        let (mut printed, mut signal, mut held) = (false, None, false);
        match message::parse_envelope(value, &self.settings.channel) {
            Ok(envelope) => {
                if !self.no_status {
                    signal = status::signal(value, &envelope, &self.reader);
                }
                self.host.see(value, &envelope, &self.reader);
                held = self.hold.see(value, &envelope, &self.reader);
                // Issue #528: the status of a release stays while its typed hold is in force.
                signal = signal.filter(|_| !self.hold.owns_status());
                if self.reader.wants(&envelope) {
                    printed = self.print(value, envelope)?;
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
        self.flush_out()?; // #546: also before a message that is not printed.
        self.cursor.advance(seq)?;
        // Issue #268: after the cursor moves, so a broker that refuses the status cannot stop delivery.
        if let Some(note) = signal.and_then(|s| status::report(&self.client, &s)) {
            self.note(&note);
        }
        // Issue #528: a message releases no lease (it can be a replay); only the heartbeat does.
        if held {
            self.hold_ended();
        }
        // Issue #364: answer a poll after the cursor moves.
        if let Some(note) = self.host.answer(&self.client, self.settings, seq) {
            self.note(&note);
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
