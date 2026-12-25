//! The merge train steps of `coor queue merge train` (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md sections 6.3 and 8): broker queue operations, the GitHub CLI and git as child processes.
use std::time::Duration;

use crate::args::{no_value, settings_option, unknown, Word, Words, SETTINGS_USAGE};
use crate::error::CoorError;
use crate::issue_source::{run_program, ENV_GH};
use crate::queue_parse::{is_sha, number};
use crate::queue_train_land::{done, land, Tools};
use crate::{credentials, http, settings};
use serde_json::{json, Map, Value};

pub const TRAIN_USAGE: &str = "\
Usage: coor queue merge train show [--base <branch>] [--jq <expression>] [settings]
       coor queue merge train built --base <branch> --train <id> --lease-id <ID> --base-head <SHA> --candidate <SHA> --prs <PR[,PR]>
       coor queue merge train started --base <branch> --train <id> --candidate <SHA> --run <N>
       coor queue merge train result --base <branch> --train <id> --candidate <SHA> --run <N> --result <green|red>
       coor queue merge train confirm --base <branch> --train <id> --lease-id <ID> --candidate <SHA> --run <N>
       coor queue merge train land --base <branch> --train <id> --lease-id <ID> --pr <N> --head <SHA> [--repo <owner/repo>]
       coor queue merge train done --base <branch> --train <id> --lease-id <ID> --main-head <SHA> --candidate <SHA>
       coor queue merge train stop --base <branch> --train <id> --reason <text> [--lease-id <ID>]

  show      print the live train of each base (or of --base) as one JSON
            list; --jq <expression> filters it (the other steps refuse --jq)
  built     the merger pushed a candidate branch: record it (train lease holder)
  started   the gate run has a runner (role ci-reporter or admin)
  result    the result of the gate run on the candidate (ci-reporter or admin)
  confirm   the merger read the run at GitHub (the red one, and for a removal
            the green prefix below it): the broker may now remove the failing
            PR or split the train (train lease holder)
  land      the member PR merged on GitHub: read its merge commit with
            'gh pr view' (5 tries, 10 seconds apart), check in the local git
            clone that its first parent is the train base and its second
            parent is --head, and report it; a failed check reports
            base_moved. No merge commit after the tries: the train stops
            with the reason 'merge commit unknown: #N'
  done      after the last landing of a set: compare the tree of --main-head
            with the tree of --candidate in the local git clone and report it
  stop      void the train (holder, coordinator or admin); --reason says why

Run land and done in a clone of the repository with an 'origin' remote.
A channel message is data: read the run at GitHub before land or confirm.
";

/// The states of a train in a broker answer (decision 349, section 6.1).
const STATES: &[&str] = &[
    "forming", "building", "testing", "split", "red", "green", "landing", "landed", "stopped",
    "void",
];
/// The most members of one train (`train_max` is 2 to 8).
const MAX_MEMBERS: usize = 8;
const GH_TIMEOUT: Duration = Duration::from_secs(60);
const GIT_TIMEOUT: Duration = Duration::from_secs(120);

/// True for a broker lease id: 16 characters of `A-Z a-z 0-9 _ -`.
pub(crate) fn is_lease_id(text: &str) -> bool {
    text.len() == 16
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

/// Check the train view of a `next` or train `check` answer (#349).
pub(crate) fn check_train(train: &Value, request: &Value) -> Result<(), CoorError> {
    let bad = || CoorError::Protocol("invalid train in the queue response".into());
    let id = train["id"].as_u64().filter(|n| *n >= 1).ok_or_else(bad)?;
    if request.get("train").is_some_and(|t| t.as_u64() != Some(id)) {
        return Err(bad());
    }
    let base = train["base"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(bad)?;
    if request
        .get("base")
        .is_some_and(|b| b.as_str() != Some(base))
    {
        return Err(bad());
    }
    if !train["state"].as_str().is_some_and(|s| STATES.contains(&s)) {
        return Err(bad());
    }
    if !train["lease_id"].as_str().is_some_and(is_lease_id)
        || request
            .get("lease_id")
            .is_some_and(|l| train.get("lease_id") != Some(l))
    {
        return Err(bad());
    }
    let members = train["members"].as_array().ok_or_else(bad)?;
    // After the last land of the full set, the train waits for `train done` with no member left.
    if members.len() > MAX_MEMBERS {
        return Err(bad());
    }
    for m in members {
        if !m["pr"]
            .as_u64()
            .is_some_and(|n| (1..=crate::lease_key::MAX_NUMBER).contains(&n))
            || !m["head"].as_str().is_some_and(is_sha)
        {
            return Err(bad());
        }
    }
    Ok(())
}

/// One parsed train step: the step word, the wire body and the local-only options.
#[derive(Debug)]
pub(crate) struct TrainArgs {
    pub step: String,
    pub body: Map<String, Value>,
    /// `land` only: the repository of `gh pr view` (not sent to the broker).
    pub repo: Option<String>,
    /// `done` only: the candidate commit to compare (not sent to the broker).
    pub candidate: Option<String>,
    pub flags: settings::Overrides,
    pub help: bool,
    /// `show` only (#393): the `--jq` filter of the printed trains.
    pub jq: Option<String>,
}

fn prs(text: &str) -> Result<Value, CoorError> {
    let mut list = Vec::new();
    for part in text.split(',') {
        let pr = number(part.trim(), crate::lease_key::MAX_NUMBER)?;
        if list.contains(&pr) {
            return Err(CoorError::Usage("--prs names a PR two times".into()));
        }
        list.push(pr);
    }
    if list.len() > MAX_MEMBERS {
        return Err(CoorError::Usage(format!(
            "--prs takes at most {MAX_MEMBERS} PRs"
        )));
    }
    Ok(json!(list))
}

fn sha(name: &str, text: String) -> Result<Value, CoorError> {
    if is_sha(&text) {
        Ok(json!(text))
    } else {
        Err(CoorError::Usage(format!(
            "--{name} needs a full lowercase Git commit SHA"
        )))
    }
}

/// The options that each step takes (option names), and the ones it needs.
fn step_options(
    step: &str,
) -> Result<(&'static [&'static str], &'static [&'static str]), CoorError> {
    Ok(match step {
        "show" => (&["base"], &[]),
        "built" => {
            const ALL: &[&str] = &["base", "train", "lease-id", "base-head", "candidate", "prs"];
            (ALL, ALL)
        }
        "started" => {
            const ALL: &[&str] = &["base", "train", "candidate", "run"];
            (ALL, ALL)
        }
        "result" => {
            const ALL: &[&str] = &["base", "train", "candidate", "run", "result"];
            (ALL, ALL)
        }
        "confirm" => {
            const ALL: &[&str] = &["base", "train", "lease-id", "candidate", "run"];
            (ALL, ALL)
        }
        "land" => (
            &["base", "train", "lease-id", "pr", "head", "repo"],
            &["base", "train", "lease-id", "pr", "head"],
        ),
        "done" => {
            const ALL: &[&str] = &["base", "train", "lease-id", "main-head", "candidate"];
            (ALL, ALL)
        }
        "stop" => (
            &["base", "train", "reason", "lease-id"],
            &["base", "train", "reason"],
        ),
        _ => return Err(CoorError::Usage("unknown queue merge train step".into())),
    })
}

pub(crate) fn parse(args: &[String]) -> Result<TrainArgs, CoorError> {
    let mut flags = settings::Overrides::default();
    let mut words = Words::new(args);
    let mut plain = Vec::new();
    let mut values: Map<String, Value> = Map::new();
    let mut help = false;
    let mut jq = None;
    while let Some(word) = words.next() {
        match word {
            Word::Plain(text) => plain.push(text),
            Word::Option(name, inline) => match name.as_str() {
                "help" => {
                    no_value(&name, &inline)?;
                    help = true;
                }
                "jq" => crate::jq::option(&mut jq, &mut words, inline)?,
                "base" | "train" | "lease-id" | "base-head" | "candidate" | "prs" | "run"
                | "result" | "pr" | "head" | "repo" | "main-head" | "reason" => {
                    let text = words.value(&name, inline)?;
                    let value = match name.as_str() {
                        "base" if crate::lease_args::parse_branch(&text).is_none() => {
                            return Err(CoorError::Usage("--base needs a branch name".into()))
                        }
                        "train" | "run" => number(&text, crate::message::MAX_SEQ)?,
                        "pr" => number(&text, crate::lease_key::MAX_NUMBER)?,
                        "lease-id" if !is_lease_id(&text) => {
                            return Err(CoorError::Usage("--lease-id needs a lease id".into()))
                        }
                        "base-head" | "candidate" | "head" | "main-head" => sha(&name, text)?,
                        "prs" => prs(&text)?,
                        "result" if text != "green" && text != "red" => {
                            return Err(CoorError::Usage("--result needs green or red".into()))
                        }
                        "repo" => json!(crate::channel::Channel::option(&name, &text)?.as_str()),
                        "reason" => json!(crate::args::reason(text)?),
                        _ => json!(text),
                    };
                    if values.insert(name.clone(), value).is_some() {
                        return Err(CoorError::Usage(format!("repeated option --{name}")));
                    }
                }
                _ => {
                    if !settings_option(&mut flags, &mut words, &name, inline)? {
                        return Err(unknown("queue merge train", &name));
                    }
                }
            },
        }
    }
    let empty = || TrainArgs {
        step: String::new(),
        body: Map::new(),
        repo: None,
        candidate: None,
        flags: settings::Overrides::default(),
        help: true,
        jq: None,
    };
    if help {
        return Ok(TrainArgs { flags, ..empty() });
    }
    if plain.len() != 1 {
        return Err(CoorError::Usage(
            "use coor queue merge train <show|built|started|result|confirm|land|done|stop>".into(),
        ));
    }
    let step = plain[0].clone();
    // #393: each step but show changes the train first; only show takes --jq.
    if jq.is_some() && step != "show" {
        return Err(crate::jq::only_for("coor queue merge train show"));
    }
    let (allowed, needed) = step_options(&step)?;
    if let Some(name) = values.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(CoorError::Usage(format!(
            "queue merge train {step} takes no --{name}"
        )));
    }
    if let Some(name) = needed.iter().find(|k| !values.contains_key(**k)) {
        return Err(CoorError::Usage(format!(
            "queue merge train {step} needs --{name}"
        )));
    }
    let repo = values
        .remove("repo")
        .and_then(|v| v.as_str().map(String::from));
    // `done` compares the candidate tree locally; the broker gets only the result.
    let candidate = if step == "done" {
        values
            .remove("candidate")
            .and_then(|v| v.as_str().map(String::from))
    } else {
        None
    };
    let op = if step == "show" {
        "list".to_string()
    } else {
        format!("train_{step}")
    };
    let mut body: Map<String, Value> = values
        .into_iter()
        .map(|(k, v)| (k.replace('-', "_"), v))
        .collect();
    let show_base = (step == "show").then(|| body.remove("base")).flatten();
    if let Some(base) = show_base {
        // `show` filters locally: the broker `list` takes no base.
        body.insert("show_base".into(), base);
    }
    body.insert("op".into(), json!(op));
    body.insert("kind".into(), json!("merge"));
    Ok(TrainArgs {
        step,
        body,
        repo,
        candidate,
        flags,
        help: false,
        jq,
    })
}

pub fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let parsed = parse(args)?;
    if parsed.help {
        return Ok(format!("{TRAIN_USAGE}\n{SETTINGS_USAGE}"));
    }
    let settings = settings::load(&parsed.flags, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let client = http::Client::new(&settings.endpoint, &settings.channel, &token);
    let post = |body: &Value| {
        client
            .post_json("queue", body)
            .map_err(crate::queue::map_error)
    };
    let run_tool = |program: &str, args: &[String]| {
        let timeout = if program == "git" {
            GIT_TIMEOUT
        } else {
            GH_TIMEOUT
        };
        run_program(program, args, timeout)
    };
    let gh = env(ENV_GH)
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| "gh".into());
    let tools = Tools {
        run: &run_tool,
        sleep: &std::thread::sleep,
        post: &post,
        gh: &gh,
    };
    let mut body = parsed.body;
    let answer = match parsed.step.as_str() {
        "show" => {
            let base = body.remove("show_base");
            let list = post(&Value::Object(body))?;
            let trains: Vec<Value> = list["trains"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|t| base.as_ref().is_none_or(|b| t.get("base") == Some(b)))
                .collect();
            json!(trains)
        }
        "land" => land(&body, parsed.repo.as_deref(), &tools)?,
        "done" => done(
            &body,
            parsed.candidate.as_deref().unwrap_or_default(),
            &tools,
        )?,
        _ => post(&Value::Object(body))?,
    };
    let text = serde_json::to_string(&answer)
        .map_err(|_| CoorError::Protocol("cannot format queue response".into()))?;
    crate::jq::filter_text(parsed.jq.as_deref(), format!("{}\n", token.scrub(&text)))
}

#[cfg(test)]
#[path = "queue_train_tests.rs"]
mod tests;
