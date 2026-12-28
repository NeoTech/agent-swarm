//! The number of builds that this host can start now, for the host snapshot (NeoTech/agent-swarm#679): from the text of `buildq --status` (public README of NeoTech/buildq) or from a command of the user that prints one number; wire format in docs/protocol.md, section 29.

use std::process::{Command, Stdio};
use std::time::Duration;

use serde::Deserialize;

use crate::preflight_checks::run_limited;

/// The broker feature of the snapshot field. An older broker refuses a snapshot with the field.
pub const FEATURE: &str = "free-builds";
/// The word of `[host] free_builds` for the build queue `buildq`.
pub const BUILDQ: &str = "buildq";
/// The highest number that the broker takes (`MAX_COUNT` in worker/src/host_snapshot.ts).
pub const MAX_FREE: u64 = 1_000_000;
/// The time limit of the command. The monitor delivers no message while it waits.
const LIMIT: Duration = Duration::from_secs(5);

/// `[host] free_builds`: the word `buildq`, or the words of a command that prints one whole number.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum FreeBuilds {
    Queue(String),
    Command(Vec<String>),
}

impl FreeBuilds {
    pub fn is_valid(&self) -> bool {
        match self {
            Self::Queue(word) => word == BUILDQ,
            Self::Command(words) => words.first().is_some_and(|w| !w.trim().is_empty()),
        }
    }

    /// Ask the build queue now. The error text is for the log of this host only: it never goes to the broker.
    pub fn read(&self) -> Result<u64, String> {
        self.read_within(LIMIT)
    }

    fn read_within(&self, limit: Duration) -> Result<u64, String> {
        match self {
            Self::Queue(_) => {
                let text = output(BUILDQ, &["--status".to_owned()], limit)?;
                parse_buildq(&text)
                    .ok_or_else(|| format!("cannot read the output of {BUILDQ} --status"))
            }
            Self::Command(words) => {
                let (program, args) = words.split_first().ok_or("the command is empty")?;
                parse_number(&output(program, args, limit)?).ok_or_else(|| {
                    format!("{program} did not print one whole number from 0 to {MAX_FREE}")
                })
            }
        }
    }
}

/// The output of a command that ends with success within the limit. No shell reads the words.
fn output(program: &str, args: &[String], limit: Duration) -> Result<String, String> {
    let mut command = Command::new(program);
    command.args(args).stderr(Stdio::null());
    // Its own process group: the time limit also stops a child process of the command.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let ran =
        run_limited(&mut command, limit).map_err(|err| format!("cannot run {program}: {err}"))?;
    match ran.status {
        None => Err(format!(
            "{program} did not end within {} s",
            limit.as_secs()
        )),
        Some(status) if !status.success() => Err(format!("{program} failed: {status}")),
        Some(_) => Ok(ran.stdout),
    }
}

/// One whole number, with white space around it.
pub fn parse_number(text: &str) -> Option<u64> {
    text.trim().parse().ok().filter(|n| *n <= MAX_FREE)
}

/// The builds that `buildq` can start now, from the text of `buildq --status`: its highest number of
/// builds less the running ones. It is 0 when no new build starts: a pause, a mistake in its config
/// file, too little free memory, or a build that waits already (a new one is behind it). `None` for
/// a text without the lines `running` and `waiting`: a different version of buildq is no number, not 0.
pub fn parse_buildq(text: &str) -> Option<u64> {
    let (mut free, mut waiting, mut closed) = (None, None, false);
    // The line of one build starts with spaces and holds its command: it is never read.
    for line in text.lines().filter(|l| !l.starts_with(char::is_whitespace)) {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["PAUSED" | "MISTAKE", ..] => closed = true,
            ["running", runs, "of", "at", "most", most] => {
                let (runs, most): (u64, u64) = (runs.parse().ok()?, most.parse().ok()?);
                free = Some(most.saturating_sub(runs));
            }
            ["waiting", count] => waiting = Some(count.parse::<u64>().ok()?),
            // Free memory that is not known does not stop a build of buildq.
            ["memory", have, "GiB", "available,", .., "needs", need, "GiB"] => {
                let (have, need): (f64, f64) = (have.parse().ok()?, need.parse().ok()?);
                closed |= have < need;
            }
            _ => {}
        }
    }
    let (free, waiting) = (free?, waiting?);
    Some(if closed || waiting > 0 {
        0
    } else {
        free.min(MAX_FREE)
    })
}

#[cfg(test)]
#[path = "host_free_tests.rs"]
mod tests;
