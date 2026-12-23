//! The release of this agent's own ownership record when `coor agent run` releases a left lease of a PR or its issue (NeoTech/agent-swarm#623): the record and release texts of NeoTech/Camcraft `issue-claims` (references/ownership.md, "Release and handoff"), read and posted with the GitHub CLI (GitHub REST docs, "Issue comments").

use std::path::Path;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::CoorError;

/// The longest time that the record step of one stop takes: a stop must
/// not wait for GitHub (#623).
pub const BUDGET: Duration = Duration::from_secs(6);
/// The file of the releases that failed; the next round start tries again.
pub const PENDING_FILE: &str = "record-release.json";

/// One call of the GitHub CLI with its arguments and its time limit.
pub type GhCall<'a> = &'a dyn Fn(&[String], Duration) -> Result<String, CoorError>;

/// One release that the loop owes: the thread number, the released key and the reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owed {
    pub number: u64,
    pub key: String,
    pub reason: String,
}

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
    pub body: String,
}

/// An active ownership record of this agent with no release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub url: String,
    pub role: String,
    pub owner: String,
    /// True when this agent wrote a later comment in the thread (it can hold a verdict).
    pub later: bool,
    /// The last full head that this agent named in the record or after it.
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

/// The role of a record marker line: `<!-- ownership: <role> -->`.
fn role(body: &str) -> Option<String> {
    body.lines().find_map(|line| {
        let role = line
            .trim()
            .strip_prefix("<!-- ownership:")?
            .strip_suffix("-->")?
            .trim();
        matches!(role, "writer" | "reviewer" | "takeover").then(|| role.to_string())
    })
}

/// True when the worker part of an `Owner:` value (the part after the last
/// `/`) is this agent. The other parts (login, session) never count.
fn owner_is(owner: &str, me: &str) -> bool {
    let worker = owner.rsplit('/').next().unwrap_or("").trim();
    worker.split_whitespace().next() == Some(me)
}

/// The `issuecomment-<id>` part of a comment URL.
fn comment_id(url: &str) -> Option<&str> {
    let id = &url[url.rfind("#issuecomment-")? + 1..];
    let digits = &id["issuecomment-".len()..];
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

/// True when an `Ownership released:` line of the body names the record of
/// this URL. A release written by hand counts in any form that holds the
/// comment id: a plain or `<...>` URL, a markdown link, text after the URL,
/// or the `/issues/<N>` form of a PR comment URL.
fn releases(body: &str, url: &str) -> bool {
    body.lines().any(|line| {
        let Some(rest) = line.trim().strip_prefix("Ownership released:") else {
            return false;
        };
        match comment_id(url) {
            Some(id) => rest
                .match_indices(id)
                .any(|(at, _)| !rest[at + id.len()..].starts_with(|c: char| c.is_ascii_digit())),
            None => rest.contains(url),
        }
    })
}

/// A full commit SHA (40 hexadecimal digits).
fn full_sha(text: &str) -> Option<String> {
    let word = text.split_whitespace().next()?;
    (word.len() == 40 && word.bytes().all(|b| b.is_ascii_hexdigit())).then(|| word.to_string())
}

/// The last full head that these comments name.
fn last_head<'c>(comments: impl Iterator<Item = &'c Comment>) -> Option<String> {
    let mut head = None;
    for comment in comments {
        for name in ["Starting head:", "Expected remote:", "Published head:"] {
            if let Some(sha) = field(&comment.body, name).and_then(full_sha) {
                head = Some(sha);
            }
        }
    }
    head
}

/// The active records of this agent in a thread with no release after them.
/// A record counts only when the GitHub login of this loop wrote it and its
/// `Owner:` names this agent as the worker: a different agent on the same
/// login, or a different login, is never touched.
pub fn open_records(comments: &[Comment], login: &str, me: &str) -> Vec<Open> {
    let mine = |c: &Comment| c.author.eq_ignore_ascii_case(login);
    comments
        .iter()
        .enumerate()
        .filter_map(|(at, c)| {
            let role = role(&c.body)?;
            let owner = field(&c.body, "Owner:")?;
            if !mine(c) || !owner_is(owner, me) || field(&c.body, "State:") != Some("active") {
                return None;
            }
            let after = &comments[at + 1..];
            if after.iter().any(|later| releases(&later.body, &c.url)) {
                return None;
            }
            let own_later = || after.iter().filter(|later| mine(later));
            Some(Open {
                url: c.url.clone(),
                role,
                owner: owner.to_string(),
                later: own_later().next().is_some(),
                head: last_head(std::iter::once(c).chain(own_later())),
            })
        })
        .collect()
}

/// The release comment of one record (references/ownership.md).
pub fn release_text(open: &Open, head: Option<&str>, owed: &Owed, me: &str) -> String {
    let head = head.or(open.head.as_deref()).unwrap_or("unknown");
    let result = match (open.later, open.role.as_str()) {
        (true, _) => "a later comment of this agent holds any result",
        (false, "reviewer") => "no verdict was posted",
        (false, _) => "the saved work is on the branch of the record",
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
        let jq = ".[] | {url: .html_url, author: .user.login, body: (.body // \"\")} | tojson";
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

    /// The head of PR `number`; `None` when the call fails (an issue has no head).
    fn pr_head(&self, number: u64) -> Option<String> {
        let path = format!("repos/{}/pulls/{number}", self.repo);
        let text = self
            .call(&words(&["api", &path, "--jq", ".head.sha"]))
            .ok()?;
        full_sha(text.trim())
    }

    /// Release each open record of this agent in the thread of `owed`. The
    /// answer is the URLs of the posted releases. The thread is read before
    /// each step, so a second run after a post (also a post whose answer
    /// was lost) finds the release and posts nothing.
    pub fn release(&self, login: &str, owed: &Owed) -> Result<Vec<String>, CoorError> {
        let open = open_records(&self.comments(owed.number)?, login, self.me);
        if open.is_empty() {
            return Ok(Vec::new());
        }
        let head = self.pr_head(owed.number);
        let path = format!("repos/{}/issues/{}/comments", self.repo, owed.number);
        let mut posted = Vec::new();
        for record in &open {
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

/// The releases that the file owes; a missing file owes none.
pub fn read_owed(path: &Path) -> Result<Vec<Owed>, CoorError> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str::<Value>(&text)
            .and_then(serde_json::from_value)
            .map_err(|err| CoorError::Config(format!("{} is not valid: {err}", path.display()))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(CoorError::Io(format!(
            "cannot read {}: {err}",
            path.display()
        ))),
    }
}

/// Write the owed releases (no file for none): a new file, then a rename.
pub fn write_owed(path: &Path, owed: &[Owed]) -> Result<(), CoorError> {
    let io = |err: std::io::Error| CoorError::Io(format!("cannot write {}: {err}", path.display()));
    if owed.is_empty() {
        return match std::fs::remove_file(path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(io(err)),
            _ => Ok(()),
        };
    }
    let text = serde_json::to_string_pretty(owed)
        .map_err(|err| CoorError::Io(format!("cannot write {}: {err}", path.display())))?;
    let new = path.with_extension("json.new");
    std::fs::write(&new, text + "\n").map_err(io)?;
    std::fs::rename(&new, path).map_err(io)
}

#[cfg(test)]
#[path = "record_release_tests.rs"]
pub(crate) mod tests;
