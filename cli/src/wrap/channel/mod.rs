//! `coor channel` and the channel delivery of `coor wrap` (NeoTech/agent-swarm#480): a stdio MCP server that Claude Code starts and that sends the events that `coor wrap` hands off as `notifications/claude/channel`; the design is in docs/decisions/480-wrap-channel.md, the protocol from the Claude Code channels reference.

pub mod handoff;
pub mod mcp;
pub mod route;
pub mod server;
pub mod session;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use crate::args::{no_value, unknown, Word, Words};
use crate::error::CoorError;

/// The usage text of `coor channel`.
pub const USAGE: &str = "\
Usage: coor channel --home <folder> --session <id>

A stdio MCP server for Claude Code: a channel named coor. Do not start it
by hand. 'coor wrap --deliver channel' writes an MCP config that names it,
and Claude Code starts it. It sends each event that coor wrap hands off
(a direct message, a nudge, the end of the monitor) to the session as a
notifications/claude/channel event, one time. It runs no monitor.

  --home <folder>   the settings folder of coor wrap (an absolute path)
  --session <id>    the session of coor wrap (digits, '-' and 16 hex digits)

A headless session of coor agent run cannot run coor channel.
";

/// The time between two reads of the hand-off folder.
const POLL: Duration = Duration::from_millis(100);

/// The options of `coor channel`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelArgs {
    pub home: PathBuf,
    pub session: String,
}

/// Parse the words after `coor channel`. `Ok(None)` asks for the help text.
pub fn parse(words: &[String]) -> Result<Option<ChannelArgs>, CoorError> {
    let (mut home, mut session) = (None, None);
    let mut options = Words::new(words);
    while let Some(word) = options.next() {
        let Word::Option(name, inline) = word else {
            return Err(CoorError::Usage("coor channel takes no plain word".into()));
        };
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                return Ok(None);
            }
            "home" if home.is_none() => {
                let value = options.value(&name, inline)?;
                let path = PathBuf::from(&value);
                if !path.is_absolute() || value.chars().any(char::is_control) {
                    return Err(CoorError::Usage("--home needs an absolute path".into()));
                }
                home = Some(path);
            }
            "session" if session.is_none() => {
                let value = options.value(&name, inline)?;
                if !handoff::session_ok(&value) {
                    return Err(CoorError::Usage(
                        "--session needs the session id that coor wrap gives".into(),
                    ));
                }
                session = Some(value);
            }
            "home" | "session" => {
                return Err(CoorError::Usage(format!("--{name} was given twice")));
            }
            _ => return Err(unknown("channel", &name)),
        }
    }
    match (home, session) {
        (Some(home), Some(session)) => Ok(Some(ChannelArgs { home, session })),
        _ => Err(CoorError::Usage(
            "coor channel needs --home and --session (coor wrap gives them)".into(),
        )),
    }
}

/// The hand-off folder must be a real folder, not a link.
fn check_folder(dir: &Path) -> Result<(), CoorError> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() => Ok(()),
        _ => Err(CoorError::Config(format!(
            "{} is not the folder of a coor wrap session",
            dir.display()
        ))),
    }
}

/// Run `coor channel` until Claude Code closes its stdin.
pub fn run(words: &[String]) -> Result<u8, CoorError> {
    let Some(args) = parse(words)? else {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        out.write_all(USAGE.as_bytes())
            .and_then(|()| out.flush())
            .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))?;
        return Ok(0);
    };
    let dir = handoff::folder(&args.home, &args.session);
    check_folder(&dir)?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || server::lines(std::io::stdin().lock(), &tx));
    let mut server = server::Server::new(std::io::stdout().lock(), dir);
    let now = || jiff::Timestamp::now().as_second();
    let result = loop {
        let step = match rx.recv_timeout(POLL) {
            Ok(input) => server.input(input, now()),
            Err(RecvTimeoutError::Timeout) => Ok(()),
            Err(RecvTimeoutError::Disconnected) => break Ok(0),
        };
        let step = step.and_then(|()| server.poll(now()).map(drop));
        for note in server.notes.drain(..) {
            eprintln!("{note}");
        }
        if let Err(err) = step {
            break Err(CoorError::Io(format!("coor channel: {err}")));
        }
        // coor wrap ended and removed the folder: end cleanly.
        if server.gone() {
            break Ok(0);
        }
    };
    server.end();
    result
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
