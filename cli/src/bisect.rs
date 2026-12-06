//! `coor queue merge bisect`: find the first red merge commit of a red post-merge run that covers several merges, and report it (issue #353, report only); binary search over the first-parent line, GitHub REST API docs (compare, workflow runs, workflow_dispatch).

use std::time::Duration;

use serde_json::Value;

use crate::args::{no_value, settings_option, unknown, Word, Words};
use crate::channel::Channel;
use crate::error::CoorError;
use crate::settings::Overrides;

pub const USAGE: &str = "\
Usage: coor queue merge bisect --workflow <file> [--post-merge <file>] [--repo <owner/repo>]
         [--base <branch>] [--good <SHA>] [--bad <SHA>] [--poll-secs <N>] [--timeout-min <N>] [settings]

When the channel rule bisect_red_main is on and the post-merge result of the
base is red, run the gate on the merge commits between the last green commit
and the red commit, by bisect. Report the first red merge commit: a comment on
its PR, a directed message to the agent of its PR and a line to all. Revert
nothing. With the rule off, do nothing. When the gate is green on each commit,
the red head too, blame no PR: tell only all that the gate does not reproduce
the red result.

  --workflow <file>       the gate workflow (workflow_dispatch with an input
                          `ref`, the commit to test, and a run-name that holds it)
  --post-merge <file>     the post-merge workflow (default: --workflow)
  --repo <owner/repo>     the GitHub repository (default: the channel name)
  --base <branch>         the base branch (default: main)
  --good <SHA>            the last green commit (default: the head of the newest
                          successful push run of the post-merge workflow)
  --bad <SHA>             the red commit (default: the stored red result)
  --poll-secs <N>         the wait between two reads of a gate run, 5-600 (default 30)
  --timeout-min <N>       the longest wait for one gate run, 1-720 (default 120)

The GitHub calls use the GitHub CLI (`gh`, or the program in COOR_GH) with its
own login. Each step can be done again: a gate run of a commit is used again,
the PR comment and the messages are sent one time.
";

/// The most commits (merges and the commits of their branches) that one bisect reads: the size of one compare page.
pub const MAX_LINE: usize = 250;

/// The parsed options.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BisectArgs {
    pub overrides: Overrides,
    pub repo: Option<Channel>,
    pub base: String,
    pub workflow: String,
    pub post_merge: Option<String>,
    pub good: Option<String>,
    pub bad: Option<String>,
    pub poll: Duration,
    pub timeout: Duration,
    pub help: bool,
}

/// True for a full lowercase Git commit SHA.
pub fn is_sha(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// True for a workflow file name (`gate.yml`) or a workflow id.
pub fn is_workflow(text: &str) -> bool {
    let named = text.ends_with(".yml") || text.ends_with(".yaml");
    let id = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    (named || id)
        && text.len() <= 100
        && !text.starts_with(['-', '.'])
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

fn number(name: &str, value: &str, range: std::ops::RangeInclusive<u64>) -> Result<u64, CoorError> {
    value
        .parse::<u64>()
        .ok()
        .filter(|n| range.contains(n))
        .ok_or_else(|| {
            CoorError::Usage(format!(
                "--{name} needs a number from {} to {}",
                range.start(),
                range.end()
            ))
        })
}

/// Parse the words after `coor queue merge bisect`.
pub fn parse(args: &[String]) -> Result<BisectArgs, CoorError> {
    let mut parsed = BisectArgs {
        base: "main".into(),
        poll: Duration::from_secs(30),
        timeout: Duration::from_secs(120 * 60),
        ..BisectArgs::default()
    };
    let mut seen = Vec::new();
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        let (name, inline) = match word {
            Word::Plain(_) => {
                return Err(CoorError::Usage("queue merge bisect takes no word".into()))
            }
            Word::Option(name, inline) => (name, inline),
        };
        let ours = [
            "repo",
            "base",
            "workflow",
            "post-merge",
            "good",
            "bad",
            "poll-secs",
            "timeout-min",
        ];
        if ours.contains(&name.as_str()) {
            if seen.contains(&name) {
                return Err(CoorError::Usage(format!("repeated option --{name}")));
            }
            seen.push(name.clone());
        }
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                parsed.help = true;
            }
            "repo" => parsed.repo = Some(Channel::option(&name, &words.value(&name, inline)?)?),
            "base" => {
                let base = words.value(&name, inline)?;
                if !crate::merge_audit::is_branch(&base) {
                    return Err(CoorError::Usage("--base needs a branch name".into()));
                }
                parsed.base = base;
            }
            "workflow" | "post-merge" => {
                let file = words.value(&name, inline)?;
                if !is_workflow(&file) {
                    return Err(CoorError::Usage(format!(
                        "--{name} needs a workflow file name (<name>.yml) or a workflow id"
                    )));
                }
                if name == "workflow" {
                    parsed.workflow = file;
                } else {
                    parsed.post_merge = Some(file);
                }
            }
            "good" | "bad" => {
                let sha = words.value(&name, inline)?;
                if !is_sha(&sha) {
                    return Err(CoorError::Usage(format!(
                        "--{name} needs a full lowercase Git commit SHA"
                    )));
                }
                if name == "good" {
                    parsed.good = Some(sha);
                } else {
                    parsed.bad = Some(sha);
                }
            }
            "poll-secs" => {
                let secs = number(&name, &words.value(&name, inline)?, 5..=600)?;
                parsed.poll = Duration::from_secs(secs);
            }
            "timeout-min" => {
                let min = number(&name, &words.value(&name, inline)?, 1..=720)?;
                parsed.timeout = Duration::from_secs(min * 60);
            }
            _ => {
                if !settings_option(&mut parsed.overrides, &mut words, &name, inline)? {
                    return Err(unknown("queue merge bisect", &name));
                }
            }
        }
    }
    if !parsed.help && parsed.workflow.is_empty() {
        return Err(CoorError::Usage(
            "queue merge bisect needs --workflow".into(),
        ));
    }
    Ok(parsed)
}

/// One commit of a compare answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub parents: Vec<String>,
}

/// The state of the newest gate run of one commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    Pending,
    Green,
    Red,
    /// A completed run that is not green or red (cancelled, timed out, skipped): its conclusion.
    Other(String),
}

/// The newest gate run of one commit. A newer run has a higher id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateRun {
    pub id: u64,
    pub state: RunState,
    pub url: String,
}

/// The merged PR of a merge commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedPr {
    pub number: u64,
    pub body: String,
}

/// What a bisect reads and writes on GitHub. The real one is the GitHub CLI (`bisect_github.rs`).
pub trait GitHub {
    /// The head of the newest successful push run of the post-merge workflow on the base.
    fn last_green(&self) -> Result<Option<String>, CoorError>;
    /// True when the post-merge workflow has a failed run at this commit.
    fn red_at(&self, sha: &str) -> Result<bool, CoorError>;
    /// The commits of `good...bad`. Refuses when `bad` is not ahead of `good` or the range is too large.
    fn commits(&self, good: &str, bad: &str) -> Result<Vec<Commit>, CoorError>;
    /// The newest gate run of this commit, if any.
    fn gate(&self, sha: &str) -> Result<Option<GateRun>, CoorError>;
    /// Start the gate on this commit (workflow_dispatch).
    fn dispatch(&self, sha: &str) -> Result<(), CoorError>;
    fn pr_of(&self, sha: &str) -> Result<Option<MergedPr>, CoorError>;
    fn has_comment(&self, pr: u64, marker: &str) -> Result<bool, CoorError>;
    fn comment(&self, pr: u64, body: &str) -> Result<(), CoorError>;
}

/// What a bisect reads and writes on the broker.
pub trait Broker {
    /// The answer of `queue merge list`.
    fn list(&self) -> Result<Value, CoorError>;
    /// Send one message with this retry key.
    fn post(&self, to: &str, body: &str, nonce: &str) -> Result<(), CoorError>;
}

/// The first-parent line from `good` (not included) to `bad` (included), oldest first.
pub fn first_parent(commits: &[Commit], good: &str, bad: &str) -> Result<Vec<String>, CoorError> {
    let mut line = Vec::new();
    let mut at = bad.to_string();
    while at != good {
        if line.len() >= MAX_LINE {
            return Err(CoorError::Protocol(format!(
                "the range has more than {MAX_LINE} commits on the first-parent line"
            )));
        }
        let commit = commits.iter().find(|c| c.sha == at).ok_or_else(|| {
            CoorError::Protocol(format!(
                "the good commit {good} is not on the first-parent line of {bad}"
            ))
        })?;
        line.push(at);
        at = commit.parents.first().cloned().ok_or_else(|| {
            CoorError::Protocol(format!("the commit {} has no parent", commit.sha))
        })?;
    }
    line.reverse();
    Ok(line)
}

/// Wait for a green or red gate run of `sha`. A run that exists is used again; else, or after a run that is not
/// green or red, the gate is started one time. Each read after the first waits `poll` (by `sleep`).
pub fn gate_result(
    gh: &dyn GitHub,
    sha: &str,
    polls: u64,
    poll: Duration,
    sleep: &dyn Fn(Duration),
) -> Result<GateRun, CoorError> {
    let (mut dispatched, mut floor) = (false, 0);
    for attempt in 0..=polls {
        if attempt > 0 {
            sleep(poll);
        }
        let run = gh.gate(sha)?.filter(|run| run.id > floor);
        match &run {
            Some(run) if matches!(run.state, RunState::Green | RunState::Red) => {
                return Ok(run.clone())
            }
            Some(GateRun {
                state: RunState::Pending,
                ..
            }) => {}
            Some(GateRun {
                state: RunState::Other(conclusion),
                url,
                ..
            }) if dispatched => {
                return Err(CoorError::Protocol(format!(
                    "the gate run of {sha} ended {conclusion}, not green or red: {url}"
                )))
            }
            Some(_) | None if !dispatched => {
                floor = run.as_ref().map_or(0, |run| run.id);
                gh.dispatch(sha)?;
                dispatched = true;
            }
            _ => {}
        }
    }
    Err(CoorError::Transport(format!(
        "no green or red gate run of {sha} in the time limit"
    )))
}

/// The agent id of the `Agent: <id> · <human>` line of a PR body, when it is a valid agent id.
pub fn agent_of(body: &str) -> Option<String> {
    body.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("Agent:")?;
        let id = rest.split(['·', ' ', '\t']).find(|word| !word.is_empty())?;
        crate::message::is_agent_id(id).then(|| id.to_string())
    })
}

/// The result of one search: each gate run in test order, the first red merge and its green first parent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub tested: Vec<(String, GateRun)>,
    pub red: String,
    pub green: String,
}

/// Binary search over `line` (oldest first, the post-merge run of the last commit was red). `good` is known green.
/// When no middle commit is red, the gate runs on the last commit too. A green run there means that the gate does
/// not reproduce the red result: `red` then has a green run in `tested`, and no merge is to blame.
pub fn search(
    gh: &dyn GitHub,
    good: &str,
    line: &[String],
    polls: u64,
    poll: Duration,
    sleep: &dyn Fn(Duration),
) -> Result<Found, CoorError> {
    let at = |i: usize| if i == 0 { good } else { line[i - 1].as_str() };
    let (mut low, mut high) = (0, line.len());
    let mut tested = Vec::new();
    while high - low > 1 {
        let mid = low + (high - low) / 2;
        let run = gate_result(gh, at(mid), polls, poll, sleep)?;
        if run.state == RunState::Green {
            low = mid;
        } else {
            high = mid;
        }
        tested.push((at(mid).to_string(), run));
    }
    if high == line.len() {
        let run = gate_result(gh, at(high), polls, poll, sleep)?;
        tested.push((at(high).to_string(), run));
    }
    Ok(Found {
        tested,
        red: at(high).to_string(),
        green: at(low).to_string(),
    })
}

pub use crate::bisect_github::run;
pub use crate::bisect_report::{bisect, report_text};

#[cfg(test)]
#[path = "bisect_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "bisect_parse_tests.rs"]
mod parse_tests;
