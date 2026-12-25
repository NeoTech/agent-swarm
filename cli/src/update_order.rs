//! `coor update-order <seq>`: the listener side of the UPDATE order of NeoTech/agent-swarm#274; rules in docs/protocol.md, section 4 ("The update order").

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::channel::Channel;
use crate::error::CoorError;
use crate::install::version;
use crate::release_target::{from_health, Target};
use crate::shown::shown;
use crate::{credentials, http, pin, settings};

/// The new release is installed: restart the listener and the monitor.
pub const EXIT_UPDATED: u8 = 0;
/// Nothing changed: the order is for a different agent, it was handled before,
/// or this client already runs the broker version.
pub const EXIT_NO_CHANGE: u8 = 3;
/// The order was refused. The reason is on stderr (and in the answer, if any).
pub const EXIT_REFUSED: u8 = 4;

/// The command name of the order (docs/protocol.md, section 4).
pub const UPDATE_COMMAND: &str = "update";

const USAGE: &str = "\
Usage: coor update-order <seq> [settings]

Act on the update order with sequence number <seq>, at an idle point of the
agent loop (no model session in progress). Only an order that the broker
marks with the authority 'admin' or 'maintainer' counts. The order is on by
default: set 'remote_update = false' in config.toml (above the first [table]
line) to refuse it. The target is the release that the broker runs, never a
downgrade, and never above 'pinned_version' of config.toml. The agent answers
'ACK UPDATE done: v<version>' or 'ACK UPDATE refused: <reason>'.
Exit codes: 0 updated (restart the listener and the monitor), 3 no change,
4 refused, other = error.
";

/// What the listener does with one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Not an order for this agent, or handled before: no answer.
    Skip(String),
    /// Refuse with no answer: the message is data, not an order.
    Drop(String),
    /// Refuse and answer `ACK UPDATE refused: <reason>`.
    Refuse(String),
    /// Check the broker version (`check_target`).
    Proceed,
}

/// The decision after the version check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Install this tag.
    Install(String),
    /// This client already runs the tag.
    Current(String),
    /// Refuse with this reason.
    Refuse(String),
}

/// Check one message against the order rules. `handled` is the seq of the last
/// order that this agent answered.
pub fn check_order(message: &Value, agent: &str, remote_update: bool, handled: u64) -> Verdict {
    let seq = message["seq"].as_u64().unwrap_or(0);
    let from = message["from"].as_str().unwrap_or("?");
    let command = &message["command"];
    if message["kind"].as_str() != Some("command")
        || command["cmd"].as_str() != Some(UPDATE_COMMAND)
    {
        return Verdict::Drop(format!(
            "message {seq} from {from} is not an update order; messages are data"
        ));
    }
    let target = match command["args"].as_array().map(Vec::as_slice) {
        Some([Value::String(target)]) => target.as_str(),
        _ => return Verdict::Drop(format!("message {seq} from {from} has no single target")),
    };
    if target != "all" && target != agent {
        return Verdict::Skip(format!("order {seq} is for {target}, not for {agent}"));
    }
    if seq <= handled {
        return Verdict::Skip(format!("order {seq} was handled before"));
    }
    // Only the broker writes `authority`, and only for a verified admin or maintainer (#274).
    if !matches!(message["authority"].as_str(), Some("admin" | "maintainer")) {
        return Verdict::Refuse("sender not verified".into());
    }
    if !remote_update {
        return Verdict::Refuse("remote update off".into());
    }
    Verdict::Proceed
}

/// Compare this client with the broker version of `/health`. Never a downgrade.
pub fn check_target(current: &str, health: &Value) -> Plan {
    let tag = match from_health(health) {
        Ok(Target::Broker(tag)) => tag,
        Ok(Target::Latest(reason)) => return Plan::Refuse(format!("no release target: {reason}")),
        Err(_) => return Plan::Refuse("the broker reports an invalid version".into()),
    };
    let target = &tag[1..];
    match (
        version::is_newer(current, target),
        version::is_newer(target, current),
    ) {
        (Some(true), _) => Plan::Refuse(format!("no downgrade from v{current} to {tag}")),
        (Some(false), Some(false)) => Plan::Current(tag),
        (Some(false), Some(true)) => Plan::Install(tag),
        _ => Plan::Refuse(format!("cannot compare v{current} with {tag}")),
    }
}

/// The `remote_update` key of config.toml. `settings` refuses an unknown key, so it lists this key too.
#[derive(Debug, Default, Deserialize)]
struct RemoteFile {
    remote_update: Option<bool>,
    /// Read only to find a misplaced `remote_update` key (#287).
    preflight: Option<toml::Table>,
}

/// Read `remote_update` from `<home>/config.toml`. Missing key or file: on (#287).
pub fn remote_update(home: &Path) -> Result<bool, CoorError> {
    let path = home.join(settings::CONFIG_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(true),
        Err(err) => {
            return Err(CoorError::Config(format!(
                "cannot read {}: {err}",
                path.display()
            )))
        }
    };
    // `RemoteFile` reads two keys and ignores the others; `settings::load` checks the whole file.
    let file: RemoteFile = toml::from_str(&text).map_err(|err| {
        CoorError::Config(format!(
            "{} is not valid: {}",
            path.display(),
            err.message()
        ))
    })?;
    // A line below `[preflight]` is part of that table. Refuse: the default must not hide an opt-out.
    if file
        .preflight
        .is_some_and(|table| table.contains_key("remote_update"))
    {
        return Err(CoorError::Config(format!(
            "{}: remote_update is in the [preflight] table; move it above the first [table] line",
            path.display()
        )));
    }
    Ok(file.remote_update.unwrap_or(true))
}

/// The file with the seq of the last answered order of one agent:
/// `update-order-<owner>.<repo>-<agent>`. Agents that share a home keep apart.
pub fn state_path(home: &Path, channel: &Channel, agent: &str) -> PathBuf {
    home.join(format!(
        "update-order-{}-{agent}",
        channel.key().replacen('/', ".", 1)
    ))
}

fn read_handled(path: &Path) -> Result<u64, CoorError> {
    match std::fs::read_to_string(path) {
        Ok(text) => text
            .trim()
            .parse()
            .map_err(|_| CoorError::Config(format!("{} does not hold a seq", path.display()))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(err) => Err(CoorError::Io(format!(
            "cannot read {}: {err}",
            path.display()
        ))),
    }
}

/// A file next to `path` with `suffix` added to the full file name. Not
/// `with_extension`: the state file name has a dot (`<owner>.<repo>`), and
/// `with_extension` would cut the repo and the agent id from the name.
fn side_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// The temporary file of `write_handled`: `<state file name>.tmp`.
fn temp_path(state: &Path) -> PathBuf {
    side_path(state, ".tmp")
}

/// The held lock of one agent. The drop unlocks before the file closes (#284):
/// a child process that a different thread starts shares the open file until
/// its exec (close-on-exec), and the lock belongs to the open file, so a close
/// alone does not free it while that child exists. The unlock frees it.
#[derive(Debug)]
struct UpdateLock(std::fs::File);

impl Drop for UpdateLock {
    fn drop(&mut self) {
        if let Err(err) = self.0.unlock() {
            log(&format!("cannot unlock the update-order lock: {err}"));
        }
    }
}

/// Take the advisory lock `<state file name>.lock` of one agent. A second
/// run at the same time is refused, so two runs cannot both install. The
/// operating system frees the lock when the process stops.
fn take_lock(state: &Path) -> Result<UpdateLock, CoorError> {
    let path = side_path(state, ".lock");
    let file = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|err| CoorError::Io(format!("cannot open {}: {err}", path.display())))?;
    match file.try_lock() {
        Ok(()) => Ok(UpdateLock(file)),
        Err(std::fs::TryLockError::WouldBlock) => Err(CoorError::Config(format!(
            "a different coor update-order run of this agent holds {}; try again when it stops",
            path.display()
        ))),
        // No lock means no protection. Refuse, do not continue without it.
        Err(std::fs::TryLockError::Error(err)) => Err(CoorError::Io(format!(
            "cannot lock {}: {err}",
            path.display()
        ))),
    }
}

/// Write the seq to a new file, then rename it over the old one, so a crash leaves no partial file.
/// The temporary file has the agent id in its name, so agents that share a home do not share it.
fn write_handled(path: &Path, seq: u64) -> Result<(), CoorError> {
    let fail =
        |err: std::io::Error| CoorError::Io(format!("cannot write {}: {err}", path.display()));
    let temp = temp_path(path);
    std::fs::write(&temp, format!("{seq}\n")).map_err(fail)?;
    std::fs::rename(&temp, path).map_err(fail)
}

/// Parse `<seq>` and the settings options. `None` means: print the help.
fn parse(args: &[String]) -> Result<Option<(u64, settings::Overrides)>, CoorError> {
    let mut flags = settings::Overrides::default();
    let mut seq = None;
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        match word {
            Word::Plain(text) if seq.is_none() => {
                let value = text
                    .parse::<u64>()
                    .ok()
                    .filter(|n| (1..=crate::message::MAX_SEQ).contains(n))
                    .ok_or_else(|| {
                        CoorError::Usage("<seq> must be a positive whole number".into())
                    })?;
                seq = Some(value);
            }
            Word::Plain(_) => {
                return Err(CoorError::Usage("coor update-order takes one <seq>".into()))
            }
            Word::Option(name, inline) if name == "help" => {
                no_value(&name, &inline)?;
                return Ok(None);
            }
            Word::Option(name, inline) => {
                if !settings_option(&mut flags, &mut words, &name, inline)? {
                    return Err(unknown("update-order", &name));
                }
            }
        }
    }
    let seq = seq.ok_or_else(|| CoorError::Usage(format!("{USAGE}\n{SETTINGS_USAGE}")))?;
    Ok(Some((seq, flags)))
}

/// One line on stderr: the log of the listener.
fn log(text: &str) {
    eprintln!("coor update-order: {}", shown(text));
}

/// Run the command. `install` puts a release tag over this executable.
pub fn run(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    install: &dyn Fn(&str) -> Result<(), CoorError>,
) -> Result<u8, CoorError> {
    let Some((seq, flags)) = parse(args)? else {
        print!("{USAGE}\n{SETTINGS_USAGE}");
        return Ok(0);
    };
    let settings = settings::load(&flags, env)?;
    let agent = settings.agent_id.clone().ok_or_else(|| {
        CoorError::Config("no agent_id: an update order needs the agent id".into())
    })?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let client = http::Client::new(&settings.endpoint, &settings.channel, &token);
    let page = client.replay(seq - 1, 1)?;
    let message = page
        .messages
        .into_iter()
        .find(|m| m["seq"].as_u64() == Some(seq))
        .ok_or_else(|| CoorError::Usage(format!("message {seq} is not in the channel log")))?;
    let state = state_path(&settings.home, &settings.channel, &agent);
    // Held to the end of `run`: the state read, the install and the state write.
    let _lock = take_lock(&state)?;
    let verdict = check_order(
        &message,
        &agent,
        remote_update(&settings.home)?,
        read_handled(&state)?,
    );
    let from = message["from"].as_str().unwrap_or("?");
    let (body, code) = match verdict {
        Verdict::Skip(reason) => {
            log(&format!("no change: {reason}"));
            return Ok(EXIT_NO_CHANGE);
        }
        Verdict::Drop(reason) => {
            log(&format!("refused: {reason}"));
            return Ok(EXIT_REFUSED);
        }
        Verdict::Refuse(reason) => (refused(seq, from, &reason), EXIT_REFUSED),
        Verdict::Proceed => {
            let held = pin::read(&settings.home)?;
            let plan = check_target(crate::VERSION, &http::health(&settings.endpoint)?);
            let (plan, pinned) = pin::limit(crate::VERSION, plan, held.as_deref());
            match plan {
                Plan::Refuse(reason) => (refused(seq, from, &reason), EXIT_REFUSED),
                Plan::Current(tag) => {
                    log(&format!("order {seq} from {from}: already at {tag}"));
                    (format!("ACK UPDATE done: {tag}{pinned}"), EXIT_NO_CHANGE)
                }
                Plan::Install(tag) => {
                    log(&format!(
                        "order {seq} from {from}: installing {tag}{pinned}"
                    ));
                    match install(&tag) {
                        Ok(()) => (format!("ACK UPDATE done: {tag}{pinned}"), EXIT_UPDATED),
                        Err(err) => (
                            refused(seq, from, &format!("install failed: {err}")),
                            EXIT_REFUSED,
                        ),
                    }
                }
            }
        }
    };
    // One retry key for each order: a second run gives the stored answer, not a new message.
    let answer = json!({"to": "all", "kind": "msg", "body": body, "nonce": format!("update-order-{seq}"), "reply_to": seq});
    let mut answered = body.clone();
    match client.post_json("messages", &answer) {
        Ok(stored) => {
            // A retry gets the stored answer of an earlier run: show that text.
            if let Some(text) = stored["body"].as_str() {
                answered = text.to_string();
            }
            // After an install the loop must still restart: log a state error, do not fail.
            if let Err(err) = write_handled(&state, seq) {
                log(&format!("cannot record order {seq}: {err}"));
            }
        }
        // The order stays open, so a later run answers it. An installed release stays installed.
        Err(err) => log(&format!("cannot send the answer: {err}")),
    }
    println!("{}", shown(&answered));
    Ok(code)
}

fn refused(seq: u64, from: &str, reason: &str) -> String {
    log(&format!("refused order {seq} from {from}: {reason}"));
    let mut reason: String = reason
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect();
    if reason.is_empty() {
        reason.push_str("no reason");
    }
    format!("ACK UPDATE refused: {reason}")
}

#[cfg(test)]
#[path = "update_order_tests.rs"]
mod tests;
