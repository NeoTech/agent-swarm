//! The monitor of `coor agent run` (NeoTech/agent-swarm#330) in a thread of the same process: its lines come to the loop over a channel; the loop applies the stop words and writes the inbox file of the next session.

use std::io::Write;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::credentials::Token;
use crate::monitor::{self, MonitorOptions};
use crate::settings::Settings;

use super::holds::{self, Effect};
use super::record::now;
use super::run::Loop;

/// The file of new direct messages in `inbox.d/`.
pub const NEW_INBOX: &str = "new.jsonl";

/// What the monitor thread sends to the loop.
pub enum Event {
    /// One message line (JSON).
    Line(String),
    /// One diagnostic line of the monitor.
    Note(String),
    /// The monitor ended with this reason. It does not start again.
    Ended(String),
}

/// A writer that sends each full line to the loop.
struct Sink {
    buf: Vec<u8>,
    tx: SyncSender<Event>,
    note: bool,
}

impl Write for Sink {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(data);
        while let Some(end) = self.buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=end).collect();
            let text = String::from_utf8_lossy(&line[..end]).into_owned();
            let event = if self.note {
                Event::Note(text)
            } else {
                Event::Line(text)
            };
            self.tx.send(event).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::BrokenPipe, "the agent loop ended")
            })?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Start the one monitor of the agent. It ends with the process.
pub fn start(settings: Settings, token: Token) -> Receiver<Event> {
    // A rendezvous channel: a send returns only when the loop took the
    // line, and the monitor moves its cursor only after the send. So a line
    // that the loop did not take is read again after a restart.
    let (tx, rx) = mpsc::sync_channel(0);
    std::thread::spawn(move || {
        let options = MonitorOptions {
            skip_backlog: true,
            no_status: true,
            // Issue #463: the loop gets the lines only in its inbox, so presence says agent-run.
            client_kind: crate::client_kind::ClientKind::AgentRun,
            ..MonitorOptions::default()
        };
        let mut out = Sink {
            buf: Vec::new(),
            tx: tx.clone(),
            note: false,
        };
        let mut diag = Sink {
            buf: Vec::new(),
            tx: tx.clone(),
            note: true,
        };
        let why = match monitor::run(&settings, &token, &options, &mut out, &mut diag) {
            Ok(()) => "the monitor ended".to_string(),
            Err(err) => token.scrub(&err.to_string()),
        };
        let _ = tx.send(Event::Ended(why));
    });
    rx
}

/// True when a lease key names issue or pull request `n` (`issue:7`, `pr:7`).
pub fn key_names(key: &str, n: u64) -> bool {
    let number = n.to_string();
    key.strip_suffix(&number)
        .is_some_and(|head| head.is_empty() || head.ends_with([':', '/', '#']))
}

/// The receiving side of the monitor events: [`Drain::drain`] takes each
/// event and writes the heartbeat after each one.
pub(super) trait Drain {
    fn events(&self) -> &Receiver<Event>;
    fn handle(&mut self, event: Event);
    /// Write the [`super::record::ALIVE`] line when the interval is over.
    fn beat(&self);

    /// Handle each waiting event. The heartbeat comes after each event too,
    /// so a stream of events with no pause and no log line still gets a
    /// record in each interval (#328: `coor agent soak` must not see a
    /// running loop as stopped).
    ///
    /// At most [`DRAIN_MAX`] events in one call: a stream with no pause must
    /// not keep the caller (a wait, a preflight, a session) from its own
    /// checks. The next call takes the events that wait.
    fn drain(&mut self) {
        // A short wait for each line: the monitor sends the next one only
        // after the loop took this one (a rendezvous channel).
        for _ in 0..DRAIN_MAX {
            let Ok(event) = self.events().recv_timeout(Duration::from_millis(5)) else {
                break;
            };
            self.handle(event);
            self.beat();
        }
        self.beat();
    }

    /// Handle events until `quiet` passes with none, or for `max` in total.
    fn drain_quiet(&mut self, quiet: Duration, max: Duration) {
        let end = Instant::now() + max;
        while Instant::now() < end {
            let Ok(event) = self.events().recv_timeout(quiet) else {
                break;
            };
            self.handle(event);
            self.beat();
        }
    }
}

/// The most events that one [`Drain::drain`] takes.
pub(super) const DRAIN_MAX: usize = 256;

/// The quiet time that ends [`Loop::settle`].
const SETTLE: Duration = Duration::from_millis(250);
/// The longest [`Loop::settle`]: a stream with no pause must not stop a session.
const SETTLE_MAX: Duration = Duration::from_secs(5);

impl Drain for Loop<'_> {
    fn events(&self) -> &Receiver<Event> {
        &self.events
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Line(text) => self.on_line(&text),
            Event::Note(text) => {
                let text = text.strip_prefix("coor monitor: ").unwrap_or(&text);
                self.log.line(&format!("monitor: {text}"));
            }
            Event::Ended(why) => {
                self.log.line(&format!("monitor ended: {why}"));
                self.monitor_ended = Some(why);
            }
        }
    }

    fn beat(&self) {
        // A record in each interval, also in a long wait or session, so
        // that `coor agent soak` sees a loop that stopped with no end line.
        self.log.beat_at(now(), super::soak::BEAT_S);
    }
}

impl Loop<'_> {
    /// Handle each event that the monitor sent, and end old holds.
    pub fn pump(&mut self) {
        self.drain();
        let expired = self.holds.expire(now());
        if !expired.is_empty() {
            self.log
                .line(&format!("ended after 4 h: {}", expired.join(", ")));
            self.save_holds();
        }
    }

    /// [`Loop::pump`] for the last pause check before a session (#561): the
    /// monitor keeps its cursor on the disk between two lines, so a hold can
    /// come some time after the line before it. This waits up to [`SETTLE`]
    /// for each next line, and [`SETTLE_MAX`] in total.
    pub fn settle(&mut self) {
        self.drain_quiet(SETTLE, SETTLE_MAX);
        self.pump();
    }

    fn save_holds(&self) {
        if let Err(err) = self.holds.write(&self.holds_file()) {
            self.log.line(&format!("cannot keep the holds: {err}"));
        }
    }

    fn on_line(&mut self, text: &str) {
        // `ack <seq> by <agent>`: the monitor form of an acknowledgement.
        if text.starts_with("ack ") {
            return;
        }
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            self.log.line("monitor: a line that is not JSON is ignored");
            return;
        };
        let Some(msg) = holds::parse(&value, &self.me, now()) else {
            return;
        };
        let mut table = std::mem::take(&mut self.holds);
        let effect = table.apply(&self.me, &msg, &|n| self.holds_lease(n), now());
        self.holds = table;
        let from = format!("seq {} from {}", msg.seq, msg.from);
        match effect {
            Effect::Stop(label) => {
                self.log
                    .line(&format!("{label} ({from}): no new round until it ends"));
                self.save_holds();
            }
            Effect::Scoped(label) => {
                self.log.line(&format!(
                    "{label} ({from}): no stop; the next session reads it"
                ));
                self.save_holds();
                self.add_inbox(text);
            }
            Effect::Ended(labels) => {
                self.log
                    .line(&format!("{} ends {}", msg.word, labels.join(", ")));
                self.save_holds();
            }
            Effect::Inbox => {
                self.log.line(&format!("inbox: {from}"));
                self.add_inbox(text);
            }
            Effect::NotApplied(why) => {
                self.log.line(&why);
                self.add_inbox(text);
            }
            Effect::Ignore(why) if !why.is_empty() => self.log.line(&why),
            Effect::Ignore(_) => {}
        }
    }

    /// True when this agent holds a lease on issue or pull request `n`.
    fn holds_lease(&self, n: u64) -> bool {
        self.my_leases().iter().any(|key| key_names(key, n))
    }

    fn add_inbox(&self, line: &str) {
        let path = self.layout.inbox().join(NEW_INBOX);
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let written = options
            .open(&path)
            .and_then(|mut file| writeln!(file, "{line}"));
        if let Err(err) = written {
            self.log
                .line(&format!("cannot write {}: {err}", path.display()));
        }
    }
}

#[cfg(test)]
#[path = "listen_settle_tests.rs"]
mod settle_tests;

#[cfg(test)]
mod tests {
    use super::super::record::{Log, LOG_FILE};
    use super::super::soak::BEAT_S;
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn a_lease_key_names_its_number_only() {
        assert!(key_names("issue:7", 7));
        assert!(key_names("pr:7", 7));
        assert!(key_names("7", 7));
        assert!(!key_names("issue:17", 7));
        assert!(!key_names("issue:7x", 7));
    }

    #[test]
    fn the_sink_sends_full_lines_only() {
        let (tx, rx) = mpsc::sync_channel(8);
        let mut sink = Sink {
            buf: Vec::new(),
            tx,
            note: false,
        };
        sink.write_all(b"{\"a\":1}\n{\"b\"").unwrap();
        sink.write_all(b":2}\n").unwrap();
        let lines: Vec<String> = rx
            .try_iter()
            .map(|e| match e {
                Event::Line(t) => t,
                _ => String::new(),
            })
            .collect();
        assert_eq!(lines, ["{\"a\":1}", "{\"b\":2}"]);
        drop(rx);
        assert!(sink.write_all(b"x\n").is_err());
    }

    /// A drain with a fake clock: each event takes 60 s and writes no log
    /// line. `order` records each event and each `alive` line in turn.
    struct Stream {
        rx: Receiver<Event>,
        log: Log,
        clock: i64,
        order: RefCell<Vec<&'static str>>,
    }

    impl Drain for Stream {
        fn events(&self) -> &Receiver<Event> {
            &self.rx
        }
        fn handle(&mut self, _event: Event) {
            self.clock += 60;
            self.order.borrow_mut().push("event");
        }
        fn beat(&self) {
            if self.log.beat_at(self.clock, BEAT_S) {
                self.order.borrow_mut().push("alive");
            }
        }
    }

    #[test]
    fn a_stream_of_events_with_no_pause_still_gets_an_alive_line() {
        // #328 (review NIT of PR #402): 30 events with no pause span 30 min.
        // The loop must write a record in each 10 min, not only at the end.
        let dir = std::env::temp_dir().join(format!("coor-drain-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let token = Token::new("coor_live_0123456789abcdef0123456789abcdef").unwrap();
        let (tx, rx) = mpsc::sync_channel(64);
        for i in 0..30 {
            tx.send(Event::Line(format!("ack {i} by other"))).unwrap();
        }
        drop(tx);
        let mut stream = Stream {
            rx,
            log: Log::new(&dir, token),
            clock: now(),
            order: RefCell::new(Vec::new()),
        };
        stream.drain();
        let order = stream.order.into_inner();
        assert_eq!(order.iter().filter(|w| **w == "event").count(), 30);
        // The first beat comes after the 10th event (BEAT_S = 600 s), not
        // after all 30.
        assert_eq!(BEAT_S, 600);
        let first_alive = order.iter().position(|w| *w == "alive");
        assert_eq!(first_alive, Some((BEAT_S / 60) as usize), "{order:?}");
        let text = std::fs::read_to_string(dir.join(LOG_FILE)).unwrap();
        assert!(text.lines().any(|l| l.ends_with(" alive")), "{text}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn one_drain_takes_at_most_drain_max_events() {
        // A stream with no pause must not keep pump from its caller.
        let dir = std::env::temp_dir().join(format!("coor-drain-max-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let token = Token::new("coor_live_0123456789abcdef0123456789abcdef").unwrap();
        let total = DRAIN_MAX + 10;
        let (tx, rx) = mpsc::sync_channel(total);
        for i in 0..total {
            tx.send(Event::Line(format!("ack {i} by other"))).unwrap();
        }
        drop(tx);
        let mut stream = Stream {
            rx,
            log: Log::new(&dir, token),
            clock: now(),
            order: RefCell::new(Vec::new()),
        };
        let events = |s: &Stream| s.order.borrow().iter().filter(|w| **w == "event").count();
        stream.drain();
        assert_eq!(events(&stream), DRAIN_MAX);
        stream.drain();
        assert_eq!(events(&stream), total);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
