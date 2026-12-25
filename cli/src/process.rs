//! The process version of a channel (NeoTech/agent-swarm#517): `coor process` shows it, a privileged caller sets a higher version, and an agent records the version it read; wire format in docs/protocol.md, section 32.

use serde_json::json;

use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::{credentials, http, settings};

/// The largest version (`MAX_PROCESS_VERSION` of worker/src/process_version.ts).
pub const MAX_VERSION: u32 = 2_147_483_647;
pub(super) const MAX_FILES: usize = 64;
/// The most files that the broker names as missed (`MAX_MISSED_FILES` of the worker).
pub(super) const MAX_MISSED: usize = 256;
pub(super) const MAX_PATH: usize = 200;
pub(super) const MAX_SUMMARY: usize = 500;

#[path = "process_view.rs"]
mod view;

use view::{is_commit, is_path, is_summary, notice, parse, render};

pub const USAGE: &str = "\
Usage: coor process [settings]
       coor process set --version <n> --summary <text> [--commit <sha>] [--file <path>]... [settings]
       coor process read [--version <n>] [settings]

Show the process version of the channel, the files of the last change and the version you read.
set stores a higher version. The caller is an admin, a channel-admin, a coordinator or the holder of coordinator:main.
read records the version you read. With no --version, it records the channel version.
Re-read the files that you missed before you take a lease, then run read --version with the version you read.
";

fn bad() -> CoorError {
    CoorError::Protocol("invalid process version answer".into())
}

fn parse_version(text: &str) -> Result<u32, CoorError> {
    let n: u32 = text.parse().map_err(|_| {
        CoorError::Usage(format!(
            "--version needs an integer from 1 to {MAX_VERSION}"
        ))
    })?;
    if (1..=MAX_VERSION).contains(&n) {
        Ok(n)
    } else {
        Err(CoorError::Usage(format!(
            "--version needs an integer from 1 to {MAX_VERSION}"
        )))
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Show,
    Set {
        version: u32,
        commit: Option<String>,
        files: Vec<String>,
        summary: String,
    },
    Read {
        version: Option<u32>,
    },
}

fn once<T>(slot: &mut Option<T>, name: &str, value: T) -> Result<(), CoorError> {
    if slot.is_some() {
        return Err(CoorError::Usage(format!("--{name} was given twice")));
    }
    *slot = Some(value);
    Ok(())
}

fn parse_args(args: &[String]) -> Result<Option<(Action, settings::Overrides)>, CoorError> {
    let mut overrides = settings::Overrides::default();
    let mut words = Words::new(args);
    let mut action: Option<&str> = None;
    let mut version: Option<String> = None;
    let mut summary: Option<String> = None;
    let mut commit: Option<String> = None;
    let mut files = Vec::new();
    while let Some(word) = words.next() {
        match word {
            Word::Option(name, inline) if name == "help" => {
                no_value(&name, &inline)?;
                return Ok(None);
            }
            Word::Plain(text) => {
                if action.is_some() {
                    return Err(CoorError::Usage(USAGE.into()));
                }
                if !matches!(text.as_str(), "show" | "set" | "read") {
                    return Err(CoorError::Usage(USAGE.into()));
                }
                action = Some(match text.as_str() {
                    "show" => "show",
                    "set" => "set",
                    "read" => "read",
                    _ => "show",
                });
            }
            Word::Option(name, inline) => match name.as_str() {
                "version" => once(&mut version, "version", words.value(&name, inline)?)?,
                "summary" => once(&mut summary, "summary", words.value(&name, inline)?)?,
                "commit" => once(&mut commit, "commit", words.value(&name, inline)?)?,
                "file" => files.push(words.value(&name, inline)?),
                other => {
                    if !settings_option(&mut overrides, &mut words, other, inline)? {
                        return Err(unknown("process", other));
                    }
                }
            },
        }
    }
    let action = match action.unwrap_or("show") {
        "show"
            if version.is_none() && summary.is_none() && commit.is_none() && files.is_empty() =>
        {
            Action::Show
        }
        "read" if summary.is_none() && commit.is_none() && files.is_empty() => Action::Read {
            version: version.map(|v| parse_version(&v)).transpose()?,
        },
        "set" => {
            let version = parse_version(
                &version.ok_or_else(|| CoorError::Usage("--version is required for set".into()))?,
            )?;
            let summary =
                summary.ok_or_else(|| CoorError::Usage("--summary is required for set".into()))?;
            if !is_summary(&summary) || summary.is_empty() {
                return Err(CoorError::Usage(
                    "--summary needs one line of at most 500 characters and no token".into(),
                ));
            }
            let commit = match commit {
                None => None,
                Some(text) if is_commit(&text) => Some(text),
                Some(_) => {
                    return Err(CoorError::Usage(
                        "--commit needs 7 to 64 lower-case hex characters".into(),
                    ))
                }
            };
            if files.len() > MAX_FILES || files.iter().any(|f| !is_path(f)) {
                return Err(CoorError::Usage(
                    "--file needs a relative path of letters, digits, '.', '_' , '-' and '/'"
                        .into(),
                ));
            }
            if files.len()
                != files
                    .iter()
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
            {
                return Err(CoorError::Usage(
                    "--file was given twice for the same path".into(),
                ));
            }
            Action::Set {
                version,
                commit,
                files,
                summary,
            }
        }
        _ => return Err(CoorError::Usage(USAGE.into())),
    };
    Ok(Some((action, overrides)))
}

fn client(
    overrides: &settings::Overrides,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<http::Client, CoorError> {
    let settings = settings::load(overrides, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    Ok(http::Client::new(
        &settings.endpoint,
        &settings.channel,
        &token,
    ))
}

/// `coor process`. Each token can show the version and record its own read.
pub fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let Some((action, overrides)) = parse_args(args)? else {
        return Ok(format!("{USAGE}\n{SETTINGS_USAGE}"));
    };
    let http = client(&overrides, env)?;
    match action {
        Action::Show => Ok(render(&parse(&http.get_json("process")?)?)),
        Action::Read { version } => {
            let version = match version {
                Some(n) => n,
                None => parse(&http.get_json("process")?)?
                    .version
                    .ok_or_else(|| CoorError::Usage("the channel has no process version".into()))?,
            };
            let view = parse(&http.post_json("process/read", &json!({"version": version}))?)?;
            Ok(format!(
                "Process read {version} recorded.\n{}",
                render(&view)
            ))
        }
        Action::Set {
            version,
            commit,
            files,
            summary,
        } => {
            let answer = http.put_json(
                "process",
                &json!({
                    "version": version,
                    "commit": commit,
                    "files": files,
                    "summary": summary,
                }),
            )?;
            let changed = answer["changed"].as_bool().ok_or_else(bad)?;
            let view = parse(&answer)?;
            let line = if changed {
                format!("Process version {version} saved.\n")
            } else {
                format!("Process version {version} is unchanged.\n")
            };
            Ok(format!("{line}{}", render(&view)))
        }
    }
}

/// The notice for one round, or `None` when this agent is not behind. A broker with no process route (HTTP 404) gives `None`.
pub fn round_notice(client: &http::Client) -> Result<Option<String>, CoorError> {
    let value = match client.get_json("process") {
        Ok(value) => value,
        Err(CoorError::Refused { status: 404, .. }) => return Ok(None),
        Err(err) => return Err(err),
    };
    let view = parse(&value)?;
    if !view.behind {
        return Ok(None);
    }
    Ok(Some(notice(&view)))
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
