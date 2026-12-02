//! `coor bridge github` (NeoTech/agent-swarm#202): mirror the live claims and open pull requests of GitHub-only contributors into read-only `github:<login>` leases. GitHub is read through the GitHub CLI as a child process (`gh issue list`, `gh pr list`, `gh api graphql`; GitHub CLI manual), the broker through docs/protocol.md sections 7 and 24.

use std::collections::BTreeSet;
use std::io::Write;
use std::time::Duration;

use serde_json::Value;

use crate::args::{no_value, settings_option, unknown, Word, Words};
use crate::bridge_plan::{self, Action};
use crate::bridge_rules::is_bridge_login;
use crate::claim::OpenPr;
use crate::claim_signs;
use crate::error::{one_line, CoorError};
use crate::http::Client;
use crate::issue_source::{gh_args, run_program, ENV_GH, GH_LIMIT};
use crate::pick_issue::parse_issues;
use crate::pick_rules::{ClaimRules, PickRules};
use crate::settings::Overrides;
use crate::{claim, credentials, next, settings};

pub const USAGE: &str = "\
Usage: coor bridge github [--repo <owner/repo>] [--once] [--dry-run]
                          [--interval <seconds>] [--skip-login <login>]... [settings]

Mirror the work of GitHub-only contributors into the channel. For each live
claim comment (`claimed:` or `/claim`) of a person who cannot set labels, the
bridge holds the lease issue:<N> for the agent github:<login>, with the link of
the open pull request of that person for the issue. A coor agent that takes
the issue gets the usual \"held\" answer. The bridge ends the lease when the
claim ends (withdrawn, released, stale after 48 h with no comment, open pull
request or branch commit of the claimant) or when the issue closes.

The token must have the role bridge (coor token issue <agent> --role bridge).
That role can hold github:<login> leases and read the lease list. Nothing else.

  --repo <owner/repo>   the GitHub repository (default: the channel name)
  --once                one pass, then stop (for cron); default: a pass each interval
  --dry-run             print the plan; change no lease
  --interval <seconds>  time between passes, 60 to 600 (default 300). A lease
                        lives 15 minutes after its last pass.
  --skip-login <login>  never mirror this login (a person who also has a coor
                        agent); repeat for more logins

GitHub is read through the GitHub CLI (`gh`, or the program in COOR_GH) with
its own login. The bridge never reads a GitHub token.
";

/// The parsed options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeArgs {
    pub overrides: Overrides,
    pub repo: Option<String>,
    pub once: bool,
    pub dry_run: bool,
    pub interval: u64,
    pub skip: Vec<String>,
    pub help: bool,
}

/// True for `<owner>/<repo>`.
fn is_repo(text: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && p.len() <= 100
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    matches!(text.split_once('/'), Some((owner, repo)) if part(owner) && part(repo))
}

/// Parse the words after `coor bridge`.
pub fn parse(args: &[String]) -> Result<BridgeArgs, CoorError> {
    let mut parsed = BridgeArgs {
        overrides: Overrides::default(),
        repo: None,
        once: false,
        dry_run: false,
        interval: 300,
        skip: Vec::new(),
        help: false,
    };
    let mut words = Words::new(args);
    let mut source = None;
    while let Some(word) = words.next() {
        let (name, inline) = match word {
            Word::Plain(text) if source.is_none() => {
                source = Some(text);
                continue;
            }
            Word::Plain(_) => return Err(CoorError::Usage("bridge takes one source word".into())),
            Word::Option(name, inline) => (name, inline),
        };
        match name.as_str() {
            "help" => parsed.help = true,
            "once" | "dry-run" => {
                no_value(&name, &inline)?;
                *(if name == "once" {
                    &mut parsed.once
                } else {
                    &mut parsed.dry_run
                }) = true;
            }
            "repo" => {
                let repo = words.value(&name, inline)?;
                if !is_repo(&repo) || parsed.repo.is_some() {
                    return Err(CoorError::Usage(
                        "give --repo <owner>/<repo> one time".into(),
                    ));
                }
                parsed.repo = Some(repo);
            }
            "interval" => {
                parsed.interval = words
                    .value(&name, inline)?
                    .parse()
                    .ok()
                    .filter(|secs| (60..=600).contains(secs))
                    .ok_or_else(|| CoorError::Usage("--interval needs 60 to 600 seconds".into()))?;
            }
            "skip-login" => {
                let login = words.value(&name, inline)?.to_lowercase();
                if !is_bridge_login(&login) {
                    return Err(CoorError::Usage("--skip-login needs a GitHub login".into()));
                }
                parsed.skip.push(login);
            }
            _ => {
                if !settings_option(&mut parsed.overrides, &mut words, &name, inline)? {
                    return Err(unknown("bridge", &name));
                }
            }
        }
    }
    match source.as_deref() {
        _ if parsed.help => Ok(parsed),
        Some("github") => Ok(parsed),
        Some(other) => Err(CoorError::Usage(format!(
            "unknown bridge source '{}'; only 'github' exists",
            one_line(other)
        ))),
        None => Err(CoorError::Usage(
            "give the source: coor bridge github".into(),
        )),
    }
}

/// The arguments of the GitHub CLI for the open pull requests, with their numbers.
pub fn pr_args(repo: &str) -> Vec<String> {
    let mut args = claim_signs::pr_args(repo);
    if let Some(fields) = args.last_mut() {
        *fields = format!("number,{fields}");
    }
    args
}

/// The ends of one pass: GitHub (`gh`), the lease list and the bridge route.
pub struct Ends<'a> {
    pub gh: &'a dyn Fn(Vec<String>) -> Result<String, CoorError>,
    pub list: &'a dyn Fn() -> Result<Value, CoorError>,
    pub post: &'a dyn Fn(&Value) -> Result<Value, CoorError>,
}

/// True for an error that stops the run: a bad token (401) or a wrong role
/// (403 `forbidden`, the role check of the gate) does not get better. Each
/// other 403 (for example `not_holder`: the lease changed holder after the
/// list) is a refusal of one step only.
pub fn stops_run(err: &CoorError) -> bool {
    match err {
        CoorError::Refused { status: 401, .. } => true,
        CoorError::Refused {
            status: 403, code, ..
        } => code == "forbidden",
        _ => false,
    }
}

/// One pass: read GitHub and the leases, then release and take. Each step
/// is independent: a broker refusal (4xx) of one step is one "refused" line,
/// and the pass goes on. Only 401, 403 `forbidden`, or an error that is not a
/// refusal, ends the pass. `lines` gets the output lines, also those before an error.
pub fn pass(
    repo: &str,
    rules: &ClaimRules,
    skip: &[String],
    now: i64,
    dry_run: bool,
    ends: &Ends<'_>,
    lines: &mut Vec<String>,
) -> Result<(), CoorError> {
    let issues = parse_issues(&(ends.gh)(gh_args(repo))?)?;
    let pr_text = (ends.gh)(pr_args(repo))?;
    let prs: Vec<OpenPr> = claim::parse_prs(&pr_text)?;
    let mut notes = Vec::new();
    // The signs reuse the pull request list of this pass: one `gh pr list` call.
    let cached = |args: Vec<String>| {
        if args.first().is_some_and(|word| word == "pr") {
            Ok(pr_text.clone())
        } else {
            (ends.gh)(args)
        }
    };
    let cutoff = claim::cutoff(rules, now);
    let mut holds = bridge_plan::holds(rules, &issues, &prs, skip, now, &mut |old| {
        claim_signs::gather_live(old, repo, cutoff, &cached, &mut notes)
    });
    notes.extend(bridge_plan::value_notes(rules, &issues, &holds));
    let complete = issues.len() < GH_LIMIT;
    if !complete {
        notes.push(format!(
            "GitHub gave {GH_LIMIT} issues, the limit: the leases of issues past it stay"
        ));
    }
    let held = bridge_plan::parse_held(&(ends.list)()?)?;
    if prs.len() >= GH_LIMIT {
        bridge_plan::keep_links(&mut holds, &held);
        notes.push(format!(
            "GitHub gave {GH_LIMIT} pull requests, the limit: a lease with no pull request in the list keeps its link"
        ));
    }
    let open: BTreeSet<u64> = issues.iter().map(|issue| issue.number).collect();
    let (mut taken, mut released, mut conflicts) = (0, 0, 0);
    for action in bridge_plan::actions(&holds, &held, &open, complete) {
        let line = bridge_plan::describe(&action);
        if dry_run {
            lines.push(format!("would {line}"));
            continue;
        }
        match ((ends.post)(&bridge_plan::request(&action)), &action) {
            (Ok(_), Action::Take(_)) => taken += 1,
            (Ok(_), Action::Release { .. }) => released += 1,
            (Err(err), _) if stops_run(&err) => return Err(err),
            // A refusal of one step (a coor agent holds the issue, a value the
            // broker does not take, the lease limit) is reported; the next steps run.
            (
                Err(CoorError::Refused {
                    status,
                    code,
                    message,
                }),
                _,
            ) if (400..500).contains(&status) => {
                if code != "not_found" {
                    conflicts += 1;
                }
                lines.push(format!("{line}: refused ({code}: {})", one_line(&message)));
                continue;
            }
            (Err(err), _) => return Err(err),
        }
        lines.push(line);
    }
    lines.extend(notes.into_iter().map(|note| format!("note: {note}")));
    lines.push(format!(
        "bridge github {repo}: {} live claims, {taken} held, {released} released, {conflicts} refused{}",
        holds.len(),
        if dry_run { " (dry run: no change)" } else { "" }
    ));
    Ok(())
}

/// Run `coor bridge`. A pass that fails is one line on `diag`; the next pass tries again.
pub fn run(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    let io = |err: std::io::Error| CoorError::Io(format!("cannot write the output: {err}"));
    let parsed = parse(args)?;
    if parsed.help {
        return write!(out, "{USAGE}\n{}", crate::args::SETTINGS_USAGE).map_err(io);
    }
    let settings = settings::load(&parsed.overrides, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel)?;
    let repo = parsed
        .repo
        .clone()
        .unwrap_or_else(|| settings.channel.as_str().to_string());
    let rules = PickRules::builtin()?.claims;
    let program = env(ENV_GH)
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| "gh".into());
    let client = Client::new(&settings.endpoint, &settings.channel, &token);
    let gh = |args: Vec<String>| run_program(&program, &args, Duration::from_secs(120));
    let list = || client.get_json("leases");
    let post = |body: &Value| client.post_json("bridge/leases", body);
    let ends = Ends {
        gh: &gh,
        list: &list,
        post: &post,
    };
    loop {
        let mut lines = Vec::new();
        let result = pass(
            &repo,
            &rules,
            &parsed.skip,
            next::system_now(),
            parsed.dry_run,
            &ends,
            &mut lines,
        );
        // The steps that ran before an error are in the output too.
        for line in lines {
            writeln!(out, "{}", token.scrub(&line)).map_err(io)?;
        }
        out.flush().map_err(io)?;
        match result {
            Ok(()) => {}
            // A bad token (401) or a wrong role (403 `forbidden`) does not get better: stop.
            Err(err) if parsed.once || stops_run(&err) => return Err(err),
            Err(err) => writeln!(
                diag,
                "coor bridge: {} (the next pass tries again)",
                token.scrub(&err.to_string())
            )
            .map_err(io)?,
        }
        if parsed.once || parsed.dry_run {
            return Ok(());
        }
        std::thread::sleep(Duration::from_secs(parsed.interval));
    }
}

#[cfg(test)]
#[path = "bridge_tests.rs"]
mod tests;
