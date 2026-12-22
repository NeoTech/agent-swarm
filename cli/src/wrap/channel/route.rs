//! The channel delivery of `coor wrap` (NeoTech/agent-swarm#480): each action of the monitor goes to the hand-off folder of `coor channel` after the checks of classify.rs; with no ready server in a bounded time, the waiting lines and each later line go to the typed delivery; the rules are in docs/decisions/480-wrap-channel.md.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::wrap::classify::{self, Action, Envelope};
use crate::wrap::feed::Feed;
use crate::wrap::preflight::{Gate, Task};
use crate::wrap::pty::MONITOR_ENDED;

use super::handoff::{self, Kind, Record, Writer};

/// The time between two checks of the hand-off folder.
pub const TICK: Duration = Duration::from_millis(100);

/// The wait after the closed mark before the last read of the cursor: a
/// server that checked the mark just before it can still send one event.
const SETTLE: Duration = Duration::from_millis(300);

/// The settings of the delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// The nudge text, or `None` when the nudges are off (`nudge = false`).
    pub nudge: Option<String>,
    /// The longest wait for a ready server (`channel_wait`).
    pub wait: Duration,
}

/// The state at the end of the program.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct End {
    /// The events that no server read.
    pub unread: usize,
    /// The reason when the monitor ended.
    pub monitor_ended: Option<String>,
    /// True after the change to the typed delivery.
    pub typed: bool,
}

/// A line in the hand-off that no server read yet: it goes to the typed
/// delivery after a change to it.
#[derive(Debug)]
enum Pending {
    Action(Action),
    Notice(String),
    Ended(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// No ready server since this time.
    Waiting(Instant),
    Live,
    /// Typed delivery: each line goes to the pseudo-terminal loop.
    Typed,
}

struct Router {
    writer: Writer,
    options: Options,
    /// Each unread line with the byte position after its event.
    unread: VecDeque<(u64, Pending)>,
    pending_tasks: VecDeque<(Action, Envelope)>,
    /// The number of tasks that left `pending_tasks`.
    handed: u64,
    gate: Option<Gate>,
    state: State,
    monitor_ended: Option<String>,
    out: Sender<Feed>,
    note: Box<dyn FnMut(&str) + Send>,
}

fn now_s() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// The event of one action, or `None` (no event: a nudge while the nudges
/// are off). A direct message that is older than 15 minutes is a nudge, as
/// in the typed delivery. The `meta` values come from the envelope only.
pub fn record(
    action: &Action,
    envelope: &Envelope,
    now: i64,
    nudge: Option<&str>,
) -> Option<Record> {
    let some = |text: &str| (!text.is_empty()).then(|| text.to_string());
    let base = |kind, content: &str| Record {
        kind,
        content: content.to_string(),
        from_agent: some(&envelope.from),
        seq: envelope.seq,
        ts: some(&envelope.ts),
        sent: None,
        late: None,
    };
    match action {
        Action::Direct { line, sent } if classify::recent(*sent, now) => Some(Record {
            sent: Some(*sent),
            late: nudge.map(str::to_string),
            ..base(Kind::Direct, classify::direct_body(line))
        }),
        Action::Direct { .. } | Action::Nudge => nudge.map(|text| base(Kind::Nudge, text)),
        Action::Stop(order) => record(order, envelope, now, nudge),
        Action::Nothing => None,
    }
}

/// The record of a fixed line of coor itself.
fn fixed(kind: Kind, text: &str) -> Record {
    Record {
        kind,
        content: text.to_string(),
        from_agent: None,
        seq: None,
        ts: None,
        sent: None,
        late: None,
    }
}

/// The fixed notice of an ended monitor. It has no reason and no message text.
pub fn notice() -> Record {
    fixed(Kind::Notice, MONITOR_ENDED)
}

/// The fixed notice of a preflight level (#541). It has its own kind: the
/// model reads `notice` as the end of the monitor.
pub fn level(text: &str) -> Record {
    fixed(Kind::Preflight, text)
}

impl Router {
    fn dir(&self) -> PathBuf {
        self.writer.dir().to_path_buf()
    }

    fn take(&mut self, feed: Feed) {
        let (action, envelope) = match feed {
            Feed::Event(action, envelope) => (action, envelope),
            Feed::Action(action) => (action, Envelope::default()),
            Feed::Notice(text) => {
                if self.state == State::Typed {
                    let _ = self.out.send(Feed::Notice(text));
                } else {
                    self.append(&level(&text), Pending::Notice(text));
                }
                return;
            }
            Feed::Ended(why) => return self.ended(why),
        };
        if action == Action::Nothing {
            return;
        }
        if self.state == State::Typed {
            let _ = self.out.send(Feed::Action(action));
            return;
        }
        // A stop order is not a task: it does not wait for the gate (#541).
        // Each older held task becomes a nudge: after the stop order, an old
        // `GO` would undo it.
        if matches!(action, Action::Stop(_)) {
            for (task, _) in &mut self.pending_tasks {
                *task = Action::Nudge;
            }
        } else if self.gate.is_some() {
            self.pending_tasks.push_back((action, envelope));
            return;
        }
        let nudge = self.options.nudge.as_deref();
        if let Some(record) = record(&action, &envelope, now_s(), nudge) {
            self.append(&record, Pending::Action(action));
        }
    }

    fn ended(&mut self, why: String) {
        self.monitor_ended.get_or_insert_with(|| why.clone());
        if self.state == State::Typed {
            let _ = self.out.send(Feed::Ended(why));
        } else {
            self.append(&notice(), Pending::Ended(why));
        }
    }

    fn append(&mut self, record: &Record, pending: Pending) {
        match self.writer.append(record) {
            Ok(end) => self.unread.push_back((end, pending)),
            Err(err) => {
                (self.note)(&format!(
                    "coor wrap: cannot write the channel hand-off: {err}"
                ));
                self.unread.push_back((u64::MAX, pending));
                self.fall_back("the channel hand-off failed");
            }
        }
    }

    /// Forget the lines that the server read.
    fn read_by_server(&mut self) {
        let cursor = handoff::cursor(&self.dir());
        while self.unread.front().is_some_and(|(end, _)| *end <= cursor) {
            self.unread.pop_front();
        }
    }

    fn check(&mut self, now: Instant) {
        if self.state == State::Typed {
            return;
        }
        self.read_by_server();
        let ready = handoff::ready(&self.dir(), now_s());
        match self.state {
            State::Waiting(_) if ready => {
                self.state = State::Live;
                (self.note)("coor wrap: the channel server is ready");
            }
            State::Waiting(since) if now.saturating_duration_since(since) >= self.options.wait => {
                let secs = self.options.wait.as_secs();
                self.fall_back(&format!("no channel server was ready within {secs} s"));
            }
            State::Live if !ready => {
                self.state = State::Waiting(now);
                let secs = self.options.wait.as_secs();
                (self.note)(&format!(
                    "coor wrap: the channel server stopped; coor waits {secs} s for a new start"
                ));
            }
            _ => {}
        }
        if self.state == State::Live {
            self.check_gated_tasks(now);
        }
    }

    /// Drop each first task that gives no event (a nudge while the nudges are
    /// off): it must not run a check, and no later task waits for it.
    fn drop_silent_tasks(&mut self) {
        let nudge = self.options.nudge.as_deref();
        while let Some((action, envelope)) = self.pending_tasks.front() {
            if record(action, envelope, now_s(), nudge).is_some() {
                return;
            }
            self.pending_tasks.pop_front();
            self.handed = self.handed.wrapping_add(1);
        }
    }

    fn check_gated_tasks(&mut self, now: Instant) {
        self.drop_silent_tasks();
        let Some(gate) = self.gate.as_mut() else {
            return;
        };
        let task = (!self.pending_tasks.is_empty()).then_some(Task::Queued(self.handed));
        let decision = gate.poll(now, task, &mut *self.note);
        if !decision.hold {
            gate.task_handed();
        }
        if let Some(text) = decision.notice {
            self.append(&level(text), Pending::Notice(text.into()));
        }
        // After a failed append the tasks are in the typed delivery.
        if decision.hold || self.state != State::Live {
            return;
        }
        if let Some((action, envelope)) = self.pending_tasks.pop_front() {
            self.handed = self.handed.wrapping_add(1);
            let nudge = self.options.nudge.as_deref();
            if let Some(record) = record(&action, &envelope, now_s(), nudge) {
                self.append(&record, Pending::Action(action));
            }
        }
    }

    /// Change to the typed delivery: close the hand-off, then give each line
    /// that no server read to the pseudo-terminal loop.
    fn fall_back(&mut self, why: &str) {
        let _ = handoff::close(&self.dir());
        std::thread::sleep(SETTLE);
        self.read_by_server();
        let count = self.unread.len() + self.pending_tasks.len();
        (self.note)(&format!(
            "coor wrap: {why}: typed delivery from now on; {count} waiting line(s) go to it"
        ));
        // The end of the monitor goes last: the pseudo-terminal loop reads no
        // line after it.
        let mut ended = None;
        for (_, pending) in self.unread.drain(..) {
            let _ = self.out.send(match pending {
                Pending::Action(action) => Feed::Action(action),
                Pending::Notice(text) => Feed::Notice(text),
                Pending::Ended(why) => {
                    ended = Some(why);
                    continue;
                }
            });
        }
        for (action, envelope) in self.pending_tasks.drain(..) {
            let _ = self.out.send(Feed::Event(action, envelope));
        }
        if let Some(why) = ended {
            let _ = self.out.send(Feed::Ended(why));
        }
        self.state = State::Typed;
    }

    fn end(mut self) -> End {
        if self.state != State::Typed {
            self.read_by_server();
        }
        End {
            unread: self.unread.len() + self.pending_tasks.len(),
            monitor_ended: self.monitor_ended,
            typed: self.state == State::Typed,
        }
    }
}

/// Start the delivery thread. `early` are the lines of the start wait. The
/// result is the feed of the pseudo-terminal loop (typed lines only, after
/// a change to the typed delivery) and the thread, which ends after `stop`.
pub fn start(
    writer: Writer,
    feed: Receiver<Feed>,
    early: Vec<Feed>,
    options: Options,
    note: Box<dyn FnMut(&str) + Send>,
    stop: Arc<AtomicBool>,
) -> (Receiver<Feed>, JoinHandle<End>) {
    start_gated(writer, feed, early, options, note, stop, None)
}

/// Start the delivery thread with an optional per-task preflight gate (#541).
pub fn start_gated(
    writer: Writer,
    feed: Receiver<Feed>,
    early: Vec<Feed>,
    options: Options,
    note: Box<dyn FnMut(&str) + Send>,
    stop: Arc<AtomicBool>,
    gate: Option<Gate>,
) -> (Receiver<Feed>, JoinHandle<End>) {
    let (out, typed) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        let mut router = Router {
            writer,
            options,
            unread: VecDeque::new(),
            pending_tasks: VecDeque::new(),
            handed: 0,
            gate,
            state: State::Waiting(Instant::now()),
            monitor_ended: None,
            out,
            note,
        };
        for line in early {
            router.take(line);
        }
        let mut open = true;
        while !stop.load(Ordering::SeqCst) {
            if open {
                match feed.recv_timeout(TICK) {
                    Ok(line) => router.take(line),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        open = false;
                        router.ended("the monitor thread stopped".into());
                    }
                }
            } else {
                std::thread::sleep(TICK);
            }
            router.check(Instant::now());
        }
        router.end()
    });
    (typed, handle)
}

#[cfg(test)]
#[path = "route_tests.rs"]
mod tests;
