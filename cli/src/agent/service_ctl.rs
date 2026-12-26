//! The service manager calls of `coor agent service` (NeoTech/agent-swarm#331): `systemctl --user` and `loginctl` (systemctl(1), loginctl(1)), `launchctl` in the gui domain (launchctl(1)) or `schtasks` (service_ctl_tasks.rs).

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::CoorError;

use super::service_unit::Kind;

#[path = "service_ctl_tasks.rs"]
mod tasks;

/// The answer of one program run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Output {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Runs the programs of the service manager. Tests give a fake.
pub trait Runner {
    /// Run `program args` with a closed stdin. Err when it cannot start.
    fn run(&mut self, program: &str, args: &[&str]) -> Result<Output, String>;
    /// Wait a moment (a launchd bootout ends after its answer).
    fn pause(&mut self, time: Duration);
    /// True while a loop runs for the agent folder `root` (Task Scheduler).
    fn loop_runs(&mut self, root: &Path) -> bool {
        super::loop_lock::held(root)
    }
}

/// The real programs on the PATH of the caller.
pub struct SystemRunner;

impl Runner for SystemRunner {
    fn run(&mut self, program: &str, args: &[&str]) -> Result<Output, String> {
        let out = std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|err| format!("cannot run {program}: {err}"))?;
        Ok(Output {
            ok: out.status.success(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }

    fn pause(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// The state of one service.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// systemd and the Task Scheduler: enabled; launchd: loaded (bootstrapped).
    pub enabled: bool,
    pub running: bool,
    /// Running, or a start that is under way (systemd `activating`: also the
    /// wait before a restart). install starts nothing then.
    pub present: bool,
    /// The manager knows the unit (systemd: not `not-found`).
    pub found: bool,
    /// The state word of the manager (`active`, `failed`, `running`, ...).
    pub detail: String,
}

/// The service manager of this host.
pub struct Manager<'a> {
    pub kind: Kind,
    runner: &'a mut dyn Runner,
    /// The folder of the agent folders.
    agents: PathBuf,
    /// The gui domain of launchd: `gui/<uid>`.
    domain: String,
}

/// The first systemd with `StandardOutput=append:` (systemd.exec(5)).
pub const MIN_SYSTEMD: u32 = 240;

/// The major version in `Version=255.4-1ubuntu8`.
fn systemd_version(show: &str) -> Option<u32> {
    let value = show
        .lines()
        .find_map(|l| l.trim().strip_prefix("Version="))?;
    let digits: String = value.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// The seconds that `remove` and a changed install wait for launchd to
/// unload a job, or for a loop of the Task Scheduler to end: the stop time of
/// the plist and a margin.
const UNLOAD_WAIT_S: u32 = super::service_unit::STOP_TIMEOUT_S + 10;

fn first_line(text: &str) -> &str {
    text.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
}

impl<'a> Manager<'a> {
    /// Connect to the manager, or refuse cleanly when it is not available.
    pub fn connect(
        kind: Kind,
        agents: &Path,
        runner: &'a mut dyn Runner,
    ) -> Result<Manager<'a>, CoorError> {
        let unavailable = |why: String| CoorError::Unsupported(why);
        let mut manager = Manager {
            kind,
            runner,
            agents: agents.to_path_buf(),
            domain: String::new(),
        };
        match kind {
            Kind::Systemd => {
                let out = manager
                    .runner
                    .run("systemctl", &["--user", "show", "--property=Version"])
                    .map_err(|err| unavailable(format!("systemd is not available: {err}")))?;
                if !out.ok {
                    return Err(unavailable(format!(
                        "systemd --user is not available (no user manager for this login: {}); \
                         log in with a user session, or run coor agent run <name> under a different supervisor",
                        first_line(&out.stderr)
                    )));
                }
                let version = systemd_version(&out.stdout);
                if version.is_none_or(|v| v < MIN_SYSTEMD) {
                    return Err(unavailable(format!(
                        "systemd {} is too old: the unit needs StandardOutput=append: of systemd {MIN_SYSTEMD} or later",
                        version.map_or("of an unknown version".to_string(), |v| v.to_string())
                    )));
                }
            }
            Kind::Launchd => {
                let id = manager
                    .runner
                    .run("id", &["-u"])
                    .map_err(|err| unavailable(format!("cannot read the user id: {err}")))?;
                let uid = id.stdout.trim().to_string();
                if !id.ok || uid.is_empty() || !uid.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(unavailable("cannot read the user id (id -u)".into()));
                }
                manager.domain = format!("gui/{uid}");
                let domain = manager.domain.clone();
                let out = manager
                    .runner
                    .run("launchctl", &["print", &domain])
                    .map_err(|err| unavailable(format!("launchd is not available: {err}")))?;
                if !out.ok {
                    return Err(unavailable(format!(
                        "launchd has no {domain} domain (no login session of this user on the Mac): \
                         log in on the Mac once, then run install again"
                    )));
                }
            }
            Kind::TaskScheduler => manager.tasks_connect()?,
        }
        Ok(manager)
    }

    fn call(&mut self, program: &str, args: &[&str]) -> Result<Output, CoorError> {
        self.runner.run(program, args).map_err(CoorError::Io)
    }

    /// Run a command that must succeed.
    fn must(&mut self, program: &str, args: &[&str]) -> Result<(), CoorError> {
        let out = self.call(program, args)?;
        if out.ok {
            return Ok(());
        }
        Err(CoorError::Io(format!(
            "{program} {} failed: {}",
            args.join(" "),
            first_line(&out.stderr)
        )))
    }

    fn systemctl(&mut self, args: &[&str]) -> Result<(), CoorError> {
        let mut all = vec!["--user"];
        all.extend_from_slice(args);
        self.must("systemctl", &all)
    }

    fn target(&self, name: &str) -> String {
        format!("{}/{}", self.domain, self.kind.unit(name))
    }

    /// The state of the service of `name`.
    pub fn state(&mut self, name: &str) -> Result<State, CoorError> {
        let unit = self.kind.unit(name);
        match self.kind {
            Kind::Systemd => {
                let enabled = self.call("systemctl", &["--user", "is-enabled", &unit])?;
                let active = self.call("systemctl", &["--user", "is-active", &unit])?;
                let detail = active.stdout.trim().to_string();
                Ok(State {
                    enabled: enabled.stdout.trim() == "enabled",
                    running: detail == "active",
                    // A start or a restart wait that is under way.
                    present: matches!(detail.as_str(), "active" | "activating" | "reloading"),
                    found: enabled.stdout.trim() != "not-found",
                    detail,
                })
            }
            Kind::Launchd => {
                let out = self.call("launchctl", &["print", &self.target(name)])?;
                let detail = out
                    .stdout
                    .lines()
                    .find_map(|l| l.trim().strip_prefix("state = "))
                    .unwrap_or(if out.ok { "loaded" } else { "not loaded" })
                    .to_string();
                let running = out.ok && detail == "running";
                Ok(State {
                    enabled: out.ok,
                    running,
                    present: running,
                    found: out.ok,
                    detail,
                })
            }
            Kind::TaskScheduler => self.tasks_state(name),
        }
    }

    /// systemd reads the unit files again.
    pub fn reload(&mut self) -> Result<(), CoorError> {
        match self.kind {
            Kind::Systemd => self.systemctl(&["daemon-reload"]),
            Kind::Launchd | Kind::TaskScheduler => Ok(()),
        }
    }

    /// Make the service run the unit at `file`. `changed`: the file is new
    /// or has a new text. The answer lists the actions.
    pub fn start(
        &mut self,
        name: &str,
        file: &Path,
        changed: bool,
    ) -> Result<Vec<String>, CoorError> {
        let unit = self.kind.unit(name);
        let state = self.state(name)?;
        let mut done = Vec::new();
        match self.kind {
            Kind::Systemd => {
                if !state.enabled {
                    self.systemctl(&["enable", &unit])?;
                    done.push(format!("enable {unit}"));
                }
                if !state.present {
                    self.systemctl(&["start", &unit])?;
                    done.push(format!("start {unit}"));
                } else if changed {
                    self.systemctl(&["restart", &unit])?;
                    done.push(format!("restart {unit} (the running session ends)"));
                }
            }
            Kind::Launchd => {
                let target = self.target(name);
                if state.enabled && changed {
                    self.bootout(name)?;
                    done.push(format!("unload {unit} (the running session ends)"));
                }
                if !state.enabled || changed {
                    // A disabled label cannot be bootstrapped.
                    self.must("launchctl", &["enable", &target])?;
                    let domain = self.domain.clone();
                    let file = file.display().to_string();
                    self.must("launchctl", &["bootstrap", &domain, &file])?;
                    done.push(format!("load {unit}"));
                } else if !state.running {
                    self.must("launchctl", &["kickstart", &target])?;
                    done.push(format!("start {unit}"));
                }
            }
            Kind::TaskScheduler => return self.tasks_start(name, file, changed, &state),
        }
        Ok(done)
    }

    /// Unload a launchd job and wait until it is gone. bootout can answer
    /// with an error (36, "Operation now in progress") while the job still
    /// stops, so the answer is the state, not the exit code.
    fn bootout(&mut self, name: &str) -> Result<(), CoorError> {
        let target = self.target(name);
        let out = self.call("launchctl", &["bootout", &target])?;
        for _ in 0..UNLOAD_WAIT_S * 2 {
            if !self.state(name)?.enabled {
                return Ok(());
            }
            self.runner.pause(Duration::from_millis(500));
        }
        Err(CoorError::Io(format!(
            "launchd did not unload {target} in {UNLOAD_WAIT_S} s ({}); see launchctl print {target}",
            first_line(&out.stderr)
        )))
    }

    /// Stop and disable the service. True when it was known to the manager.
    pub fn stop(&mut self, name: &str) -> Result<bool, CoorError> {
        let unit = self.kind.unit(name);
        let state = self.state(name)?;
        match self.kind {
            Kind::Systemd => {
                // disable needs the unit file; a unit whose file is gone
                // can still run, and stop works without the file.
                if state.found && state.enabled {
                    self.systemctl(&["disable", "--now", &unit])?;
                } else if state.present || state.detail == "deactivating" {
                    self.systemctl(&["stop", &unit])?;
                } else {
                    return Ok(false);
                }
                // No failed state of the unit stays in the manager.
                let _ = self.call("systemctl", &["--user", "reset-failed", &unit]);
                return Ok(true);
            }
            Kind::Launchd => {
                if state.enabled {
                    self.bootout(name)?;
                    return Ok(true);
                }
            }
            Kind::TaskScheduler => return self.tasks_stop(name, &state),
        }
        Ok(false)
    }

    /// A note when systemd starts the user units only at login (no linger).
    pub fn linger_note(&mut self) -> Option<String> {
        if self.kind != Kind::Systemd {
            return None;
        }
        let uid = self
            .runner
            .run("id", &["-u"])
            .ok()
            .filter(|out| out.ok)
            .map(|out| out.stdout.trim().to_string())
            .filter(|uid| !uid.is_empty() && uid.bytes().all(|b| b.is_ascii_digit()));
        let linger = uid.map(|uid| {
            self.runner.run(
                "loginctl",
                &["show-user", &uid, "--property=Linger", "--value"],
            )
        });
        if matches!(&linger, Some(Ok(out)) if out.ok && out.stdout.trim() == "yes") {
            return None;
        }
        Some(
            "linger is off (or unknown): the agent starts at login and stops at logout, not at boot; \
             to start it at boot run: loginctl enable-linger"
                .into(),
        )
    }
}
