//! The GitHub side of `coor queue merge bisect` (issue #353): REST calls through the GitHub CLI as a child process (`gh api`, GitHub REST API docs: compare, workflow runs, workflow_dispatch, commit pulls, issue comments) and the answer parsers. coor never reads the GitHub token.

use std::time::Duration;

use serde_json::Value;

use crate::args::SETTINGS_USAGE;
use crate::bisect::{
    bisect, is_sha, parse, Broker, Commit, GateRun, GitHub, MergedPr, RunState, MAX_LINE, USAGE,
};
use crate::bisect_report::Plan;
use crate::error::CoorError;
use crate::http::Client;
use crate::issue_source::{run_program, ENV_GH};
use crate::{credentials, settings};

/// The longest wait for one `gh` call.
const CALL: Duration = Duration::from_secs(120);

fn bad_answer(what: &str) -> CoorError {
    CoorError::Protocol(format!("GitHub sent a bad {what} answer"))
}

fn json(text: &str, what: &str) -> Result<Value, CoorError> {
    serde_json::from_str(text).map_err(|_| bad_answer(what))
}

/// A run URL that is safe to print and send: https, printable ASCII, no space.
fn safe_url(value: &Value) -> String {
    value
        .as_str()
        .filter(|u| {
            u.starts_with("https://") && u.len() <= 300 && u.bytes().all(|b| b.is_ascii_graphic())
        })
        .unwrap_or("(no URL)")
        .to_string()
}

/// The newest run in a workflow run list whose title holds `sha` (the run-name of the gate shows its input `ref`).
pub fn parse_gate(text: &str, sha: &str) -> Result<Option<GateRun>, CoorError> {
    let answer = json(text, "workflow run list")?;
    let runs = answer["workflow_runs"]
        .as_array()
        .ok_or_else(|| bad_answer("workflow run list"))?;
    let newest = runs
        .iter()
        .filter(|r| {
            r["display_title"]
                .as_str()
                .is_some_and(|t| t.split_whitespace().any(|w| w == sha))
        })
        .filter_map(|r| Some((r["id"].as_u64()?, r)))
        .max_by_key(|(id, _)| *id);
    Ok(newest.map(|(id, r)| {
        let state = match (r["status"].as_str(), r["conclusion"].as_str()) {
            (Some("completed"), Some("success")) => RunState::Green,
            (Some("completed"), Some("failure")) => RunState::Red,
            (Some("completed"), conclusion) => {
                let word = conclusion.unwrap_or("unknown");
                let word = if word.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                    word
                } else {
                    "unknown"
                };
                RunState::Other(word.to_string())
            }
            _ => RunState::Pending,
        };
        GateRun {
            id,
            state,
            url: safe_url(&r["html_url"]),
        }
    }))
}

/// The head of the first run of a run list (newest first), if it is a commit SHA.
pub fn parse_first_head(text: &str) -> Result<Option<String>, CoorError> {
    let answer = json(text, "workflow run list")?;
    let runs = answer["workflow_runs"]
        .as_array()
        .ok_or_else(|| bad_answer("workflow run list"))?;
    Ok(runs
        .first()
        .and_then(|r| r["head_sha"].as_str())
        .filter(|s| is_sha(s))
        .map(str::to_string))
}

/// The commits of a compare answer. `bad` must be ahead of `good`, and the answer must hold each commit.
pub fn parse_compare(text: &str) -> Result<Vec<Commit>, CoorError> {
    let answer = json(text, "compare")?;
    if answer["status"] != "ahead" {
        return Err(CoorError::Protocol(
            "the red commit is not ahead of the green commit".into(),
        ));
    }
    let list = answer["commits"]
        .as_array()
        .ok_or_else(|| bad_answer("compare"))?;
    if answer["total_commits"].as_u64() != Some(list.len() as u64) || list.len() > MAX_LINE {
        return Err(CoorError::Protocol(format!(
            "the range has more than {MAX_LINE} commits; give a nearer --good"
        )));
    }
    list.iter()
        .map(|c| {
            let sha = c["sha"]
                .as_str()
                .filter(|s| is_sha(s))
                .ok_or_else(|| bad_answer("compare"))?;
            let parents = c["parents"]
                .as_array()
                .ok_or_else(|| bad_answer("compare"))?
                .iter()
                .map(|p| {
                    p["sha"]
                        .as_str()
                        .filter(|s| is_sha(s))
                        .map(str::to_string)
                        .ok_or_else(|| bad_answer("compare"))
                })
                .collect::<Result<_, _>>()?;
            Ok(Commit {
                sha: sha.to_string(),
                parents,
            })
        })
        .collect()
}

/// The merged PR whose merge commit is `sha`, in a commit pulls answer.
pub fn parse_pr(text: &str, sha: &str) -> Result<Option<MergedPr>, CoorError> {
    let answer = json(text, "commit pulls")?;
    let list = answer
        .as_array()
        .ok_or_else(|| bad_answer("commit pulls"))?;
    Ok(list
        .iter()
        .find(|p| p["merge_commit_sha"].as_str() == Some(sha))
        .and_then(|p| {
            Some(MergedPr {
                number: p["number"].as_u64().filter(|n| *n > 0)?,
                body: p["body"].as_str().unwrap_or("").to_string(),
            })
        }))
}

/// True when a comment has the marker as a whole line. Each input line is one comment as JSON (`association`,
/// `type`, `body`). A marker of a user without a role in the repository does not count: on a public repository, it
/// would stop the report. A GitHub App comment has no role, so a bot counts.
pub fn has_marker(text: &str, marker: &str) -> Result<bool, CoorError> {
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let comment = json(line, "issue comment list")?;
        let trusted = comment["type"] == "Bot"
            || matches!(
                comment["association"].as_str(),
                Some("OWNER" | "MEMBER" | "COLLABORATOR")
            );
        let body = comment["body"].as_str().unwrap_or("");
        if trusted && body.lines().any(|l| l.trim() == marker) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The run list query of a failed post-merge run at `sha`. Only `push` runs count: a gate dispatch on the base
/// has the head of the base as its `head_sha`, so a failed dispatch would look like a red post-merge run.
pub fn red_query(sha: &str) -> String {
    format!("head_sha={sha}&event=push&status=failure&per_page=1")
}

/// The real GitHub: the GitHub CLI with its own login.
pub struct GhCli {
    pub program: String,
    pub repo: String,
    pub base: String,
    pub workflow: String,
    pub post_merge: String,
}

impl GhCli {
    fn api(&self, words: &[String]) -> Result<String, CoorError> {
        let mut args = vec!["api".to_string()];
        args.extend_from_slice(words);
        run_program(&self.program, &args, CALL)
    }
    fn read_path(&self, path: String) -> Result<String, CoorError> {
        self.api(&[path])
    }
    fn runs(&self, workflow: &str, query: &str) -> String {
        format!(
            "repos/{}/actions/workflows/{workflow}/runs?{query}",
            self.repo
        )
    }
}

impl GitHub for GhCli {
    fn last_green(&self) -> Result<Option<String>, CoorError> {
        let query = format!("branch={}&event=push&status=success&per_page=1", self.base);
        parse_first_head(&self.read_path(self.runs(&self.post_merge, &query))?)
    }
    fn red_at(&self, sha: &str) -> Result<bool, CoorError> {
        parse_first_head(&self.read_path(self.runs(&self.post_merge, &red_query(sha)))?)
            .map(|head| head.as_deref() == Some(sha))
    }
    fn commits(&self, good: &str, bad: &str) -> Result<Vec<Commit>, CoorError> {
        parse_compare(&self.read_path(format!(
            "repos/{}/compare/{good}...{bad}?per_page={MAX_LINE}",
            self.repo
        ))?)
    }
    fn gate(&self, sha: &str) -> Result<Option<GateRun>, CoorError> {
        let query = format!("event=workflow_dispatch&branch={}&per_page=100", self.base);
        parse_gate(&self.read_path(self.runs(&self.workflow, &query))?, sha)
    }
    fn dispatch(&self, sha: &str) -> Result<(), CoorError> {
        let path = format!(
            "repos/{}/actions/workflows/{}/dispatches",
            self.repo, self.workflow
        );
        let words = [
            "-X",
            "POST",
            &path,
            "-f",
            &format!("ref={}", self.base),
            "-f",
            &format!("inputs[ref]={sha}"),
        ];
        self.api(&words.map(str::to_string)).map(|_| ())
    }
    fn pr_of(&self, sha: &str) -> Result<Option<MergedPr>, CoorError> {
        parse_pr(
            &self.read_path(format!("repos/{}/commits/{sha}/pulls", self.repo))?,
            sha,
        )
    }
    fn has_comment(&self, pr: u64, marker: &str) -> Result<bool, CoorError> {
        let path = format!("repos/{}/issues/{pr}/comments?per_page=100", self.repo);
        let each = ".[] | {association: .author_association, type: .user.type, body}";
        let words = ["--paginate", "--jq", each, &path];
        has_marker(&self.api(&words.map(str::to_string))?, marker)
    }
    fn comment(&self, pr: u64, body: &str) -> Result<(), CoorError> {
        let path = format!("repos/{}/issues/{pr}/comments", self.repo);
        let words = ["-X", "POST", &path, "-f", &format!("body={body}")];
        self.api(&words.map(str::to_string)).map(|_| ())
    }
}

/// The real broker: the queue route and the message route of the channel.
struct Channel<'a>(&'a Client);

impl Broker for Channel<'_> {
    fn list(&self) -> Result<Value, CoorError> {
        self.0
            .post_json("queue", &serde_json::json!({"op": "list", "kind": "merge"}))
    }
    fn post(&self, to: &str, body: &str, nonce: &str) -> Result<(), CoorError> {
        self.0.post_message(to, body, nonce, false).map(|_| ())
    }
}

/// Run `coor queue merge bisect`. The answer is the report text.
pub fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let parsed = parse(args)?;
    if parsed.help {
        return Ok(format!("{USAGE}\n{SETTINGS_USAGE}"));
    }
    let settings = settings::load(&parsed.overrides, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let repo = parsed
        .repo
        .as_ref()
        .unwrap_or(&settings.channel)
        .as_str()
        .to_string();
    let gh = GhCli {
        program: env(ENV_GH)
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| "gh".into()),
        repo,
        base: parsed.base.clone(),
        post_merge: parsed
            .post_merge
            .clone()
            .unwrap_or_else(|| parsed.workflow.clone()),
        workflow: parsed.workflow.clone(),
    };
    let client = Client::new(&settings.endpoint, &settings.channel, &token);
    let plan = Plan {
        base: parsed.base,
        good: parsed.good,
        bad: parsed.bad,
        poll: parsed.poll,
        timeout: parsed.timeout,
    };
    let out = bisect(&plan, &gh, &Channel(&client), &std::thread::sleep)?;
    Ok(token.scrub(&out))
}
