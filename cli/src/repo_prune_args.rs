//! The command line of `coor repo prune` and `coor repo restore` (NeoTech/agent-swarm#530): the options and the usage text.

use crate::args::{no_value, unknown, Word, Words};
use crate::channel::Channel;
use crate::error::CoorError;

pub const USAGE: &str = "\
Usage: coor repo prune --fork <owner/repo> [--apply] [--closed-days <n>]
                       [--protect <pattern>]... [--log <file>] [--home <folder>]
       coor repo restore --fork <owner/repo> [--apply] [--branch <name>]...
                       [--log <file>] [--home <folder>]

prune lists the branches of a fork that it can delete, and why. It deletes
them only with --apply. A branch can go when its tip is exactly the head of a
merged PR from that branch. These branches always stay: the default branch, a
protected branch, a branch in an active ruleset, the head of an open PR in any
repository, and the base of an open PR in the fork.

  --fork <owner/repo>  the fork. A repository that is not a fork is refused
  --apply              do it. Each branch is read again first, and GitHub
                       deletes it only when its tip did not change
  --closed-days <n>    also delete a branch when its last closed PR closed
                       without a merge more than n days ago, at the same tip
  --protect <pattern>  keep the branches with this name; * is any text.
                       config.toml can hold more: [repo_prune]
                       protect = [\"release/*\"]
  --log <file>         the log of the deleted branches (default:
                       repo-prune.jsonl in the settings folder)
  --home <folder>      the settings folder (default: COOR_HOME, then ~/.coor)

restore lists the branches of the log that do not exist now, and makes them
again at the logged commit with --apply. --branch selects one branch.

The calls go through the GitHub CLI (`gh`, or the program in COOR_GH) with its
own login. Exit codes: 0 done, 1 one or more branches failed, 2 usage.
";

/// The two verbs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Prune,
    Restore,
}

/// The parsed options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoArgs {
    pub verb: Verb,
    pub fork: String,
    pub apply: bool,
    pub closed_days: Option<u32>,
    pub protect: Vec<String>,
    pub branches: Vec<String>,
    pub log: Option<String>,
    pub home: Option<String>,
}

/// Parse the words after `coor repo`. `None` means: print the help.
pub fn parse(args: &[String]) -> Result<Option<RepoArgs>, CoorError> {
    let mut verb = None;
    let mut fork = None;
    let (mut apply, mut closed_days) = (false, None);
    let (mut protect, mut branches) = (Vec::new(), Vec::new());
    let (mut log, mut home) = (None, None);
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        let (name, inline) = match word {
            Word::Plain(text) => {
                verb = match (verb, text.as_str()) {
                    (None, "prune") => Some(Verb::Prune),
                    (None, "restore") => Some(Verb::Restore),
                    _ => return Err(CoorError::Usage(USAGE.into())),
                };
                continue;
            }
            Word::Option(name, inline) => (name, inline),
        };
        match name.as_str() {
            "help" => return Ok(None),
            "apply" => {
                no_value(&name, &inline)?;
                apply = true;
            }
            "fork" if fork.is_none() => {
                let value = words.value(&name, inline)?;
                fork = Some(Channel::option(&name, &value)?.as_str().to_string());
            }
            "closed-days" => {
                let days = words.value(&name, inline)?.parse::<u32>();
                closed_days = Some(days.map_err(|_| {
                    CoorError::Usage("--closed-days needs a whole number of days".into())
                })?);
            }
            "protect" => protect.push(words.value(&name, inline)?),
            "branch" => branches.push(words.value(&name, inline)?),
            "log" => log = Some(words.value(&name, inline)?),
            "home" => home = Some(words.value(&name, inline)?),
            "fork" => return Err(CoorError::Usage("give one --fork".into())),
            _ => return Err(unknown("repo", &name)),
        }
    }
    let Some(verb) = verb else {
        return if args.is_empty() {
            Ok(None)
        } else {
            Err(CoorError::Usage(
                "coor repo needs 'prune' or 'restore'; run 'coor repo --help'".into(),
            ))
        };
    };
    if verb == Verb::Prune && !branches.is_empty() {
        return Err(CoorError::Usage("--branch is only for restore".into()));
    }
    if verb == Verb::Restore && (closed_days.is_some() || !protect.is_empty()) {
        return Err(CoorError::Usage(
            "--closed-days and --protect are only for prune".into(),
        ));
    }
    check_patterns(&protect)?;
    Ok(Some(RepoArgs {
        verb,
        fork: fork
            .ok_or_else(|| CoorError::Usage("coor repo needs --fork <owner>/<repo>".into()))?,
        apply,
        closed_days,
        protect,
        branches,
        log,
        home,
    }))
}

/// An empty pattern protects nothing: it is an error, not a silent gap.
pub(crate) fn check_patterns(patterns: &[String]) -> Result<(), CoorError> {
    if patterns.iter().any(|p| p.trim().is_empty()) {
        return Err(CoorError::Usage("a protect pattern is empty".into()));
    }
    Ok(())
}
