//! `coor digest` (NeoTech/agent-swarm#351): a read-only list of the open PRs that wait for the maintainer's word; GitHub data from the GitHub CLI manual (`gh pr list --json`, `gh pr diff`, `gh api`), wait rules from crate::digest_rules.

use std::time::Duration;

use crate::args::{no_value, unknown, Word, Words};
use crate::channel::Channel;
use crate::digest_github::collect;
use crate::digest_mine;
use crate::digest_render::{self, POST_MARKER};
use crate::digest_rules::{self, DigestRules, RulesSource, REPO_RULES_PATH};
use crate::error::{one_line, CoorError};
use crate::issue_source::{run_program, ENV_GH};
use crate::settings::{home_dir, Overrides};

pub const USAGE: &str = "\
Usage: coor digest [--repo <owner/repo>] [--rules <file>] [--post <issue>]
       coor digest --mine [--author <login>] [--repo <owner/repo>] [--home <folder>]
       coor digest --riders [--author <login>] [--repo <owner/repo>] [--rules <file>]

List each open PR that waits for the maintainer's word, REVIEWED PRs first,
then by priority and age. For each PR: the reasons that it waits, the full
head, the counted reviews at that head, the merge and CI state, his word for
the head when it is not a merge decision, a REVIEWED mark, and the
Maintainer: line, prefilled with the PR and the head. REVIEWED means: the
counted reviews at the head, no open change request or finding, MERGEABLE,
no block label, no failed or pending check. It does not read the author's
quick gate, the label events or the review level rows, and it is not a
merge check. The command changes no label and approves nothing.

  --repo <owner/repo>  the GitHub repository (default: NeoTech/Camcraft)
  --rules <file>       the wait rules (default: .coor/digest.toml of the
                       repository, else the built-in Camcraft profile)
  --post <issue>       also write the digest as one comment on this issue;
                       a repeat run edits the same comment

--mine lists what changed on the open PRs of one author since the last run
(the first run: the last 24 hours), one line for each change, newest first:
reviews, comments, labels, commits, a conflict with the base branch, the
checks that completed, merged and closed PRs. It writes nothing on GitHub.
The time of the run is stored in the settings folder (digest-mine.json).

  --mine               the PRs of the login of the GitHub CLI
  --author <login>     the PRs of this login (implies --mine)
  --home <folder>      the settings folder of the agent (default: COOR_HOME,
                       then ~/.coor)

--riders lists each open PR of one author (default: the login of the GitHub
CLI) with the first merge loop condition (1 to 5) that fails on its exact
head, or `RIDER <PR> <full head>` when none fails. It also reads the \"do
not ride\" list and the stacked rule. A fact that cannot be read is a failed
condition. The last line has a set key of the riders for `coor send --nonce
<key>`; the broker keeps a key for 14 days. It is not the merge check, and
it writes nothing on GitHub or the broker.

  --riders             the riders among the PRs of the author

The data comes from the GitHub CLI (`gh`, or the program in COOR_GH) with its
own login.
";

/// The longest comment that GitHub takes.
const MAX_COMMENT_CHARS: usize = 65_536;
/// The default repository: the first customer.
pub const DEFAULT_REPO: &str = "NeoTech/Camcraft";

/// The parsed options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestArgs {
    pub repo: String,
    pub rules: Option<String>,
    pub post: Option<u64>,
    /// `--mine` or `--author` (#421): the changes on the PRs of one author.
    pub mine: bool,
    /// `--author <login>`; `None` with `--mine` means the login of `gh`.
    pub author: Option<String>,
    /// `--home <folder>`: the settings folder that stores the last run.
    pub home: Option<String>,
    /// `--riders` (#535): the PRs of one author that can ride a train.
    pub riders: bool,
    pub help: bool,
}

/// Parse the words after `coor digest`.
pub fn parse(args: &[String]) -> Result<DigestArgs, CoorError> {
    let mut parsed = DigestArgs {
        repo: DEFAULT_REPO.into(),
        rules: None,
        post: None,
        mine: false,
        author: None,
        home: None,
        riders: false,
        help: false,
    };
    let mut seen: Vec<String> = Vec::new();
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        let (name, inline) = match word {
            Word::Plain(_) => return Err(CoorError::Usage("digest takes no word".into())),
            Word::Option(name, inline) => (name, inline),
        };
        if seen.contains(&name) {
            return Err(CoorError::Usage(format!("repeated option --{name}")));
        }
        seen.push(name.clone());
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                parsed.help = true;
            }
            "repo" => {
                parsed.repo = Channel::option(&name, &words.value(&name, inline)?)?
                    .as_str()
                    .to_string();
            }
            "rules" => parsed.rules = Some(words.value(&name, inline)?),
            "post" => {
                let value = words.value(&name, inline)?;
                let issue = value.trim_start_matches('#').parse::<u64>().ok();
                parsed.post = Some(
                    issue
                        .filter(|n| *n > 0)
                        .ok_or_else(|| CoorError::Usage("--post needs an issue number".into()))?,
                );
            }
            "mine" => {
                no_value(&name, &inline)?;
                parsed.mine = true;
            }
            "author" => {
                let login = words.value(&name, inline)?;
                if !is_login(&login) {
                    return Err(CoorError::Usage("--author needs a GitHub login".into()));
                }
                parsed.author = Some(login);
            }
            "riders" => {
                no_value(&name, &inline)?;
                parsed.riders = true;
            }
            "home" => parsed.home = Some(words.value(&name, inline)?),
            _ => return Err(unknown("digest", &name)),
        }
    }
    if parsed.riders {
        if parsed.mine || parsed.post.is_some() || parsed.home.is_some() {
            return Err(CoorError::Usage(
                "--riders takes no --mine, no --post and no --home".into(),
            ));
        }
        return Ok(parsed);
    }
    // `--author` without `--riders` implies `--mine`.
    parsed.mine |= parsed.author.is_some();
    if parsed.mine && (parsed.rules.is_some() || parsed.post.is_some()) {
        return Err(CoorError::Usage(
            "--mine and --author take no --rules and no --post".into(),
        ));
    }
    if parsed.home.is_some() && !parsed.mine {
        return Err(CoorError::Usage("--home needs --mine or --author".into()));
    }
    Ok(parsed)
}

/// One call of the GitHub CLI: the arguments in, stdout out.
pub type Gh<'a> = &'a (dyn Fn(&[String]) -> Result<String, CoorError> + Sync);

pub(crate) fn words(items: &[&str]) -> Vec<String> {
    items.iter().map(|w| w.to_string()).collect()
}

pub(crate) fn bad(what: &str) -> CoorError {
    CoorError::Protocol(format!("the answer of GitHub has {what}"))
}

/// The rules: a file, the file of the repository, or the built-in profile.
pub fn load_rules(
    parsed: &DigestArgs,
    gh: Gh<'_>,
) -> Result<(DigestRules, RulesSource), CoorError> {
    if let Some(path) = &parsed.rules {
        let text = std::fs::read_to_string(path)
            .map_err(|err| CoorError::Io(format!("cannot read the rules {path}: {err}")))?;
        return Ok((
            digest_rules::parse(&text, path)?,
            RulesSource::File(path.clone()),
        ));
    }
    let path = format!("repos/{}/contents/{REPO_RULES_PATH}", parsed.repo);
    match gh(&words(&[
        "api",
        "-H",
        "Accept: application/vnd.github.raw+json",
        &path,
    ])) {
        Ok(text) => Ok((
            digest_rules::parse(&text, REPO_RULES_PATH)?,
            RulesSource::Repo,
        )),
        Err(err) if err.to_string().contains("HTTP 404") => {
            Ok((digest_rules::camcraft()?, RulesSource::BuiltIn))
        }
        Err(err) => Err(err),
    }
}

pub(crate) fn is_login(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 50
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-[]".contains(&b))
}

/// Write the digest as one comment on the issue: edit the comment of this
/// account that starts with the marker, or add one. The answer is its link.
pub fn post(repo: &str, issue: u64, digest: &str, gh: Gh<'_>) -> Result<String, CoorError> {
    let login = gh(&words(&["api", "user", "--jq", ".login"]))?
        .trim()
        .to_string();
    if !is_login(&login) {
        return Err(bad("no valid login for this account"));
    }
    let path = format!("repos/{repo}/issues/{issue}/comments");
    let jq = format!(
        ".[] | select(.user.login == \"{login}\") | select(.body | startswith(\"{POST_MARKER}\")) | .id"
    );
    let found = gh(&words(&["api", "--paginate", &path, "--jq", &jq]))?;
    let comment = digest_render::post_body(digest);
    if comment.chars().count() > MAX_COMMENT_CHARS {
        return Err(CoorError::Usage(format!(
            "the digest is longer than a GitHub comment ({MAX_COMMENT_CHARS} characters); print it without --post"
        )));
    }
    let body = format!("body={comment}");
    let link = match found
        .lines()
        .next()
        .and_then(|id| id.trim().parse::<u64>().ok())
    {
        Some(id) => {
            let edit = format!("repos/{repo}/issues/comments/{id}");
            gh(&words(&[
                "api",
                "-X",
                "PATCH",
                &edit,
                "-f",
                &body,
                "--jq",
                ".html_url",
            ]))?
        }
        None => gh(&words(&[
            "api",
            "-X",
            "POST",
            &path,
            "-f",
            &body,
            "--jq",
            ".html_url",
        ]))?,
    };
    Ok(one_line(link.trim()))
}

/// Run `coor digest` with this GitHub CLI call and this time, and no
/// environment.
pub fn run_with(args: &[String], gh: Gh<'_>, now: i64) -> Result<String, CoorError> {
    run_env(args, gh, now, &|_| None)
}

/// Run `coor digest` with this GitHub CLI call, this time and this
/// environment (for the settings folder of `--mine`).
pub fn run_env(
    args: &[String],
    gh: Gh<'_>,
    now: i64,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<String, CoorError> {
    let parsed = parse(args)?;
    if parsed.help {
        return Ok(USAGE.to_string());
    }
    if parsed.mine {
        let flags = Overrides {
            home: parsed.home.clone(),
            ..Overrides::default()
        };
        let home = home_dir(&flags, env)?;
        return digest_mine::run_with(&parsed.repo, parsed.author.as_deref(), &home, gh, now);
    }
    let (rules, source) = load_rules(&parsed, gh)?;
    if parsed.riders {
        let (author, label) = (parsed.author.as_deref(), source.label());
        return crate::digest_riders::run_with(&parsed.repo, author, &rules, &label, gh, now);
    }
    let (entries, with_word, mut notes) = collect(&parsed.repo, &rules, gh)?;
    if source != RulesSource::BuiltIn && parsed.repo.eq_ignore_ascii_case(DEFAULT_REPO) {
        let dropped = digest_rules::dropped_holds(&rules, &digest_rules::camcraft()?);
        notes.splice(0..0, dropped);
    }
    let mut text = digest_render::render(
        &parsed.repo,
        &source.label(),
        now,
        &entries,
        with_word,
        &notes,
    );
    if let Some(issue) = parsed.post {
        let link = post(&parsed.repo, issue, &text, gh)?;
        text.push_str(&format!("\nposted: {link}\n"));
    }
    Ok(text)
}

/// Run `coor digest`.
pub fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let program = env(ENV_GH)
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| "gh".into());
    let gh = move |args: &[String]| run_program(&program, args, Duration::from_secs(120));
    run_env(args, &gh, crate::next::system_now(), env)
}

#[cfg(test)]
#[path = "digest_tests.rs"]
mod tests;
