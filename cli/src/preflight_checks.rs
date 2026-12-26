//! The built-in host checks of `coor preflight` (NeoTech/agent-swarm#265); host data from POSIX `df -P`, Linux procfs (`/proc/loadavg`, `/proc/meminfo`) and the BSD/macOS `sysctl` and `vm_stat` tools.

use std::io::Read;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::preflight::{Level, Limits, Outcome};

#[cfg(windows)]
#[path = "preflight_host_windows.rs"]
mod windows;

/// The time limit of one `--version` or `gh auth status` call.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
/// The retry time of a WAIT from a host limit.
pub const HOST_RETRY: u64 = 300;
/// The most output of one command that preflight keeps.
const MAX_OUTPUT: usize = 64 * 1024;

/// The result of one check, with a short detail for stderr.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub name: String,
    pub outcome: Outcome,
    pub detail: String,
    /// The usage is unknown because the tool has made no session file yet
    /// ([`crate::preflight_first_run`]). The reason text is for people only.
    pub no_session_yet: bool,
}

fn ready(name: &str, detail: String) -> Check {
    Check {
        name: name.into(),
        outcome: Outcome::Ready(Level::Full),
        detail,
        no_session_yet: false,
    }
}

fn wait(name: &str, reason: &str, retry: Option<u64>, detail: String) -> Check {
    Check {
        name: name.into(),
        outcome: Outcome::wait(reason, retry),
        detail,
        no_session_yet: false,
    }
}

/// The end of one command run with a time limit.
#[derive(Debug)]
pub struct Ran {
    /// None when the time limit ended the command.
    pub status: Option<ExitStatus>,
    pub stdout: String,
    /// True when the command wrote more than the kept 64 KiB.
    pub cut: bool,
}

/// Run a command with no input and a time limit. At the limit the command is
/// killed. Only the first 64 KiB of the output is kept; `cut` says that there was more.
pub fn run_limited(command: &mut Command, limit: Duration) -> std::io::Result<Ran> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let (send, receive) = mpsc::channel();
    if let Some(mut out) = child.stdout.take() {
        std::thread::spawn(move || {
            let (mut kept, mut chunk, mut cut) = (Vec::new(), [0u8; 8192], false);
            while let Ok(n) = out.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                let room = MAX_OUTPUT.saturating_sub(kept.len()).min(n);
                kept.extend_from_slice(&chunk[..room]);
                cut |= room < n;
            }
            let _ = send.send((kept, cut));
        });
    }
    // A huge limit must not overflow the clock (review of #286): wait without an end.
    let deadline = Instant::now().checked_add(limit);
    loop {
        if let Some(status) = child.try_wait()? {
            // A child process of the command can keep the output open: wait a short time only.
            let (out, cut) = receive
                .recv_timeout(Duration::from_secs(1))
                .unwrap_or_default();
            return Ok(Ran {
                status: Some(status),
                stdout: String::from_utf8_lossy(&out).into_owned(),
                cut,
            });
        }
        if deadline.is_some_and(|end| Instant::now() >= end) {
            kill_tree(&mut child);
            return Ok(Ran {
                status: None,
                stdout: String::new(),
                cut: false,
            });
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Kill a command at its time limit, with the processes that it started.
/// The usage command runs in its own process group on Unix (#286), so
/// `kill -KILL -<pid>` also stops a hung child of it. On Windows `taskkill /T` stops
/// the process tree. For a command that is not a group leader the group
/// kill finds no group and does nothing; the direct kill still runs.
pub(crate) fn kill_tree(child: &mut Child) {
    let id = child.id().to_string();
    let mut tree = if cfg!(windows) {
        let mut command = Command::new("taskkill");
        command.args(["/T", "/F", "/PID", &id]);
        command
    } else {
        let mut command = Command::new("kill");
        command.args(["-s", "KILL", "--", &format!("-{id}")]);
        command
    };
    let _ = tree
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

/// The output of a command that ends with success within the time limit.
pub(crate) fn output(program: &str, args: &[&str]) -> Option<String> {
    let mut command = Command::new(program);
    command.args(args).stderr(Stdio::null());
    let ran = run_limited(&mut command, PROBE_TIMEOUT).ok()?;
    ran.status.filter(ExitStatus::success).map(|_| ran.stdout)
}

/// The available bytes of `df -P -k` output (POSIX: 1024-byte blocks, the 4th field).
pub fn parse_df(text: &str) -> Option<u64> {
    let line = text.lines().nth(1)?;
    let kib: u64 = line.split_whitespace().nth(3)?.parse().ok()?;
    kib.checked_mul(1024)
}

/// The 1-minute load of `/proc/loadavg` (`0.52 0.58 ...`) or `sysctl -n vm.loadavg` (`{ 0.52 0.58 ... }`).
pub fn parse_loadavg(text: &str) -> Option<f64> {
    text.split_whitespace()
        .find(|word| *word != "{")?
        .parse()
        .ok()
        .filter(|load: &f64| load.is_finite() && *load >= 0.0)
}

/// The available memory (MB) and the used swap (percent, None without swap) of `/proc/meminfo`.
pub fn parse_meminfo(text: &str) -> (Option<u64>, Option<f64>) {
    let field = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
            .and_then(|rest| rest.split_whitespace().next()?.parse::<u64>().ok())
    };
    let memory = field("MemAvailable").map(|kib| kib / 1024);
    let swap = match (field("SwapTotal"), field("SwapFree")) {
        (Some(total), Some(free)) if total > 0 => {
            Some(100.0 * total.saturating_sub(free) as f64 / total as f64)
        }
        _ => None,
    };
    (memory, swap)
}

/// The available memory (MB) of macOS `vm_stat`: free, inactive and speculative pages.
pub fn parse_vm_stat(text: &str) -> Option<u64> {
    let page: u64 = text
        .lines()
        .next()?
        .split("page size of ")
        .nth(1)?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let pages = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|rest| rest.trim().trim_end_matches('.').parse::<u64>().ok())
    };
    let free = pages("Pages free:")?
        + pages("Pages inactive:").unwrap_or(0)
        + pages("Pages speculative:").unwrap_or(0);
    Some(free.saturating_mul(page) / (1024 * 1024))
}

/// The used swap (percent) of `sysctl -n vm.swapusage` (`total = 2048.00M  used = 1024.00M ...`). None without swap.
pub fn parse_swapusage(text: &str) -> Option<f64> {
    let value = |name: &str| -> Option<f64> {
        let rest = text.split(name).nth(1)?.trim_start().strip_prefix('=')?;
        rest.split_whitespace()
            .next()?
            .trim_end_matches('M')
            .parse()
            .ok()
    };
    let (total, used) = (value("total")?, value("used")?);
    (total > 0.0).then_some(100.0 * used / total)
}

/// The host data that the built-in checks compare. None: not measured on this system.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Host {
    pub disk_bytes: Option<u64>,
    pub load: Option<f64>,
    pub cpus: usize,
    pub memory_mb: Option<u64>,
    pub swap_percent: Option<f64>,
}

impl Host {
    /// Measure this host. Windows has no load average, and its page file is
    /// not a swap that says the same: these two stay empty (#676).
    pub fn measure() -> Host {
        let host = Host::from_tools();
        #[cfg(windows)]
        let host = Host {
            disk_bytes: windows::disk_bytes(),
            memory_mb: windows::memory_mb(),
            ..host
        };
        host
    }

    /// The values of procfs and of the system tools. A tool that is not on
    /// this system leaves its value empty.
    fn from_tools() -> Host {
        let procfs = |path: &str| std::fs::read_to_string(path).ok();
        let (mut memory_mb, mut swap_percent) = procfs("/proc/meminfo")
            .map(|text| parse_meminfo(&text))
            .unwrap_or((None, None));
        if memory_mb.is_none() {
            memory_mb = output("vm_stat", &[]).and_then(|text| parse_vm_stat(&text));
            swap_percent =
                output("sysctl", &["-n", "vm.swapusage"]).and_then(|t| parse_swapusage(&t));
        }
        Host {
            disk_bytes: output("df", &["-P", "-k", "."]).and_then(|text| parse_df(&text)),
            load: procfs("/proc/loadavg")
                .or_else(|| output("sysctl", &["-n", "vm.loadavg"]))
                .and_then(|text| parse_loadavg(&text)),
            cpus: std::thread::available_parallelism().map_or(1, usize::from),
            memory_mb,
            swap_percent,
        }
    }
}

const NOT_MEASURED: &str = "not measured on this system";

/// Compare the host data with the limits.
pub fn host_checks(host: &Host, limits: &Limits) -> Vec<Check> {
    let mut checks = Vec::new();
    let gb = |bytes: u64| bytes as f64 / 1e9;
    checks.push(match host.disk_bytes {
        None => ready("disk", NOT_MEASURED.into()),
        Some(b) if gb(b) < limits.min_disk_gb => {
            let text = format!("low disk: {:.1} GB free < {} GB", gb(b), limits.min_disk_gb);
            wait("disk", &text, Some(HOST_RETRY), text.clone())
        }
        Some(b) => ready("disk", format!("{:.1} GB free", gb(b))),
    });
    let max_load = limits.max_load.unwrap_or(2.0 * host.cpus.max(1) as f64);
    checks.push(match host.load {
        None => ready("load", NOT_MEASURED.into()),
        Some(load) if load > max_load => {
            let text = format!("high load: {load:.2} > {max_load}");
            wait("load", &text, Some(HOST_RETRY), text.clone())
        }
        Some(load) => ready("load", format!("{load:.2} <= {max_load}")),
    });
    checks.push(match host.memory_mb {
        None => ready("memory", NOT_MEASURED.into()),
        Some(mb) if mb < limits.min_memory_mb => {
            let text = format!(
                "low memory: {mb} MB available < {} MB",
                limits.min_memory_mb
            );
            wait("memory", &text, Some(HOST_RETRY), text.clone())
        }
        Some(mb) => ready("memory", format!("{mb} MB available")),
    });
    checks.push(match host.swap_percent {
        None => ready("swap", "no swap or not measured".into()),
        Some(used) if used > limits.max_swap_percent => {
            let text = format!(
                "swap pressure: {used:.0}% used > {}%",
                limits.max_swap_percent
            );
            wait("swap", &text, Some(HOST_RETRY), text.clone())
        }
        Some(used) => ready("swap", format!("{used:.0}% used")),
    });
    checks
}

/// True when the command starts and ends with success within the time limit.
fn runs(program: &str, args: &[&str]) -> bool {
    output(program, args).is_some()
}

/// Each configured binary runs with `--version`; the gh login works when `gh_login` is on.
pub fn tool_checks(limits: &Limits, runs: &dyn Fn(&str, &[&str]) -> bool) -> Vec<Check> {
    let mut checks: Vec<Check> = limits
        .binaries
        .iter()
        .map(|binary| {
            if runs(binary, &["--version"]) {
                ready(binary, "runs".into())
            } else {
                let text = format!("{binary} does not run");
                wait(binary, &text, None, format!("`{binary} --version` failed"))
            }
        })
        .collect();
    if limits.gh_login {
        checks.push(if runs("gh", &["auth", "status"]) {
            ready("gh-login", "gh auth status ok".into())
        } else {
            wait(
                "gh-login",
                "gh login fails",
                None,
                "`gh auth status` failed".into(),
            )
        });
    }
    checks
}

/// Each built-in check of this host.
pub fn builtin_checks(limits: &Limits) -> Vec<Check> {
    let mut checks = host_checks(&Host::measure(), limits);
    checks.extend(tool_checks(limits, &runs));
    checks
}

/// Print one check result on stderr.
pub fn show(check: &Check) {
    let state = match check.outcome {
        Outcome::Wait { .. } => "WAIT",
        Outcome::Ready(_) => "ok",
    };
    let detail = crate::shown::shown(&check.detail);
    eprintln!("preflight: {:<8} {state} ({detail})", check.name);
}
