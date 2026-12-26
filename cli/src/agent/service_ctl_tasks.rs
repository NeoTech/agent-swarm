//! The Task Scheduler calls of `coor agent service` on Windows (NeoTech/agent-swarm#676): `schtasks` (its public command reference), and the end of a loop with a stop-request file, because Windows has no SIGTERM. Only exit codes and XML tags are read: the other text of `schtasks` is in the language of the system.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::CoorError;

use super::super::loop_lock::STOP_REQUEST_FILE;
use super::{first_line, Manager, State, UNLOAD_WAIT_S};

const POLL: Duration = Duration::from_millis(500);

/// The polls that install waits for a started loop, about 10 s.
const START_POLLS: u32 = 20;

impl Manager<'_> {
    pub(super) fn tasks_connect(&mut self) -> Result<(), CoorError> {
        match self.runner.run("schtasks", &["/?"]) {
            Ok(out) if out.ok => Ok(()),
            Ok(out) => Err(CoorError::Unsupported(format!(
                "the Task Scheduler is not available: {}",
                first_line(&out.stderr)
            ))),
            Err(err) => Err(CoorError::Unsupported(format!(
                "the Task Scheduler is not available: {err}"
            ))),
        }
    }

    fn root(&self, name: &str) -> PathBuf {
        self.agents.join(name)
    }

    /// The loop itself says that it runs: it holds the lock of its folder.
    /// The state word of `schtasks` is in the language of the system.
    pub(super) fn tasks_state(&mut self, name: &str) -> Result<State, CoorError> {
        let unit = self.kind.unit(name);
        let out = self.call("schtasks", &["/Query", "/TN", &unit, "/XML"])?;
        // The answer can be UTF-16 text: without its zero bytes it is ASCII.
        let xml = out.stdout.replace('\0', "");
        let enabled = out.ok && !xml.contains("<Enabled>false</Enabled>");
        let running = self.runner.loop_runs(&self.agents.join(name));
        let detail = match (out.ok, enabled, running) {
            (_, _, true) => "running",
            (false, ..) => "not registered",
            (true, false, _) => "disabled",
            (true, true, _) => "ready",
        };
        Ok(State {
            enabled,
            running,
            present: running,
            found: out.ok,
            detail: detail.into(),
        })
    }

    pub(super) fn tasks_start(
        &mut self,
        name: &str,
        file: &Path,
        changed: bool,
        state: &State,
    ) -> Result<Vec<String>, CoorError> {
        let unit = self.kind.unit(name);
        let mut done = Vec::new();
        if changed || !state.enabled {
            // A disabled task does not start the loop again after its end.
            if state.found {
                self.must("schtasks", &["/Change", "/TN", &unit, "/DISABLE"])?;
                if self.end_loop(name)? {
                    done.push(format!("stop {unit} (the running session ends)"));
                }
            }
            let file = file.display().to_string();
            self.must("schtasks", &["/Create", "/TN", &unit, "/XML", &file, "/F"])?;
            done.push(format!("register {unit}"));
        } else if state.running {
            return Ok(done);
        }
        self.must("schtasks", &["/Run", "/TN", &unit])?;
        done.push(format!("start {unit}"));
        let root = self.root(name);
        for poll in 1..=START_POLLS {
            if self.runner.loop_runs(&root) {
                break;
            }
            self.runner.pause(POLL);
            // The old process can need a moment for its end, and the Task
            // Scheduler ignores a start in that time.
            if poll % 6 == 0 {
                let _ = self.call("schtasks", &["/Run", "/TN", &unit])?;
            }
        }
        Ok(done)
    }

    /// Stop and delete the task. False when the Task Scheduler has none: a
    /// loop that a person started by hand then runs on.
    pub(super) fn tasks_stop(&mut self, name: &str, state: &State) -> Result<bool, CoorError> {
        if !state.found {
            return Ok(false);
        }
        let unit = self.kind.unit(name);
        self.must("schtasks", &["/Change", "/TN", &unit, "/DISABLE"])?;
        self.end_loop(name)?;
        self.must("schtasks", &["/Delete", "/TN", &unit, "/F"])?;
        Ok(true)
    }

    /// Ask the loop for its end and wait until its lock is free. The loop then
    /// ended its session and released its leases. True when a loop ran.
    fn end_loop(&mut self, name: &str) -> Result<bool, CoorError> {
        let root = self.root(name);
        let request = root.join(STOP_REQUEST_FILE);
        if !self.runner.loop_runs(&root) {
            return Ok(false);
        }
        let mut ended = false;
        for poll in 0..UNLOAD_WAIT_S * 2 {
            // A loop that starts now removes an old request: write it again.
            if !request.exists() {
                std::fs::write(&request, "coor agent service\n").map_err(|err| {
                    CoorError::Io(format!("cannot write {}: {err}", request.display()))
                })?;
            }
            self.runner.pause(POLL);
            if !self.runner.loop_runs(&root) {
                ended = true;
                break;
            }
            // The loop does not answer: end its process. Its job then ends
            // each process of the session.
            if poll == UNLOAD_WAIT_S * 2 - 10 {
                let unit = self.kind.unit(name);
                let _ = self.call("schtasks", &["/End", "/TN", &unit])?;
            }
        }
        let _ = std::fs::remove_file(&request);
        if ended {
            return Ok(true);
        }
        Err(CoorError::Io(format!(
            "the loop of agent {name} did not end in {UNLOAD_WAIT_S} s: end the process that holds {}",
            root.join("loop.lock").display()
        )))
    }
}
