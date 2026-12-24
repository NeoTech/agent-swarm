//! The release of this agent's own ownership record when `coor agent run` releases a left lease of a PR or its issue (NeoTech/agent-swarm#623): the record and release texts of NeoTech/Camcraft `issue-claims` (references/ownership.md, "Release and handoff"), read and posted with the GitHub CLI (GitHub REST docs, "Issue comments").

use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::error::CoorError;
use crate::message::is_agent_id;

use super::record_owed::Owed;

/// The time limit of all GitHub calls that release the records of one stop.
pub const BUDGET: Duration = Duration::from_secs(4);
/// The time limit of a login read before the lease release.
pub const LOGIN_BUDGET: Duration = Duration::from_secs(2);

/// One call of the GitHub CLI with its arguments and its time limit.
pub type GhCall<'a> = &'a dyn Fn(&[String], Duration) -> Result<String, CoorError>;

/// The GitHub side of one record step.
pub struct Ctx<'a> {
    pub gh: GhCall<'a>,
    pub repo: &'a str,
    pub me: &'a str,
    pub deadline: Instant,
}

/// One comment of a thread; `created` is for example `2026-12-23T13:00:00Z`.
#[derive(Debug, Clone, Deserialize)]
pub struct Comment {
    pub url: String,
    pub author: String,
    pub created: String,
    pub body: String,
}

/// Is a comment of this agent? More than one agent can use one login.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Own {
    Yes,
    No,
    Unsure,
}

/// The issue or PR number of a lease key: `issue:<N>` and `file:pr/<N>`.
pub fn thread_of(key: &str) -> Option<u64> {
    let digits = key
        .strip_prefix("issue:")
        .or_else(|| key.strip_prefix("file:pr/"))?;
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The values of the lines that start with `name`; equal neighbours count once.
fn fields<'t>(body: &'t str, name: &str) -> Vec<&'t str> {
    let mut values: Vec<&str> = body
        .lines()
        .filter_map(|line| line.trim().strip_prefix(name))
        .map(str::trim)
        .collect();
    values.dedup();
    values
}

/// The text of a marker line: `<!-- ownership: <text> -->`.
fn marker(body: &str) -> Option<&str> {
    body.lines().find_map(|line| {
        let text = line.trim().strip_prefix("<!-- ownership:")?;
        Some(text.strip_suffix("-->")?.trim())
    })
}

/// The `Agent: <id> · <human>` line decides. Only with no such line, the last
/// part of `Owner: <login> / <session> / <worker>` decides. The id must be the
/// exact text: a list, or a text in parentheses, is not sure.
fn own(body: &str, me: &str) -> Own {
    let agents = fields(body, "Agent:");
    let owners = fields(body, "Owner:");
    let id = match (agents.as_slice(), owners.as_slice()) {
        ([agent], _) => agent.split('·').next(),
        ([], [owner]) if !owner.contains([',', ';', '&', '+']) && !owner.contains(" and ") => {
            owner.rsplit('/').next()
        }
        _ => None,
    };
    // `<login> / <agent id> / <task>` with no `Agent:` line can be ours.
    let in_owner = |owner: &&str| owner.split('/').skip(1).any(|part| part.trim() == me);
    match id.map(str::trim) {
        Some(id) if id == me => Own::Yes,
        Some(id) if is_agent_id(id) && !(agents.is_empty() && owners.iter().any(in_owner)) => {
            Own::No
        }
        _ => Own::Unsure,
    }
}

/// True when the text holds the comment id of the record URL, in any URL form.
fn names_record(text: &str, url: &str) -> bool {
    let id = url.rfind("#issuecomment-").map_or(url, |at| &url[at..]);
    text.match_indices(id)
        .any(|(at, _)| !text[at + id.len()..].starts_with(|c: char| c.is_ascii_digit()))
}

/// True for an `Ownership released:` line that names the record.
fn releases(body: &str, url: &str) -> bool {
    body.lines().any(|line| {
        line.trim_start_matches(|c: char| c.is_whitespace() || "-*".contains(c))
            .strip_prefix("Ownership released:")
            .is_some_and(|rest| names_record(rest, url))
    })
}

/// True for a comment that can be a release of the record in other words: a
/// line with `release` and the record, or a release marker with no record.
fn may_release(body: &str, url: &str, me: &str) -> bool {
    body.lines()
        .any(|line| line.to_lowercase().contains("releas") && names_record(line, url))
        || (marker(body).is_some_and(|text| text.ends_with("-release"))
            && !body.contains("#issuecomment-")
            && own(body, me) != Own::No)
}

/// The release comment of one record (references/ownership.md); `after` is
/// the later comments of the thread.
fn release_text(record: &Comment, after: &[Comment], head: &str, owed: &Owed) -> String {
    // references/ownership.md names two roles; a takeover is a writer.
    let reviewer = marker(&record.body) == Some("reviewer");
    let can_be_own = |c: &Comment| {
        c.author.eq_ignore_ascii_case(&owed.login) && own(&c.body, &owed.agent) != Own::No
    };
    let result = if !reviewer {
        "the saved work is on the branch of the record"
    } else if after.iter().any(can_be_own) {
        "a later comment can hold the result"
    } else {
        "no verdict was posted"
    };
    format!(
        "Ownership released: {}\nRole: {}\nOwner: {}\nFinal head: {head}\nResult: stopped ({}); {result}. \
         coor agent run released the left lease {} of this agent.\n\nAgent: {} · coor agent run",
        record.url,
        if reviewer { "reviewer" } else { "writer" },
        fields(&record.body, "Owner:").first().unwrap_or(&"unknown"),
        owed.reason,
        owed.key,
        owed.agent
    )
}

impl Ctx<'_> {
    /// One CLI call in the time that is left.
    fn call(&self, args: &[&str]) -> Result<String, CoorError> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left < Duration::from_millis(500) {
            return Err(CoorError::Transport(
                "no time left in the limit of the record step".into(),
            ));
        }
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        (self.gh)(&args, left)
    }

    /// The GitHub login that `gh` uses now.
    pub fn login(&self) -> Result<String, CoorError> {
        let login = self.call(&["api", "user", "--jq", ".login"])?;
        let login = login.trim();
        if login.is_empty() || login.contains(char::is_whitespace) {
            return Err(CoorError::Transport("gh api user gave no login".into()));
        }
        Ok(login.to_string())
    }

    fn comments(&self, number: u64) -> Result<Vec<Comment>, CoorError> {
        let path = format!("repos/{}/issues/{number}/comments", self.repo);
        let jq = ".[] | {url: .html_url, author: .user.login, created: .created_at, body: (.body // \"\")} | tojson";
        let text = self.call(&["api", "--paginate", &path, "--jq", jq])?;
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                serde_json::from_str(line).map_err(|err| {
                    CoorError::Transport(format!("a comment of #{number} is not valid: {err}"))
                })
            })
            .collect()
    }

    /// The head of the PR, or `unknown` on an issue. GitHub gives a PR comment
    /// a `/pull/<N>` URL. A failed read is an error: a release must not name
    /// an old head as final.
    fn final_head(&self, record: &Comment, number: u64) -> Result<String, CoorError> {
        if !record.url.contains(&format!("/pull/{number}#")) {
            return Ok("unknown".into());
        }
        let path = format!("repos/{}/pulls/{number}", self.repo);
        let text = self.call(&["api", &path, "--jq", ".head.sha"])?;
        let sha = text.trim();
        if sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(sha.to_string());
        }
        Err(CoorError::Transport(format!(
            "the head of PR #{number} is not valid"
        )))
    }

    /// Release each open record in the thread of `owed` that is surely of
    /// this agent and older than the stop. `login` is the login that `gh`
    /// uses now. The answer is one log line for each record that it released,
    /// and for each record that it left because it was not sure. The thread is
    /// read first: a second run after a post, also after a post with a lost
    /// answer, posts nothing.
    pub fn release(&self, login: &str, owed: &Owed) -> Result<Vec<String>, CoorError> {
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        if owed.agent != self.me || !same(&owed.repo, self.repo) || !same(&owed.login, login) {
            return Err(CoorError::Config(
                "the agent id, REPO or the gh login changed after the stop".into(),
            ));
        }
        let comments = self.comments(owed.number)?;
        let mut lines = Vec::new();
        for (at, record) in comments.iter().enumerate() {
            let (body, url) = (&record.body, &record.url);
            let after = &comments[at + 1..];
            let open = matches!(marker(body), Some("writer" | "reviewer" | "takeover"))
                && fields(body, "State:") == ["active"]
                && same(&record.author, login)
                && !after.iter().any(|later| releases(&later.body, url));
            let own = own(body, self.me);
            if !open || own == Own::No {
                continue;
            }
            let unsure = if own == Own::Unsure {
                "it is not surely of this agent"
            } else if record.created >= owed.stopped {
                "it is not older than the stop"
            } else if after.iter().any(|c| may_release(&c.body, url, self.me)) {
                "a later comment can be its release"
            } else {
                let head = self.final_head(record, owed.number)?;
                self.post(owed.number, &release_text(record, after, &head, owed))?;
                lines.push(format!("released the ownership record {url}"));
                continue;
            };
            lines.push(format!("left the ownership record {url} open: {unsure}"));
        }
        Ok(lines)
    }

    fn post(&self, number: u64, text: &str) -> Result<(), CoorError> {
        if crate::message::contains_token(text) {
            return Err(CoorError::Config(
                "the release holds a token: not posted".into(),
            ));
        }
        let path = format!("repos/{}/issues/{number}/comments", self.repo);
        let body = format!("body={text}");
        self.call(&["api", "-X", "POST", &path, "-f", &body, "--jq", ".html_url"])
            .map(|_| ())
    }
}

#[cfg(test)]
#[path = "record_release_tests.rs"]
mod tests;
