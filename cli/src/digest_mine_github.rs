//! The GitHub reads of `coor digest --mine` (NeoTech/agent-swarm#421): the open PRs of an author (`gh pr list --json`, GitHub CLI manual) and the REST "List timeline events for an issue" route through `gh api --paginate --jq`.

use serde_json::Value;

use crate::digest::bad;
use crate::digest_text::agent_id;
use crate::error::CoorError;
use crate::pick_issue::parse_time;

/// The fields of `gh pr list --json`.
pub const PR_FIELDS: &str =
    "number,title,headRefOid,baseRefName,mergeable,isDraft,createdAt,updatedAt,statusCheckRollup";

/// The timeline events that the command lists, as JSON lines. A comment or
/// review body gives only its first `Agent:` line (the agent id of a shared
/// account), a commit only the first line of its message.
pub const TIMELINE_JQ: &str = r#".[] | select(.event | IN("labeled","unlabeled","reviewed","commented","committed","head_ref_force_pushed","merged","closed","reopened","ready_for_review","convert_to_draft")) | {e: .event, a: (.actor.login // .user.login // ""), t: (.submitted_at // .created_at // .committer.date // ""), l: (.label.name // ""), s: (.state // ""), c: (.sha // .commit_id // ""), m: ((.message // "") | split("\n") | .[0]), u: (.html_url // ""), g: ((.body // "") | split("\n") | map(select(startswith("Agent:"))) | .[0] // "")}"#;

/// One completed check of the head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub result: String,
    pub at: i64,
    pub url: String,
}

/// One open PR of the author.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MinePr {
    pub number: u64,
    pub title: String,
    pub head: String,
    pub base: String,
    pub mergeable: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub checks: Vec<Check>,
}

/// One line of the output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub at: i64,
    pub pr: u64,
    pub what: String,
    pub url: String,
    /// The key that the next run uses to skip a change that it read again.
    pub key: String,
    /// The commit of a `committed` or force-push line: a new head with such
    /// a line gets no second line.
    pub sha: String,
}

fn text(item: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|key| item[*key].as_str().filter(|v| !v.is_empty()))
        .unwrap_or("")
        .to_string()
}

/// The completed checks of a `statusCheckRollup`: a check run with the
/// status `COMPLETED`, or a commit status that is not pending.
fn checks(rollup: &Value) -> Vec<Check> {
    let mut out = Vec::new();
    for item in rollup.as_array().into_iter().flatten() {
        let status = text(item, &["status"]).to_ascii_uppercase();
        let result = text(item, &["conclusion", "state"]).to_ascii_uppercase();
        let open = (!status.is_empty() && status != "COMPLETED")
            || result.is_empty()
            || result == "PENDING"
            || result == "EXPECTED";
        let at = parse_time(&text(item, &["completedAt", "startedAt"]));
        if let (false, Some(at)) = (open, at) {
            out.push(Check {
                name: text(item, &["name", "context"]),
                result: result.to_ascii_lowercase(),
                at,
                url: text(item, &["detailsUrl", "targetUrl"]),
            });
        }
    }
    out
}

/// Read the JSON of `gh pr list --json <PR_FIELDS>`.
pub fn parse_list(text_in: &str) -> Result<Vec<MinePr>, CoorError> {
    let list: Vec<Value> = serde_json::from_str(text_in).map_err(|_| bad("no PR list"))?;
    list.iter()
        .map(|item| {
            let number = item["number"]
                .as_u64()
                .ok_or_else(|| bad("a PR without a number"))?;
            let time = |key: &str| parse_time(&text(item, &[key])).unwrap_or(0);
            Ok(MinePr {
                number,
                title: text(item, &["title"]),
                head: text(item, &["headRefOid"]),
                base: text(item, &["baseRefName"]),
                mergeable: text(item, &["mergeable"]).to_ascii_uppercase(),
                created_at: time("createdAt"),
                updated_at: time("updatedAt"),
                checks: checks(&item["statusCheckRollup"]),
            })
        })
        .collect()
}

fn by(login: &str, body_agent: &str) -> String {
    let login = if login.is_empty() { "?" } else { login };
    // The id is the first word: `Agent: <id> · <account>` and also
    // `Agent: <id> (account <account>)`.
    let agent =
        agent_id(body_agent).and_then(|id| id.split_whitespace().next().map(str::to_string));
    match agent {
        Some(agent) => format!("by {login} (agent {agent})"),
        None => format!("by {login}"),
    }
}

/// The first 12 characters of a commit.
pub fn short(sha: &str) -> &str {
    sha.get(..12).unwrap_or(sha)
}

/// Read the JSON lines of [`TIMELINE_JQ`] for one PR. A merged PR lists
/// `merged`, not also `closed`.
pub fn parse_timeline(pr: u64, lines: &str) -> Result<Vec<Change>, CoorError> {
    let mut out = Vec::new();
    for line in lines.lines().filter(|l| !l.trim().is_empty()) {
        let item: Value = serde_json::from_str(line).map_err(|_| bad("a bad timeline line"))?;
        let field = |key: &str| text(&item, &[key]);
        let (event, actor, sha) = (field("e"), field("a"), field("c"));
        // A pending review (not submitted) has no time and is not news yet.
        if event == "reviewed" && field("s").eq_ignore_ascii_case("pending") {
            continue;
        }
        let who = by(&actor, &field("g"));
        let what = match event.as_str() {
            "labeled" => format!("label +{} {who}", field("l")),
            "unlabeled" => format!("label -{} {who}", field("l")),
            "reviewed" => format!("review {} {who}", field("s").to_ascii_lowercase()),
            "commented" => format!("comment {who}"),
            "committed" => format!("commit {} {}", short(&sha), field("m")),
            "head_ref_force_pushed" => format!("force-push {who}"),
            "merged" => format!("merged {who}"),
            "closed" => format!("closed {who}"),
            "reopened" => format!("reopened {who}"),
            "ready_for_review" => format!("ready for review {who}"),
            "convert_to_draft" => format!("draft again {who}"),
            _ => continue,
        };
        let Some(at) = parse_time(&field("t")) else {
            return Err(bad("a timeline event without a time"));
        };
        let detail = [field("u"), field("l"), sha.clone()].join(" ");
        out.push(Change {
            at,
            pr,
            what,
            url: field("u"),
            key: format!("{pr} {event} {at} {}", detail.trim()),
            sha: if event == "committed" || event == "head_ref_force_pushed" {
                sha
            } else {
                String::new()
            },
        });
    }
    if out.iter().any(|c| c.what.starts_with("merged ")) {
        out.retain(|c| !c.what.starts_with("closed "));
    }
    Ok(out)
}
