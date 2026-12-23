//! The release of this agent's own ownership record when `coor agent run` releases a left lease of a PR or its issue (NeoTech/agent-swarm#623): the record and release texts of NeoTech/Camcraft `issue-claims` (references/ownership.md, "Release and handoff"), read and posted with the GitHub CLI (GitHub REST docs, "Issue comments").

use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::bisect::agent_of;
use crate::error::CoorError;

use super::record_owed::{Cover, Owed};

/// The longest time that the record step of one stop takes: a stop must
/// not wait for GitHub (#623).
pub const BUDGET: Duration = Duration::from_secs(6);

/// One call of the GitHub CLI with its arguments and its time limit.
pub type GhCall<'a> = &'a dyn Fn(&[String], Duration) -> Result<String, CoorError>;

/// The GitHub side of one record step: the CLI, the repository, this agent and the time limit.
pub struct Ctx<'a> {
    pub gh: GhCall<'a>,
    pub repo: &'a str,
    pub me: &'a str,
    pub deadline: Instant,
}

/// One comment of a thread.
#[derive(Debug, Clone, Deserialize)]
pub struct Comment {
    pub url: String,
    pub author: String,
    /// The `created_at` time of GitHub, for example `2026-12-23T13:00:00Z`.
    pub created: String,
    pub body: String,
}

/// What the comments after a record say about its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Later {
    /// No later comment can be of this agent.
    None,
    /// A comment of this login names no agent: it can be of this agent.
    Unclear,
    /// This agent wrote a later comment (it can hold a verdict).
    Own,
}

/// An active ownership record of this agent with no release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub url: String,
    pub role: String,
    pub owner: String,
    pub created: String,
    pub later: Later,
    /// The last full head that this agent named in the record or after it;
    /// `None` when a later head has no clear author.
    pub head: Option<String>,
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

/// The value of the first line that starts with `name`.
fn field<'t>(body: &'t str, name: &str) -> Option<&'t str> {
    body.lines()
        .find_map(|line| line.trim().strip_prefix(name))
        .map(str::trim)
}

/// The text of a marker line: `<!-- ownership: <text> -->`.
fn marker(body: &str) -> Option<&str> {
    body.lines().find_map(|line| {
        let text = line.trim().strip_prefix("<!-- ownership:")?;
        Some(text.strip_suffix("-->")?.trim())
    })
}

/// Does the `Owner:` line (`<login> / <session> / <worker>`) name this agent?
/// `None` with no such line. The worker part counts. Agents also write
/// `<login> / <agent id> / <agent id>-<task>` (NeoTech/Camcraft#7797): the
/// session part counts when the `Agent:` line, or without one the worker part,
/// names this agent too. Thus the record of a worker of this session is not
/// its own. A text in parentheses never counts.
fn owner_is(body: &str, me: &str) -> Option<bool> {
    let mut depth = 0usize;
    let mut plain = String::new();
    for c in field(body, "Owner:")?.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    let parts: Vec<&str> = plain.split('/').map(str::trim).collect();
    let (worker, before) = parts.split_last()?;
    if worker.split_whitespace().next() == Some(me) {
        return Some(true);
    }
    let named = match agent_of(body) {
        Some(id) => id == me,
        None => worker.starts_with(&format!("{me}-")),
    };
    Some(named && before.iter().skip(1).any(|part| *part == me))
}

/// The `issuecomment-<id>` part of a comment URL.
fn comment_id(url: &str) -> Option<&str> {
    let id = &url[url.rfind("#issuecomment-")? + 1..];
    let digits = &id["issuecomment-".len()..];
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

/// The text after the start of a release line. `Ownership released:` always
/// counts. `Release of <URL>` and `Ownership release: ...` count in a comment
/// with a release marker or `State: released`.
fn release_lines(body: &str) -> impl Iterator<Item = &str> {
    let marked = marker(body).is_some_and(|text| text.ends_with("-release"))
        || field(body, "State:").is_some_and(|state| state.starts_with("released"));
    body.lines().filter_map(move |line| {
        let line = line.trim_start_matches(|c: char| c.is_whitespace() || "-*".contains(c));
        let other = || {
            line.strip_prefix("Release of")
                .or_else(|| line.strip_prefix("Ownership release:"))
                .filter(|_| marked)
        };
        line.strip_prefix("Ownership released:").or_else(other)
    })
}

/// True when a release line of the body names the record of this URL. A
/// release written by hand counts in any form that holds the comment id: a
/// plain or `<...>` URL, a markdown link, text after the URL, or the
/// `/issues/<N>` form of a PR comment URL.
fn releases(body: &str, url: &str) -> bool {
    release_lines(body).any(|rest| names_record(rest, url))
}

/// True for a comment of this agent with the release marker of the role and
/// no release line: it releases the earlier records of that role.
fn releases_role(body: &str, role: &str, me: &str) -> bool {
    marker(body).and_then(|text| text.strip_suffix("-release")) == Some(role)
        && release_lines(body).next().is_none()
        && owner_is(body, me) == Some(true)
}

/// True when the text holds the comment id of the record URL.
fn names_record(text: &str, url: &str) -> bool {
    match comment_id(url) {
        Some(id) => text
            .match_indices(id)
            .any(|(at, _)| !text[at + id.len()..].starts_with(|c: char| c.is_ascii_digit())),
        None => text.contains(url),
    }
}

/// A full commit SHA (40 hexadecimal digits).
fn full_sha(text: &str) -> Option<String> {
    let word = text.split_whitespace().next()?;
    (word.len() == 40 && word.bytes().all(|b| b.is_ascii_hexdigit())).then(|| word.to_string())
}

/// The last full head that one comment names.
fn head_in(body: &str) -> Option<String> {
    ["Published head:", "Expected remote:", "Starting head:"]
        .iter()
        .find_map(|name| field(body, name).and_then(full_sha))
}

/// Whose comment this is, for a comment of the login of this loop: more than
/// one agent can use one login. An `Owner:` line or the first word of an
/// `Agent:` line names the agent: `Agent: w2 (covering w1)` is of w2. A
/// progress comment can name only the URL of the record
/// (references/ownership.md, "Immediately before a push").
fn whose(body: &str, record: &str, me: &str) -> Later {
    let agent = agent_of(body).map(|id| id == me);
    // An `Agent:` line with no valid agent id does not say whose it is.
    let no_line = field(body, "Agent:").is_none();
    match owner_is(body, me).or(agent) {
        Some(true) => Later::Own,
        Some(false) => Later::None,
        None if no_line && names_record(body, record) => Later::Own,
        None => Later::Unclear,
    }
}

/// The result state and the last head of a record after its later comments
/// (all of the login of this loop).
fn follow<'c>(
    record: &Comment,
    after: impl Iterator<Item = &'c Comment>,
    me: &str,
) -> (Later, Option<String>) {
    let (mut state, mut head) = (Later::None, head_in(&record.body));
    for comment in after {
        let named = head_in(&comment.body);
        match whose(&comment.body, &record.url, me) {
            Later::None => {}
            Later::Own => {
                state = Later::Own;
                head = named.or(head);
            }
            Later::Unclear => {
                if state == Later::None {
                    state = Later::Unclear;
                }
                if named.is_some() {
                    head = None;
                }
            }
        }
    }
    (state, head)
}

/// The active records of this agent in a thread with no release after them.
/// A record counts only when the GitHub login of this loop wrote it and its
/// `Owner:` names this agent ([`owner_is`]): a different agent on the same
/// login, or a different login, is never touched.
pub fn open_records(comments: &[Comment], login: &str, me: &str) -> Vec<Open> {
    let mine = |c: &Comment| c.author.eq_ignore_ascii_case(login);
    comments
        .iter()
        .enumerate()
        .filter_map(|(at, c)| {
            let role =
                marker(&c.body).filter(|r| matches!(*r, "writer" | "reviewer" | "takeover"))?;
            let owner = field(&c.body, "Owner:")?;
            if !mine(c)
                || owner_is(&c.body, me) != Some(true)
                || field(&c.body, "State:") != Some("active")
            {
                return None;
            }
            let after = &comments[at + 1..];
            if after.iter().any(|later| {
                releases(&later.body, &c.url)
                    || (mine(later) && releases_role(&later.body, role, me))
            }) {
                return None;
            }
            let (later, head) = follow(c, after.iter().filter(|later| mine(later)), me);
            Some(Open {
                url: c.url.clone(),
                role: role.to_string(),
                owner: owner.to_string(),
                created: c.created.clone(),
                later,
                head,
            })
        })
        .collect()
}

/// The release comment of one record (references/ownership.md).
pub fn release_text(open: &Open, head: Option<&str>, owed: &Owed, me: &str) -> String {
    let head = head.or(open.head.as_deref()).unwrap_or("unknown");
    let result = match (open.later, open.role.as_str()) {
        (Later::Own, _) => "a later comment of this agent holds any result",
        (Later::None, "reviewer") => "no verdict was posted",
        (Later::Unclear, "reviewer") => {
            "no verdict with the name of this agent was found, but a later comment names no agent"
        }
        (_, _) => "the saved work is on the branch of the record",
    };
    format!(
        "Ownership released: {}\nRole: {}\nOwner: {}\nFinal head: {head}\nResult: stopped ({}); {result}. \
         coor agent run released the left lease {} of this agent.\n\nAgent: {me} (coor agent run)",
        open.url,
        // references/ownership.md names two roles; a takeover is a writer.
        if open.role == "reviewer" { "reviewer" } else { "writer" },
        open.owner,
        owed.reason,
        owed.key
    )
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| w.to_string()).collect()
}

impl Ctx<'_> {
    /// One CLI call in the time that is left.
    fn call(&self, args: &[String]) -> Result<String, CoorError> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left < Duration::from_millis(500) {
            return Err(CoorError::Transport(format!(
                "no time left in the {} s limit of the record step",
                BUDGET.as_secs()
            )));
        }
        (self.gh)(args, left)
    }

    /// The GitHub login of this loop.
    pub fn login(&self) -> Result<String, CoorError> {
        let login = self.call(&words(&["api", "user", "--jq", ".login"]))?;
        let login = login.trim();
        if login.is_empty() || login.contains(char::is_whitespace) {
            return Err(CoorError::Transport("gh api user gave no login".into()));
        }
        Ok(login.to_string())
    }

    fn comments(&self, number: u64) -> Result<Vec<Comment>, CoorError> {
        let path = format!("repos/{}/issues/{number}/comments", self.repo);
        let jq = ".[] | {url: .html_url, author: .user.login, created: .created_at, body: (.body // \"\")} | tojson";
        let text = self.call(&words(&["api", "--paginate", &path, "--jq", jq]))?;
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                serde_json::from_str(line).map_err(|err| {
                    CoorError::Transport(format!("a comment of #{number} is not valid: {err}"))
                })
            })
            .collect()
    }

    /// The head of PR `number`. A failed read is an error: the head of the
    /// record can be old, and a release must not name an old head as final.
    fn pr_head(&self, number: u64) -> Result<String, CoorError> {
        let path = format!("repos/{}/pulls/{number}", self.repo);
        let text = self.call(&words(&["api", &path, "--jq", ".head.sha"]))?;
        full_sha(&text)
            .ok_or_else(|| CoorError::Transport(format!("the head of PR #{number} is not valid")))
    }

    /// Release each open record of this agent in the thread of `owed`. The
    /// answer is the URLs of the posted releases. The thread is read before
    /// each step, so a second run after a post (also a post whose answer
    /// was lost) finds the release and posts nothing. The first read fixes
    /// the records of `owed`, so a retry never releases a newer record. A
    /// record of the same second as the stop is an error for a person.
    pub fn release(&self, login: &str, owed: &mut Owed) -> Result<Vec<String>, CoorError> {
        owed.check_identity(self.repo, self.me, login)?;
        let mut open = open_records(&self.comments(owed.number)?, login, self.me);
        let unclear = open
            .iter()
            .find(|record| owed.covers(record) == Cover::Unclear)
            .map(|record| record.url.clone());
        open.retain(|record| owed.covers(record) == Cover::Yes);
        owed.records
            .get_or_insert_with(|| open.iter().map(|record| record.url.clone()).collect());
        let posted = self.post_releases(owed, &open)?;
        match unclear {
            Some(url) => Err(CoorError::Config(format!(
                "{url} is of the same second as the stop: it can be a newer record"
            ))),
            None => Ok(posted),
        }
    }

    /// Post the release of each record of `open`.
    fn post_releases(&self, owed: &Owed, open: &[Open]) -> Result<Vec<String>, CoorError> {
        if open.is_empty() {
            return Ok(Vec::new());
        }
        // GitHub gives a PR comment a `/pull/<N>` URL; an issue has no head.
        let pull = format!("/pull/{}#", owed.number);
        let head = if open.iter().any(|record| record.url.contains(&pull)) {
            Some(self.pr_head(owed.number)?)
        } else {
            None
        };
        let path = format!("repos/{}/issues/{}/comments", self.repo, owed.number);
        let mut posted = Vec::new();
        for record in open {
            let body = format!(
                "body={}",
                release_text(record, head.as_deref(), owed, self.me)
            );
            if crate::message::contains_token(&body) {
                return Err(CoorError::Config(format!(
                    "the release of {} holds a token: not posted",
                    record.url
                )));
            }
            let args = ["api", "-X", "POST", &path, "-f", &body, "--jq", ".html_url"];
            self.call(&words(&args))?;
            posted.push(record.url.clone());
        }
        Ok(posted)
    }
}

#[cfg(test)]
#[path = "record_retry_tests.rs"]
mod retry_tests;
#[cfg(test)]
#[path = "record_release_tests.rs"]
pub(crate) mod tests;
