//! The pseudo-terminal of `coor wrap` (NeoTech/agent-swarm#446, #476): the tool runs in it, the keys and the screen of the user pass through, and the wrapper writes its own lines to it; uses the portable-pty crate (pty(7)).

use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};

use crate::error::CoorError;

use super::deliver::{Deliverer, Step, View, KEY_AFTER_TEXT, NOT_SHOWN};
use super::feed::Feed;
use super::input::{Input, Kind, TraceGate};
use super::model::{self, Model};
use super::screen::{Field, Profile};
use super::write::{self, lock, Enter, Writer};

/// The terminal of the user. A test gives its own parts.
pub struct Terminal {
    pub input: Box<dyn Read + Send>,
    pub output: Box<dyn Write + Send>,
    /// The size now, as (columns, rows). `None`: not known.
    pub size: Box<dyn Fn() -> Option<(u16, u16)>>,
}

/// What one run needs.
pub struct Run<'a> {
    pub program: &'a [String],
    /// Environment variables for the program, added to the ones of coor.
    pub env: &'a [(String, String)],
    /// `None`: the tool has no profile, so nothing is typed.
    pub profile: Option<Profile>,
    pub deliverer: Deliverer,
    pub feed: Receiver<Feed>,
    /// One line for the log file of the wrapper.
    pub note: &'a mut dyn FnMut(&str),
    /// `COOR_WRAP_TRACE=1`: one log line for each kind of escape sequence
    /// from the terminal of the user, at most one for each kind in a second.
    pub trace: bool,
    /// Called after the deliverer asks for Enter and before the wrapper takes
    /// the writer lock. coor gives `None`. A test gives a hook that presses a
    /// key in this gap, the gap that the check under the lock closes (#450).
    pub before_enter: Option<&'a mut dyn FnMut()>,
    /// Called once when the program runs and its terminal is open. coor opens
    /// the start gate of its monitor here (#546). A failed start does not call it.
    pub on_spawn: Option<OnSpawn<'a>>,
}

type OnSpawn<'a> = Box<dyn FnOnce() + 'a>;
type Ends = (Box<dyn Read + Send>, Box<dyn Write + Send>);

/// The end of one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The exit code of the program (1 after a signal).
    pub code: u8,
    /// The reason when the monitor ended while the program ran.
    pub monitor_ended: Option<String>,
    /// The lines that still waited at the end. They were not typed.
    pub waiting: usize,
    /// The typed lines that got no Enter.
    pub no_enter: usize,
}

/// The line that tells the session that its monitor ended. It is fixed: it
/// has no reason and no message text.
pub const MONITOR_ENDED: &str = "[coor wrap] The coor monitor of this session ended. \
New messages do not arrive and leases are not renewed. Tell your user.";

/// The log line after a failure of the screen model.
const MODEL_FAILED: &str = "coor wrap: the screen model failed: nothing is typed \
until the window size changes. The keys and the screen still pass through";

/// The time between two checks of the wrapper loop.
const TICK: Duration = Duration::from_millis(50);
/// The wait for the last output after the end of the program.
const DRAIN: Duration = Duration::from_millis(500);
const DEFAULT_SIZE: (u16, u16) = (80, 24);

struct Shared {
    model: Model,
    last_output: Instant,
    last_key: Instant,
    /// The kind of the last key, for the log. Never the text.
    last_key_kind: Kind,
}

/// The reason of no Enter after a key, with the kind of the key.
fn key_after_text(kind: Kind) -> String {
    format!("{KEY_AFTER_TEXT} (input: {})", kind.name())
}

/// The start of the log line of an owed Enter that is not sent (#476).
const NO_LATE_ENTER: &str = "coor wrap: no late Enter for the typed line: ";

/// The reason of no Enter when the field did not show the typed text, with
/// what the screen check saw: the field state and the size (#476).
fn not_shown(field: Field, (cols, rows): (u16, u16)) -> String {
    format!(
        "{NOT_SHOWN} (field: {}, screen: {cols}x{rows})",
        field.name()
    )
}

/// One trace line with the form of the lower rows of the screen model. It
/// has no text of the screen, so no message text goes to the log (#476).
fn trace_screen(note: &mut dyn FnMut(&str), shared: &Mutex<Shared>, profile: &Profile, when: &str) {
    let shape = lock(shared).model.shape(profile);
    note(&format!("coor wrap: trace {when}: {shape}"));
}

fn pty_error(what: &str, err: impl std::fmt::Display) -> CoorError {
    CoorError::Io(format!("cannot {what}: {err}"))
}

fn pty_size((cols, rows): (u16, u16)) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// The two ends of the terminal of a program that started. `on_spawn` is
/// called last: a failure here is a failed start too (#546).
fn attach(master: &dyn MasterPty, on_spawn: Option<OnSpawn>) -> Result<Ends, CoorError> {
    let reader = master
        .try_clone_reader()
        .map_err(|err| pty_error("read the pseudo-terminal", err))?;
    let writer = master
        .take_writer()
        .map_err(|err| pty_error("write the pseudo-terminal", err))?;
    if let Some(started) = on_spawn {
        started();
    }
    Ok((reader, writer))
}

/// Run the program to its end.
///
/// The lock order is `writer`, then `shared`. The reader thread takes only
/// `shared`. The key thread releases `shared` before it takes `writer`. The
/// loop takes `shared` and `writer` one at a time, except for Enter: there
/// it holds `writer` while it reads `shared`. Thus no thread waits for a
/// lock while it holds the lock that the other thread waits for.
pub fn run(run: Run, terminal: Terminal) -> Result<Outcome, CoorError> {
    run_gated(run, terminal, None)
}

/// Run the program with an optional per-task preflight gate (#541).
pub fn run_gated(
    mut run: Run,
    terminal: Terminal,
    mut gate: Option<super::preflight::Gate>,
) -> Result<Outcome, CoorError> {
    let Terminal {
        mut input,
        mut output,
        size,
    } = terminal;
    let mut now_size = model::usable(size()).unwrap_or(DEFAULT_SIZE);
    let pair = native_pty_system()
        .openpty(pty_size(now_size))
        .map_err(|err| pty_error("open a pseudo-terminal", err))?;
    let (name, args) = run
        .program
        .split_first()
        .ok_or_else(|| CoorError::Usage("coor wrap needs a program".into()))?;
    let mut command = CommandBuilder::new(name);
    command.args(args);
    for (key, value) in run.env {
        command.env(key, value);
    }
    if let Ok(dir) = std::env::current_dir() {
        command.cwd(dir);
    }
    let mut child = pair
        .slave
        .spawn_command(command)
        .map_err(|err| pty_error(&format!("start '{name}'"), err))?;
    drop(pair.slave);
    let (mut reader, writer) = attach(&*pair.master, run.on_spawn.take())?;
    let writer: Arc<Writer> = Arc::new(Mutex::new(writer));
    let start = Instant::now();
    let shared = Arc::new(Mutex::new(Shared {
        model: Model::new(now_size),
        last_output: start,
        last_key: start,
        last_key_kind: Kind::Text,
    }));

    // The screen of the tool: to the user and to the screen model.
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let seen = Arc::clone(&shared);
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 || output.write_all(&buf[..n]).is_err() || output.flush().is_err() {
                break;
            }
            let mut shared = lock(&seen);
            shared.model.process(&buf[..n]);
            shared.last_output = Instant::now();
        }
        let _ = done_tx.send(());
    });

    // The keys of the user: to the tool, with the time of the last key. A
    // report or an answer of the terminal (focus, mouse, cursor position,
    // ...) also goes to the tool, but it is not a key (#459).
    let (keys, to_tool) = (Arc::clone(&shared), Arc::clone(&writer));
    let (trace_tx, trace_rx) = mpsc::channel::<String>();
    let trace = run.trace;
    std::thread::spawn(move || {
        let mut buf = [0u8; 1024];
        let (mut classifier, mut gate) = (Input::default(), TraceGate::default());
        while let Ok(n) = input.read(&mut buf) {
            if n == 0 {
                break;
            }
            let now = Instant::now();
            let seen = classifier.feed(&buf[..n]);
            if let Some(kind) = seen.key {
                let mut shared = lock(&keys);
                shared.last_key = now;
                shared.last_key_kind = kind;
            }
            for sequence in seen.sequences.iter().filter(|_| trace) {
                if gate.admit(sequence.kind, now) {
                    let (kind, shape) = (sequence.kind.name(), &sequence.shape);
                    let _ = trace_tx.send(format!("coor wrap: input: {kind} ({shape})"));
                }
            }
            let mut tool = lock(&to_tool);
            if tool.write_all(&buf[..n]).is_err() || tool.flush().is_err() {
                break;
            }
        }
    });

    let mut feed_open = true;
    let mut monitor_ended: Option<String> = None;
    let mut typed_at: Option<Instant> = None;
    let mut no_enter = 0usize;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(err) => return Err(pty_error("wait for the program", err)),
        }
        if let Some(new) = model::usable(size()).filter(|new| *new != now_size) {
            now_size = new;
            // Under one lock: the new drawing of the tool must go to the new
            // model, not to the old one.
            let mut shared = lock(&shared);
            shared.model.resize(new, run.profile.as_ref());
            let _ = pair.master.resize(pty_size(new));
        }
        while let Ok(line) = trace_rx.try_recv() {
            (run.note)(&line);
        }
        let failed = lock(&shared).model.take_failure();
        if failed {
            (run.note)(MODEL_FAILED);
        }
        while feed_open {
            match run.feed.try_recv() {
                Ok(Feed::Action(action) | Feed::Event(action, _)) => run.deliverer.push(action),
                Ok(Feed::Notice(text)) => run.deliverer.notice(text),
                Ok(Feed::Ended(why)) => {
                    feed_open = false;
                    monitor_ended = Some(why);
                }
                Err(TryRecvError::Disconnected) => {
                    feed_open = false;
                    monitor_ended = Some("the monitor thread stopped".into());
                }
                Err(TryRecvError::Empty) => break,
            }
            if !feed_open {
                run.deliverer.notice(MONITOR_ENDED.into());
            }
        }
        if let Some(profile) = &run.profile {
            let now = Instant::now();
            let (field, text, quiet, keys_idle) = {
                let shared = lock(&shared);
                let (field, text) = shared.model.read(profile);
                (
                    field,
                    text,
                    now.saturating_duration_since(shared.last_output),
                    now.saturating_duration_since(shared.last_key),
                )
            };
            let view = View {
                field,
                text,
                quiet,
                keys_idle,
                clock: jiff::Timestamp::now().as_second(),
            };
            let mut why_no_enter: Option<String> = None;
            let field = view.field;
            let had_notice =
                super::preflight::gate_pty(gate.as_mut(), &mut run.deliverer, now, &view, run.note);
            match run.deliverer.step(now, view) {
                Step::Wait => {}
                Step::Type(text) => {
                    if !had_notice {
                        if let Some(g) = gate.as_mut() {
                            g.task_handed();
                        }
                    }
                    if run.trace {
                        trace_screen(&mut *run.note, &shared, profile, "before the typed line");
                    }
                    typed_at = write::type_step(&writer, &mut run.deliverer, &text, now, run.note);
                    no_enter += usize::from(typed_at.is_none());
                }
                Step::Enter => {
                    if let Some(hook) = run.before_enter.as_mut() {
                        hook();
                    }
                    // `write::submit` locks the writer first: a key that comes
                    // now waits for it, and a key that came before shows in
                    // `last_key`.
                    let last_key = || {
                        let shared = lock(&shared);
                        (shared.last_key, shared.last_key_kind)
                    };
                    match write::submit(&writer, &mut run.deliverer, typed_at.take(), last_key) {
                        Enter::Sent => {}
                        Enter::KeyAfterText(kind) => why_no_enter = Some(key_after_text(kind)),
                        Enter::Failed(line) => {
                            no_enter += 1;
                            (run.note)(&line);
                        }
                    }
                }
                Step::LateEnter(after) => {
                    if let Some(hook) = run.before_enter.as_mut() {
                        hook();
                    }
                    let last_key = || {
                        let shared = lock(&shared);
                        (shared.last_key, shared.last_key_kind)
                    };
                    match write::submit(&writer, &mut run.deliverer, typed_at.take(), last_key) {
                        Enter::Sent => {
                            // The 5 s line counted it as a line with no Enter.
                            no_enter = no_enter.saturating_sub(1);
                            let secs = after.as_secs();
                            (run.note)(&format!(
                                "coor wrap: late Enter for the typed line after {secs} s"
                            ));
                        }
                        Enter::KeyAfterText(kind) => {
                            (run.note)(&format!("{NO_LATE_ENTER}{}", key_after_text(kind)));
                        }
                        Enter::Failed(line) => (run.note)(&line),
                    }
                }
                Step::Note(line) => (run.note)(&line),
                Step::Lost(why) => {
                    // Keep `typed_at`: a lost line that shows alone later
                    // gets its Enter with the key check (#491).
                    let why = if why == KEY_AFTER_TEXT {
                        key_after_text(lock(&shared).last_key_kind)
                    } else {
                        why
                    };
                    (run.note)(&format!("{NO_LATE_ENTER}{why}"));
                }
                Step::GiveUp(why) => {
                    // After NOT_SHOWN the Enter is owed: keep the time.
                    if why != NOT_SHOWN {
                        typed_at = None;
                    }
                    why_no_enter = Some(if why == KEY_AFTER_TEXT {
                        key_after_text(lock(&shared).last_key_kind)
                    } else if why == NOT_SHOWN {
                        if run.trace {
                            trace_screen(&mut *run.note, &shared, profile, "at the stop");
                        }
                        not_shown(field, now_size)
                    } else {
                        why
                    });
                }
            }
            if let Some(why) = why_no_enter {
                no_enter += 1;
                (run.note)(&format!("coor wrap: no Enter for the typed line: {why}"));
            }
        }
        std::thread::sleep(TICK);
    };
    // The last output of the program, then the end.
    let _ = done_rx.recv_timeout(DRAIN);
    let code = match u8::try_from(status.exit_code()) {
        Ok(code) if status.signal().is_none() => code,
        _ => 1,
    };
    Ok(Outcome {
        code,
        monitor_ended,
        waiting: run.deliverer.waiting(),
        no_enter,
    })
}

#[cfg(all(test, unix))]
#[path = "pty_attach_tests.rs"]
mod attach_tests;
