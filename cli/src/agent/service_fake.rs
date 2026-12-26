//! A fake systemctl, loginctl, launchctl and schtasks and an agent folder for the tests of `coor agent service` (NeoTech/agent-swarm#331).

use std::path::PathBuf;
use std::time::Duration;

use super::super::*;
use crate::agent::service_ctl::Output;

/// A fake token in the agent folder: it must never reach a unit.
pub(super) const TOKEN: &str = "coor_tok_DO_NOT_LEAK_7f3a9c";

/// A fake service manager: one service, its state and each call.
#[derive(Default)]
pub(super) struct Fake {
    pub(super) unavailable: bool,
    pub(super) enabled: bool,
    pub(super) running: bool,
    pub(super) linger: bool,
    /// The `Version=` answer; None: a current systemd.
    pub(super) version: Option<&'static str>,
    /// systemd waits before a restart (`activating`).
    pub(super) activating: bool,
    /// The unit file is gone (`is-enabled` prints `not-found`).
    pub(super) not_found: bool,
    /// launchd: the number of `print` calls after a bootout that still show
    /// the job (a slow stop); bootout then answers error 36.
    pub(super) slow_unload: u32,
    pub(super) unloading: Option<u32>,
    /// The Task Scheduler has the task.
    pub(super) registered: bool,
    /// The loop does not answer a stop request (#676).
    pub(super) stuck: bool,
    /// A call that contains this text answers with an error.
    pub(super) fail_on: Option<&'static str>,
    pub(super) calls: Vec<String>,
}

impl Runner for Fake {
    fn run(&mut self, program: &str, args: &[&str]) -> Result<Output, String> {
        let line = format!("{program} {}", args.join(" "));
        self.calls.push(line.clone());
        let ok = |stdout: &str| {
            Ok(Output {
                ok: true,
                stdout: stdout.into(),
                stderr: String::new(),
            })
        };
        let fail = Ok(Output {
            ok: false,
            stdout: String::new(),
            stderr: "Failed to connect to bus: No medium found\n".into(),
        });
        if self.fail_on.is_some_and(|part| line.contains(part)) {
            return fail;
        }
        let rest: Vec<&str> = args.iter().copied().filter(|a| *a != "--user").collect();
        match (program, rest.as_slice()) {
            ("id", _) => ok("501\n"),
            ("loginctl", _) => ok(if self.linger { "yes\n" } else { "no\n" }),
            ("systemctl", ["show", ..]) | ("launchctl", ["print", "gui/501"]) => {
                if self.unavailable {
                    fail
                } else {
                    let version = self.version.unwrap_or("255.4-1ubuntu8");
                    ok(&format!("Version={version}\n"))
                }
            }
            ("systemctl", ["is-enabled", _]) => ok(match (self.not_found, self.enabled) {
                (true, _) => "not-found\n",
                (false, true) => "enabled\n",
                (false, false) => "disabled\n",
            }),
            ("systemctl", ["is-active", _]) => ok(match (self.running, self.activating) {
                (true, _) => "active\n",
                (false, true) => "activating\n",
                (false, false) => "inactive\n",
            }),
            ("systemctl", ["daemon-reload" | "reset-failed", ..])
            | ("launchctl", ["enable", _]) => ok(""),
            ("systemctl", ["stop", _]) => {
                self.running = false;
                self.activating = false;
                ok("")
            }
            ("launchctl", ["bootout", _]) if self.slow_unload > 0 => {
                self.running = false;
                self.unloading = Some(self.slow_unload);
                Ok(Output {
                    ok: false,
                    stdout: String::new(),
                    stderr: "Boot-out failed: 36: Operation now in progress\n".into(),
                })
            }
            ("launchctl", ["print", _]) if self.unloading.is_some() => {
                if self.unloading == Some(0) {
                    self.unloading = None;
                    self.enabled = false;
                    return fail;
                }
                self.unloading = self.unloading.map(|n| n - 1);
                ok("coor.agent.bot = {\n\tstate = exiting\n}\n")
            }
            ("systemctl", ["enable", _]) => {
                self.enabled = true;
                ok("")
            }
            ("systemctl", ["start" | "restart", _]) | ("launchctl", ["kickstart", _]) => {
                self.running = true;
                ok("")
            }
            ("systemctl", ["disable", "--now", _]) | ("launchctl", ["bootout", _]) => {
                self.enabled = false;
                self.running = false;
                ok("")
            }
            ("launchctl", ["bootstrap", "gui/501", _]) => {
                self.enabled = true;
                self.running = true;
                ok("")
            }
            ("launchctl", ["print", _]) if self.enabled => ok(if self.running {
                "coor.agent.bot = {\n\tstate = running\n}\n"
            } else {
                "coor.agent.bot = {\n\tstate = not running\n}\n"
            }),
            ("launchctl", ["print", _]) => fail,
            ("schtasks", ["/?"]) if self.unavailable => fail,
            ("schtasks", ["/?"]) => ok(""),
            ("schtasks", ["/Query", "/TN", _, "/XML"]) if self.registered => ok(&format!(
                "<Task><Settings><Enabled>{}</Enabled></Settings></Task>",
                self.enabled
            )),
            ("schtasks", ["/Query", ..]) => fail,
            ("schtasks", ["/Change", "/TN", _, "/DISABLE"]) => {
                self.enabled = false;
                ok("")
            }
            ("schtasks", ["/Create", "/TN", _, "/XML", _, "/F"]) => {
                self.registered = true;
                self.enabled = true;
                ok("")
            }
            ("schtasks", ["/Run", "/TN", _]) => {
                self.running = true;
                ok("")
            }
            ("schtasks", ["/End", "/TN", _]) => {
                self.running = false;
                ok("")
            }
            ("schtasks", ["/Delete", "/TN", _, "/F"]) => {
                self.registered = false;
                self.enabled = false;
                ok("")
            }
            _ => Err(format!("unexpected call: {line}")),
        }
    }

    fn pause(&mut self, _: Duration) {}

    /// The loop ends when it finds the stop request in its folder.
    fn loop_runs(&mut self, root: &Path) -> bool {
        if !self.stuck && root.join("loop.end").exists() {
            self.running = false;
        }
        self.running
    }
}

impl Fake {
    /// The calls that change the manager (not a query).
    pub(super) fn changes(&self) -> Vec<&String> {
        let query = [
            "show",
            "is-enabled",
            "is-active",
            "print",
            "id -u",
            "loginctl",
            "schtasks /?",
            "schtasks /Query",
        ];
        self.calls
            .iter()
            .filter(|c| !query.iter().any(|q| c.contains(q)))
            .collect()
    }
}

pub(super) struct Fixture {
    pub(super) dir: PathBuf,
    pub(super) agents: PathBuf,
    pub(super) host: Host,
}

pub(super) fn fixture(tag: &str, kind: Kind) -> Fixture {
    let dir = std::env::temp_dir().join(format!("coor-service-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = std::fs::canonicalize(dir).unwrap();
    let agents = dir.join("agents");
    let root = agents.join("bot");
    std::fs::create_dir_all(root.join("coor")).unwrap();
    std::fs::write(root.join("agent.env"), "AGENT=bot\nTOOL=codex\n").unwrap();
    std::fs::write(
        root.join("coor/credentials"),
        format!("[channel]\ntoken = \"{TOKEN}\"\n"),
    )
    .unwrap();
    let tools = dir.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    std::fs::write(tools.join("codex"), "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(tools.join("codex"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }
    let host = Host {
        kind,
        home: dir.join("home"),
        unit_dir: dir.join("units"),
        coor: dir.join("bin/coor"),
        path: Some(format!("/nowhere:{}", tools.display())),
    };
    Fixture { dir, agents, host }
}

pub(super) fn args(action: Action, name: Option<&str>) -> ServiceArgs {
    ServiceArgs {
        action,
        name: name.map(str::to_string),
        all: name.is_none(),
        ..ServiceArgs::default()
    }
}

pub(super) fn go(
    f: &Fixture,
    args: &ServiceArgs,
    fake: &mut Fake,
) -> (Result<u8, CoorError>, String) {
    let mut out = Vec::new();
    let result = run_on(args, &f.host, &f.agents, fake, &mut out);
    (result, String::from_utf8(out).unwrap())
}

pub(super) fn unit_file(f: &Fixture) -> PathBuf {
    f.host.unit_dir.join(f.host.kind.file_name("bot"))
}
