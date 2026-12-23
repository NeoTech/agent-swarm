//! `coor repo prune` and `coor repo restore` (NeoTech/agent-swarm#530): delete the branches of a fork that their PRs do not need, a dry run by default, with a log that brings them back; GitHub calls in crate::repo_prune_github.

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;

use crate::cursor::create_private_dir;
use crate::digest::Gh;
use crate::error::{one_line, CoorError};
use crate::issue_source::{run_program, ENV_GH};
use crate::merge_audit::format_time;
use crate::message::contains_token;
use crate::repo_prune_args::{check_patterns, parse, RepoArgs, Verb, USAGE};
use crate::repo_prune_github::{read_branch, read_fork, update_ref, Branch, Fork, NO_COMMIT};
use crate::repo_prune_log::{append, check, hold_deletes, newest, Entry, LOG_FILE};
use crate::repo_prune_plan::{decide, Choice, Rules};
use crate::settings::{home_dir, read_config, Overrides, CONFIG_FILE};

/// The table `[repo_prune]` of config.toml.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct PruneFile {
    #[serde(default)]
    protect: Vec<String>,
}

/// The text for the output. A text with a token does not go there.
fn shown(text: &str) -> String {
    if contains_token(text) {
        "<redacted>".into()
    } else {
        one_line(text)
    }
}

/// The output of one run and its failures.
struct Report<'a> {
    out: &'a mut dyn Write,
    failed: usize,
}

impl Report<'_> {
    fn line(&mut self, text: &str) -> Result<(), CoorError> {
        writeln!(self.out, "{text}")
            .and_then(|()| self.out.flush())
            .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))
    }

    fn item(&mut self, verb: &str, name: &str, tip: &str, why: &str) -> Result<(), CoorError> {
        let tip = tip.get(..12).unwrap_or(tip);
        self.line(&format!("{verb:<8} {} {tip} {}", shown(name), shown(why)))
    }
}

/// What a second read of one branch says.
type Recheck = Result<(Fork, Branch, String), String>;

/// Read the branch again and decide again. `Ok(Err(why))`: the branch
/// changed, or the second read shows a reason to keep it.
fn recheck(
    parsed: &RepoArgs,
    planned: &Branch,
    rules: &Rules,
    gh: Gh<'_>,
    now: i64,
) -> Result<Recheck, CoorError> {
    let mut fork = read_branch(&parsed.fork, &planned.name, gh)?;
    let Some(branch) = fork.branches.pop() else {
        return Ok(Err("the branch is gone".into()));
    };
    if branch.tip != planned.tip {
        return Ok(Err("the tip moved after the list".into()));
    }
    let rules = Rules {
        default_branch: fork.default_branch.clone(),
        ..rules.clone()
    };
    Ok(match decide(&branch, &rules, now) {
        Choice::Delete(reason) => Ok((fork, branch, reason)),
        Choice::Keep(why) => Err(why),
    })
}

/// Read the branch again, write the log, then delete. `Ok(Err(why))`: the
/// branch changed and stays.
fn delete(
    parsed: &RepoArgs,
    planned: &Branch,
    rules: &Rules,
    log: &std::path::Path,
    gh: Gh<'_>,
    now: i64,
) -> Result<Result<String, String>, CoorError> {
    // Until the end of this function: the read, the entry and the delete of
    // two runs with one log do not mix.
    let _held = hold_deletes(log)?;
    let (fork, branch, reason) = match recheck(parsed, planned, rules, gh, now)? {
        Ok(found) => found,
        Err(why) => return Ok(Err(why)),
    };
    append(
        log,
        &Entry {
            at: format_time(now),
            repo: parsed.fork.clone(),
            branch: branch.name.clone(),
            tip: branch.tip.clone(),
            reason: reason.clone(),
        },
    )?;
    update_ref(&fork.id, &branch.name, &branch.tip, NO_COMMIT, gh)?;
    Ok(Ok(reason))
}

fn prune(
    parsed: &RepoArgs,
    protect: Vec<String>,
    log: &std::path::Path,
    gh: Gh<'_>,
    now: i64,
    report: &mut Report<'_>,
) -> Result<(), CoorError> {
    let fork = read_fork(&parsed.fork, gh)?;
    let rules = Rules {
        default_branch: fork.default_branch.clone(),
        protect,
        closed_days: parsed.closed_days,
    };
    let mode = if parsed.apply {
        format!("log: {}", log.display())
    } else {
        "dry run: --apply deletes".into()
    };
    report.line(&format!("coor repo prune of {} ({mode})", parsed.fork))?;
    let (mut gone, mut kept) = (0_usize, 0_usize);
    for branch in &fork.branches {
        let (name, tip) = (&branch.name, &branch.tip);
        match decide(branch, &rules, now) {
            Choice::Keep(why) => {
                kept += 1;
                report.item("keep", name, tip, &why)?;
            }
            Choice::Delete(why) if !parsed.apply && !fork.bases_cut => {
                gone += 1;
                report.item("delete", name, tip, &why)?;
            }
            // The list of open PRs was cut: read the branch again, as
            // `--apply` does, so that the dry run tells the same.
            Choice::Delete(_) if !parsed.apply => match recheck(parsed, branch, &rules, gh, now) {
                Ok(Ok((_, _, why))) => {
                    gone += 1;
                    report.item("delete", name, tip, &why)?;
                }
                Ok(Err(why)) => {
                    kept += 1;
                    report.item("keep", name, tip, &why)?;
                }
                Err(err) => {
                    report.failed += 1;
                    report.item("failed", name, tip, &err.to_string())?;
                }
            },
            Choice::Delete(_) => match delete(parsed, branch, &rules, log, gh, now) {
                Ok(Ok(why)) => {
                    gone += 1;
                    report.item("deleted", name, tip, &why)?;
                }
                Ok(Err(why)) => {
                    kept += 1;
                    report.item("skipped", name, tip, &why)?;
                }
                // The log must work: without it no branch can come back.
                Err(err @ CoorError::Io(_)) => return Err(err),
                Err(err) => {
                    report.failed += 1;
                    report.item("failed", name, tip, &err.to_string())?;
                }
            },
        }
    }
    let did = if parsed.apply { "deleted" } else { "to delete" };
    report.line(&format!(
        "{gone} {did}, {kept} kept, {} failed",
        report.failed
    ))
}

fn restore(
    parsed: &RepoArgs,
    log: &std::path::Path,
    gh: Gh<'_>,
    report: &mut Report<'_>,
) -> Result<(), CoorError> {
    let found = newest(log, &parsed.fork)?;
    if let Some(line) = found.cut_line {
        report.line(&format!(
            "note: line {line} of the log is cut and is not used; if a failed write cut it, its branch was not deleted"
        ))?;
    }
    let mut entries = found.branches;
    if let Some(name) = parsed.branches.iter().find(|b| !entries.contains_key(*b)) {
        // A token pasted as a branch name does not go into the output.
        return Err(CoorError::Usage(format!(
            "the log has no branch '{}' of {}",
            shown(name),
            parsed.fork
        )));
    }
    if !parsed.branches.is_empty() {
        entries.retain(|name, _| parsed.branches.contains(name));
    }
    let mode = if parsed.apply {
        "from the log"
    } else {
        "dry run: --apply restores"
    };
    report.line(&format!("coor repo restore of {} ({mode})", parsed.fork))?;
    let (mut back, mut kept) = (0_usize, 0_usize);
    for (name, entry) in &entries {
        let why = format!("{} on {}", entry.reason, entry.at);
        let fork = match read_branch(&parsed.fork, name, gh) {
            Ok(fork) => fork,
            Err(err) => {
                report.failed += 1;
                report.item("failed", name, &entry.tip, &err.to_string())?;
                continue;
            }
        };
        if let Some(branch) = fork.branches.first() {
            kept += 1;
            report.item("exists", name, &branch.tip, "it stays as it is")?;
        } else if !parsed.apply {
            back += 1;
            report.item("restore", name, &entry.tip, &why)?;
        } else {
            match update_ref(&fork.id, name, NO_COMMIT, &entry.tip, gh) {
                Ok(()) => {
                    back += 1;
                    report.item("restored", name, &entry.tip, &why)?;
                }
                Err(err) => {
                    report.failed += 1;
                    report.item("failed", name, &entry.tip, &err.to_string())?;
                }
            }
        }
    }
    let did = if parsed.apply {
        "restored"
    } else {
        "to restore"
    };
    report.line(&format!(
        "{back} {did}, {kept} exist, {} failed",
        report.failed
    ))
}

/// Run `coor repo` with this GitHub CLI call and this time.
pub fn run_with(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
    gh: Gh<'_>,
    now: i64,
) -> Result<u8, CoorError> {
    let mut report = Report { out, failed: 0 };
    let Some(parsed) = parse(args)? else {
        report.line(USAGE.trim_end())?;
        return Ok(0);
    };
    let flags = Overrides {
        home: parsed.home.clone(),
        ..Overrides::default()
    };
    let home = home_dir(&flags, env)?;
    let log = match &parsed.log {
        Some(path) => PathBuf::from(path),
        None => home.join(LOG_FILE),
    };
    match parsed.verb {
        Verb::Prune => {
            let path = home.join(CONFIG_FILE);
            let table = read_config(&path)?.repo_prune.unwrap_or_default();
            let file: PruneFile = table.try_into().map_err(|err: toml::de::Error| {
                CoorError::Config(format!(
                    "{}: [repo_prune] is not valid: {}",
                    path.display(),
                    err.message()
                ))
            })?;
            check_patterns(&file.protect)?;
            let protect = [parsed.protect.clone(), file.protect].concat();
            // Before the first GitHub call: no branch goes into a log that
            // `restore` cannot read. A dry run tells the same.
            check(&log)?;
            if parsed.apply && parsed.log.is_none() {
                create_private_dir(&home)?;
            }
            prune(&parsed, protect, &log, gh, now, &mut report)?;
        }
        Verb::Restore => restore(&parsed, &log, gh, &mut report)?,
    }
    Ok(u8::from(report.failed > 0))
}

/// Run `coor repo`.
pub fn run(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
) -> Result<u8, CoorError> {
    let program = env(ENV_GH)
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| "gh".into());
    let gh = move |args: &[String]| run_program(&program, args, Duration::from_secs(120));
    run_with(args, env, out, &gh, crate::next::system_now())
}

#[cfg(test)]
#[path = "repo_prune_tests.rs"]
pub(crate) mod tests;
