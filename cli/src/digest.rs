//! `coor digest` (NeoTech/agent-swarm#351): a read-only list of the open PRs that wait for the maintainer's word; GitHub data from the GitHub CLI manual (`gh pr list --json`, `gh pr diff`, `gh api`), wait rules from crate::digest_rules.

use std::time::Duration;

pub use crate::digest_args::{parse, DigestArgs, DEFAULT_REPO, USAGE};
use crate::digest_github::collect;
use crate::digest_help;
use crate::digest_mine;
use crate::digest_render::{self, POST_MARKER};
use crate::digest_riders::Authors;
use crate::digest_rules::{self, DigestRules, RulesSource, REPO_RULES_PATH};
use crate::error::{one_line, CoorError};
use crate::issue_source::{run_program, ENV_GH};
use crate::settings::{home_dir, Overrides};

/// The longest comment that GitHub takes.
const MAX_COMMENT_CHARS: usize = 65_536;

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
    if parsed.help_wanted {
        return digest_help::run(&parsed, gh, now, env);
    }
    let (rules, source) = load_rules(&parsed, gh)?;
    if parsed.riders {
        let authors = match parsed.author.as_deref() {
            _ if parsed.all_authors => Authors::All,
            Some(login) => Authors::Login(login),
            None => Authors::Caller,
        };
        let label = source.label();
        return crate::digest_riders::run_with(&parsed.repo, authors, &rules, &label, gh, now);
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
