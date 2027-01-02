//! The start and the end of the channel delivery of `coor wrap` (NeoTech/agent-swarm#480): the refusal for a tool that is not Claude Code, the private MCP config that names this binary by its absolute path, the added program arguments, and the removal of the hand-off folder; the config form and the flags are from the Claude Code MCP and channels documentation.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::thread::JoinHandle;

use serde_json::json;

use crate::error::CoorError;
use crate::wrap::feed::Feed;
use crate::wrap::screen::Profile;

use super::handoff::{self, Writer};
use super::mcp::SERVER_NAME;
use super::route::{self, End, Options};

/// The flag of Claude Code that loads a channel that is not on the
/// approved list. It shows a warning dialog at each start.
pub const DEV_CHANNELS_FLAG: &str = "--dangerously-load-development-channels";

/// The one tool profile that can take channel events.
pub const CLAUDE: &str = "claude";

/// Refuse the channel delivery for a tool that is not Claude Code.
pub fn check_tool(profile: Option<&Profile>, tool: &str) -> Result<(), CoorError> {
    if profile.is_some_and(|profile| profile.name == CLAUDE) {
        return Ok(());
    }
    Err(CoorError::Usage(format!(
        "the channel delivery works only with the claude tool profile, not '{tool}': \
         give --tool claude for a start script of claude, or use deliver = \"type\""
    )))
}

/// The MCP config: one stdio server `coor` that runs this binary by its
/// absolute path with `channel`, the settings folder and the session.
pub fn mcp_config(exe: &Path, home: &Path, session: &str) -> Result<String, CoorError> {
    let text = |path: &Path| {
        path.to_str()
            .filter(|_| path.is_absolute())
            .map(str::to_string)
            .ok_or_else(|| {
                CoorError::Config(format!(
                    "the channel delivery needs an absolute UTF-8 path: {}",
                    path.display()
                ))
            })
    };
    let config = json!({
        "mcpServers": {
            SERVER_NAME: {
                "type": "stdio",
                "command": text(exe)?,
                "args": ["channel", "--home", text(home)?, "--session", session],
            }
        }
    });
    serde_json::to_string_pretty(&config)
        .map_err(|err| CoorError::Io(format!("cannot write the MCP config: {err}")))
}

/// The program with the two added options of Claude Code at the end.
pub fn program_args(program: &[String], config: &Path) -> Vec<String> {
    let mut words = program.to_vec();
    words.extend([
        "--mcp-config".to_string(),
        config.display().to_string(),
        DEV_CHANNELS_FLAG.to_string(),
        format!("server:{SERVER_NAME}"),
    ]);
    words
}

/// The running channel delivery. A drop removes the hand-off folder.
pub struct Session {
    dir: PathBuf,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<End>>,
}

/// What the start gives to the pseudo-terminal loop.
pub struct Started {
    pub session: Session,
    /// The program with the added options.
    pub program: Vec<String>,
    /// The typed lines after a change to the typed delivery.
    pub feed: Receiver<Feed>,
    /// The MCP config file.
    pub config: PathBuf,
}

/// What the channel server needs of this coor.
pub struct Own<'a> {
    /// The coor file, read before the preflight of the start: a `WAIT` can
    /// hold the start for hours, and an install can replace the file (#697).
    pub exe: Option<&'a Path>,
    /// The settings folder.
    pub home: &'a Path,
}

/// Make the hand-off folder and the MCP config of this process, and start
/// the delivery thread.
pub fn start(
    home: &Path,
    program: &[String],
    feed: Receiver<Feed>,
    early: Vec<Feed>,
    options: Options,
    note: Box<dyn FnMut(&str) + Send>,
) -> Result<Started, CoorError> {
    let exe = crate::wrap::own_exe();
    let own = Own {
        exe: exe.as_deref(),
        home,
    };
    start_gated(&own, program, feed, early, options, note, None)
}

/// Make the hand-off folder and the MCP config of this process, and start
/// the delivery thread with an optional per-task preflight gate (#541).
pub fn start_gated(
    own: &Own,
    program: &[String],
    feed: Receiver<Feed>,
    early: Vec<Feed>,
    options: Options,
    note: Box<dyn FnMut(&str) + Send>,
    gate: Option<crate::wrap::preflight::Gate>,
) -> Result<Started, CoorError> {
    let home = own.home;
    let exe = own
        .exe
        .ok_or_else(|| CoorError::Io("cannot find this executable".into()))?;
    let session = handoff::new_session()
        .map_err(|err| CoorError::Io(format!("cannot make the channel session: {err}")))?;
    let dir = handoff::folder(home, &session);
    let fail = |what: &str, path: &Path, err: std::io::Error| {
        CoorError::Io(format!(
            "cannot make the channel {what} {}: {err}",
            path.display()
        ))
    };
    let writer = Writer::create(&dir).map_err(|err| fail("folder", &dir, err))?;
    let config = writer
        .write_file(handoff::MCP_CONFIG, &mcp_config(exe, home, &session)?)
        .map_err(|err| fail("MCP config", &dir.join(handoff::MCP_CONFIG), err))?;
    let stop = Arc::new(AtomicBool::new(false));
    let (typed, handle) =
        route::start_gated(writer, feed, early, options, note, Arc::clone(&stop), gate);
    Ok(Started {
        session: Session {
            dir,
            stop,
            handle: Some(handle),
        },
        program: program_args(program, &config),
        feed: typed,
        config,
    })
}

/// The stderr line of events that no server read, or `None`.
pub fn end_line(end: &End, log: &str) -> Option<String> {
    (end.unread > 0).then(|| {
        format!(
            "coor wrap: {} channel event(s) were not read by the channel server. \
             The messages are in the log {log}",
            end.unread
        )
    })
}

impl Session {
    /// Stop the delivery thread and remove the hand-off folder.
    pub fn finish(mut self) -> End {
        self.stop.store(true, Ordering::SeqCst);
        let end = self
            .handle
            .take()
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();
        let _ = std::fs::remove_dir_all(&self.dir);
        end
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
