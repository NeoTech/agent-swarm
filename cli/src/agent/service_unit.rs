//! The service text of `coor agent service` (NeoTech/agent-swarm#331): a systemd user unit (systemd.service(5), systemd.exec(5), systemd.kill(5)) a launchd agent plist (launchd.plist(5)) or a Task Scheduler entry (service_task.rs) that runs `coor agent run`.

use std::path::{Path, PathBuf};

use crate::error::CoorError;

/// The service log in the agent folder: stdout and stderr of the loop.
/// The loop writes its own log to loop.log (#330).
pub const LOG_FILE: &str = "service.log";

/// The seconds between a failed loop and its restart.
pub const RESTART_S: u32 = 30;

/// The seconds that the service manager waits after SIGTERM before SIGKILL.
/// The loop needs up to 10 s to end the session group (#330).
pub const STOP_TIMEOUT_S: u32 = 30;

/// The service manager of the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A systemd user unit (Linux).
    Systemd,
    /// A launchd agent in the gui domain of the user (macOS).
    Launchd,
    /// An entry of the user in the Task Scheduler (Windows, #676).
    TaskScheduler,
}

impl Kind {
    /// The service manager of this build, or the reason of a refusal.
    pub fn host() -> Result<Kind, CoorError> {
        if cfg!(windows) {
            Ok(Kind::TaskScheduler)
        } else if cfg!(target_os = "linux") {
            Ok(Kind::Systemd)
        } else if cfg!(target_os = "macos") {
            Ok(Kind::Launchd)
        } else {
            Err(CoorError::Unsupported(
                "coor agent service needs systemd (Linux), launchd (macOS) or the Task Scheduler (Windows); run coor agent run <name> under the service manager of this host".into(),
            ))
        }
    }

    /// The name of the unit (systemd), the label (launchd) or the task name
    /// (Task Scheduler) of an agent.
    pub fn unit(self, name: &str) -> String {
        match self {
            Kind::Systemd => format!("coor-agent-{name}.service"),
            Kind::Launchd => format!("coor.agent.{name}"),
            Kind::TaskScheduler => format!("coor-agent-{name}"),
        }
    }

    /// The file name of the unit, the plist or the task.
    pub fn file_name(self, name: &str) -> String {
        match self {
            Kind::Systemd => self.unit(name),
            Kind::Launchd => format!("{}.plist", self.unit(name)),
            Kind::TaskScheduler => format!("{}.xml", self.unit(name)),
        }
    }

    /// The agent name in a file name of `file_name`, else None.
    pub fn name_of_file(self, file: &str) -> Option<String> {
        let name = match self {
            Kind::Systemd => file.strip_prefix("coor-agent-")?.strip_suffix(".service")?,
            Kind::Launchd => file.strip_prefix("coor.agent.")?.strip_suffix(".plist")?,
            Kind::TaskScheduler => file.strip_prefix("coor-agent-")?.strip_suffix(".xml")?,
        };
        super::layout::check_name(name).ok()?;
        Some(name.to_string())
    }

    /// The folder of the unit files under the home folder of the user.
    /// systemd: `$XDG_CONFIG_HOME/systemd/user` (default `~/.config`). The Task
    /// Scheduler keeps its own copy: the file is there for `check`.
    pub fn unit_dir(self, home: &Path, xdg_config: Option<&str>) -> PathBuf {
        match self {
            Kind::Systemd => xdg_config
                .filter(|dir| Path::new(dir).is_absolute())
                .map_or_else(|| home.join(".config"), PathBuf::from)
                .join("systemd/user"),
            Kind::Launchd => home.join("Library/LaunchAgents"),
            Kind::TaskScheduler => ["AppData", "Local", "coor", "services"]
                .iter()
                .fold(home.to_path_buf(), |dir, part| dir.join(part)),
        }
    }
}

/// The values of one service. Each path is a real path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub name: String,
    /// The coor program that the service runs.
    pub coor: PathBuf,
    /// The folder of the agent folders (`--agents-dir`).
    pub agents: PathBuf,
    /// The agent folder: the working folder and the place of the log.
    pub root: PathBuf,
    /// The PATH of the loop and its sessions.
    pub path: String,
}

impl Spec {
    pub(super) fn argv(&self) -> Vec<String> {
        vec![
            self.coor.display().to_string(),
            "agent".into(),
            "run".into(),
            self.name.clone(),
            "--agents-dir".into(),
            self.agents.display().to_string(),
        ]
    }

    pub(super) fn log(&self) -> String {
        self.root.join(LOG_FILE).display().to_string()
    }
}

/// The PATH of the service: the folder of coor, the folder of the tool, the
/// user folders and the system folders. The PATH of the caller is not
/// copied, so the text does not change with the shell that runs install.
/// On Windows these folders come before the PATH that Windows gives the user,
/// so the system folders are not in the text.
pub fn service_path(kind: Kind, coor: &Path, tool_dir: Option<&Path>, home: &Path) -> String {
    let mut dirs: Vec<String> = Vec::new();
    let user = [".local/bin", ".cargo/bin", "bin"].map(|d| {
        d.split('/')
            .fold(home.to_path_buf(), |dir, part| dir.join(part))
    });
    let system: &[&str] = match kind {
        Kind::Systemd => &["/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"],
        Kind::Launchd => &[
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
        ],
        Kind::TaskScheduler => &[],
    };
    let all = coor
        .parent()
        .into_iter()
        .chain(tool_dir)
        .map(|d| d.display().to_string())
        .chain(user.iter().map(|d| d.display().to_string()))
        .chain(system.iter().map(|d| d.to_string()));
    for dir in all {
        if !dir.is_empty() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs.join(if kind == Kind::TaskScheduler {
        ";"
    } else {
        ":"
    })
}

/// The text of the unit or the plist.
pub fn render(kind: Kind, spec: &Spec) -> Result<String, CoorError> {
    match kind {
        Kind::Systemd => systemd(spec),
        Kind::Launchd => launchd(spec),
        Kind::TaskScheduler => super::service_task::render(spec),
    }
}

/// A value that systemd reads as it is: no space, no quote, no `%`
/// specifier, no `$` variable, no `\` escape and no control character.
fn systemd_word(what: &str, value: &str) -> Result<String, CoorError> {
    let safe = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || "/._-+@,:~=".contains(c));
    if safe {
        Ok(value.to_string())
    } else {
        Err(CoorError::Config(format!(
            "the {what} {value:?} has a character that a systemd unit cannot hold without quoting \
             (a space, a quote, %, $, \\ or ;): use a folder with a plain path"
        )))
    }
}

fn systemd(spec: &Spec) -> Result<String, CoorError> {
    let argv = spec
        .argv()
        .iter()
        .map(|word| systemd_word("path", word))
        .collect::<Result<Vec<_>, _>>()?
        .join(" ");
    let root = systemd_word("agent folder", &spec.root.display().to_string())?;
    let path = systemd_word("PATH", &spec.path)?;
    let log = systemd_word("log file", &spec.log())?;
    let name = &spec.name;
    Ok(format!(
        "\
# Written by `coor agent service install {name}` (NeoTech/agent-swarm#331).
# `coor agent service check {name}` reports a hand edit; install writes this text again.
# A pause without a stop: touch {root}/STOP (a running session ends normally).
[Unit]
Description=coor agent {name}: the loop of coor agent run
StartLimitIntervalSec=0

[Service]
Type=simple
WorkingDirectory={root}
Environment=PATH={path}
ExecStart={argv}
# Exit 2 is a refusal at the start (a bad agent.env, no login): no restart.
Restart=on-failure
RestartSec={RESTART_S}
RestartPreventExitStatus=2
# Stop ends the whole process tree of the loop and its sessions.
KillMode=control-group
KillSignal=SIGTERM
TimeoutStopSec={STOP_TIMEOUT_S}
StandardOutput=append:{log}
StandardError=append:{log}

[Install]
WantedBy=default.target
"
    ))
}

/// The text in an XML comment. It cannot hold `--` (XML 1.0, section 2.5), and
/// a name or a path can (#652). A text without `--` stays the same, so `check`
/// finds no edit.
pub(super) fn comment(text: &str) -> String {
    text.replace("--", "-&#45;")
}

/// Escape an XML string (XML 1.0 section 2.4). A control character is refused.
pub(super) fn xml(value: &str) -> Result<String, CoorError> {
    if value.chars().any(char::is_control) {
        return Err(CoorError::Config(format!(
            "the value {value:?} has a control character; the service file cannot hold it"
        )));
    }
    Ok(value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;"))
}

fn launchd(spec: &Spec) -> Result<String, CoorError> {
    let label = xml(&Kind::Launchd.unit(&spec.name))?;
    let args = spec
        .argv()
        .iter()
        .map(|word| xml(word).map(|w| format!("    <string>{w}</string>\n")))
        .collect::<Result<String, _>>()?;
    let root = xml(&spec.root.display().to_string())?;
    let path = xml(&spec.path)?;
    let log = xml(&spec.log())?;
    let (name, shown_root) = (comment(&xml(&spec.name)?), comment(&root));
    Ok(format!(
        "\
<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">
<!-- Written by `coor agent service install {name}` (NeoTech/agent-swarm#331).
     `coor agent service check {name}` reports a hand edit; install writes this text again.
     A pause without a stop: touch {shown_root}/STOP (a running session ends normally).
     KeepAlive restarts the loop after a failed exit (not after exit 0).
     AbandonProcessGroup stays false: a stop ends the whole process group. -->
<plist version=\"1.0\">
<dict>
  <key>Label</key><string>{label}</string>
  <key>ProgramArguments</key>
  <array>
{args}  </array>
  <key>WorkingDirectory</key><string>{root}</string>
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key><string>{path}</string>
  </dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key>
  <dict>
    <key>SuccessfulExit</key><false/>
  </dict>
  <key>ThrottleInterval</key><integer>{RESTART_S}</integer>
  <key>ExitTimeOut</key><integer>{STOP_TIMEOUT_S}</integer>
  <key>AbandonProcessGroup</key><false/>
  <key>StandardOutPath</key><string>{log}</string>
  <key>StandardErrorPath</key><string>{log}</string>
</dict>
</plist>
"
    ))
}
