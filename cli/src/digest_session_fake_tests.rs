//! A fake GitHub for the tests of crate::digest_session (NeoTech/agent-swarm#634): it answers the GitHub CLI calls of before #634 and the new ones from the same PRs, so that the two outputs can be compared; the forms are those of the GitHub REST and GraphQL API docs.

use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};

use crate::digest_graph::{list_item, talk_answers, Talk, COMMIT_TIMES_JQ};
use crate::digest_help_writer::COMMIT_MESSAGES_JQ;
use crate::digest_session::lock;
use crate::error::CoorError;
use crate::issue_source::Reply;
use crate::merge_audit::format_time;

/// 2026-12-24T12:00:00Z
pub const NOW: i64 = 1_798_113_600;
pub const REPO: &str = "NeoTech/Camcraft";
const REFUSED: &str = "{\"message\": \"API rate limit exceeded for user ID 1.\"}";

/// One comment or review: author, text, last edit.
#[derive(Clone)]
pub struct Note(pub &'static str, pub String, pub Option<i64>);

#[derive(Clone)]
pub struct FakePr {
    pub number: u64,
    pub head: String,
    pub updated: i64,
    pub labels: Vec<&'static str>,
    pub mergeable: &'static str,
    pub path: &'static str,
    pub comments: Vec<Note>,
    pub reviews: Vec<Note>,
}

pub type Hook = Box<dyn Fn(&World, &str) + Send + Sync>;

pub struct World {
    pub prs: Mutex<Vec<FakePr>>,
    /// Each start of the program, as one line.
    pub log: Mutex<Vec<String>>,
    pub now: AtomicI64,
    /// The number of requests that GitHub still answers.
    pub left: AtomicUsize,
    /// GitHub refuses each GraphQL query with this text.
    pub refuse: Mutex<Option<&'static str>>,
    pub hook: Mutex<Option<Hook>>,
}

pub fn head(number: u64, version: u64) -> String {
    format!("{:040x}", number * 1000 + version)
}

pub fn review(number: u64, version: u64, agent: &str) -> Note {
    let sha = head(number, version);
    Note(
        "mkinney",
        format!("<!-- pr-reviewer: {sha} -->\nAgent: {agent} · Codex\nFindings: 0 BLOCKER, 0 SHOULD-FIX, 0 NIT"),
        None,
    )
}

impl World {
    /// `count` open PRs of different kinds: a safety path, a safety word in
    /// the diff, a P1 issue, a conflict, and plain ones.
    pub fn new(count: u64) -> World {
        let prs = (1..=count).map(|number| FakePr {
            number,
            head: head(number, 0),
            updated: NOW - 9000 - number as i64,
            labels: if number.is_multiple_of(9) {
                vec!["P2"]
            } else {
                vec![]
            },
            mergeable: if number.is_multiple_of(7) {
                "CONFLICTING"
            } else {
                "MERGEABLE"
            },
            path: if number.is_multiple_of(4) {
                "crates/sim/src/a.rs"
            } else {
                "docs/a.md"
            },
            comments: vec![Note("dependabot", format!("comment on {number}"), None)],
            reviews: if number.is_multiple_of(2) {
                vec![review(number, 0, "r1")]
            } else {
                vec![]
            },
        });
        World {
            prs: Mutex::new(prs.collect()),
            log: Mutex::default(),
            now: AtomicI64::new(NOW),
            left: AtomicUsize::new(usize::MAX),
            refuse: Mutex::new(None),
            hook: Mutex::new(None),
        }
    }

    pub fn now(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }

    pub fn change(&self, number: u64, change: impl Fn(&mut FakePr)) {
        lock(&self.prs)
            .iter_mut()
            .filter(|pr| pr.number == number)
            .for_each(change);
    }

    /// The calls since the last read of the log.
    pub fn calls(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.log))
    }

    fn node(pr: &FakePr) -> Value {
        let n = pr.number;
        let probe = |notes: &[Note]| {
            let nodes: Vec<Value> = notes.iter().map(|x| json!({"lastEditedAt": x.2})).collect();
            json!({"totalCount": notes.len(), "nodes": nodes})
        };
        json!({
            "number": n, "title": format!("fix: pr {n}"), "state": "OPEN", "isDraft": n.is_multiple_of(11),
            "headRefOid": pr.head, "headRefName": format!("issue/{n}-a"), "baseRefName": "main",
            "mergeable": pr.mergeable, "createdAt": format_time(NOW - 100_000 - n as i64),
            "updatedAt": format_time(pr.updated),
            "body": format!("Agent: w{} · Claude\nFixes #{}", n % 5, 1000 + n),
            "author": {"__typename": "User", "login": "qsmits"},
            "labels": {"nodes": pr.labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>()},
            "files": {"nodes": [{"path": pr.path}]},
            "closingIssuesReferences": {"nodes": []},
            "commits": {"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": [
                {"__typename": "CheckRun", "name": "gate", "status": "COMPLETED", "conclusion": "SUCCESS"}
            ]}}}}]},
            "talk": probe(&pr.comments), "judged": probe(&pr.reviews),
        })
    }

    fn talk(pr: &FakePr, cut: bool) -> Value {
        let list = |notes: &[Note], kind: &str| {
            let nodes: Vec<Value> = notes.iter().enumerate().map(|(i, note)| json!({
                "url": format!("https://github.com/{REPO}/pull/{}#{kind}-{i}", pr.number),
                "author": {"__typename": if note.0 == "dependabot" { "Bot" } else { "User" }, "login": note.0},
                "editor": null, "body": note.1, "state": "COMMENTED",
                "createdAt": format_time(NOW - 8000), "submittedAt": format_time(NOW - 8000),
            })).collect();
            let more = cut && nodes.len() > 100;
            let shown = if more { &nodes[..100] } else { &nodes[..] };
            json!({"pageInfo": {"hasNextPage": more}, "nodes": shown})
        };
        json!({
            "number": pr.number, "author": {"login": "qsmits"}, "editor": null,
            "comments": list(&pr.comments, "issuecomment"),
            "reviews": list(&pr.reviews, "pullrequestreview"),
            "commits": {"pageInfo": {"hasNextPage": false}, "nodes": [{"commit": {
                "message": format!("fix: a\n\nAgent: w{} · Claude", pr.number % 5),
                "committedDate": format_time(NOW - 50_000), "authoredDate": null}}]},
        })
    }

    fn issue(n: u64) -> Value {
        if n > 1000 && n % 10 == 3 {
            return Value::Null;
        }
        let label = if n.is_multiple_of(5) { "P1" } else { "P3" };
        json!({"number": n, "state": if n.is_multiple_of(6) { "CLOSED" } else { "OPEN" },
            "url": format!("https://github.com/{REPO}/issues/{n}"), "labels": {"nodes": [{"name": label}]}})
    }

    fn graph_answer(&self, args: &[String]) -> Result<Value, String> {
        let field = |key: &str| args.iter().find_map(|a| a.strip_prefix(key)).unwrap_or("");
        let query = field("query=");
        let prs = lock(&self.prs).clone();
        let numbers: Vec<u64> = query
            .split("(number:")
            .skip(1)
            .filter_map(|rest| rest.split(')').next()?.parse().ok())
            .collect();
        let mut repo = json!({});
        let mut errors = vec![];
        if query.contains("pullRequests(states:OPEN") {
            let size: usize = query
                .split("first:")
                .nth(1)
                .and_then(|t| t.split(',').next())
                .and_then(|t| t.parse().ok())
                .ok_or("no page size")?;
            let from: usize = field("after=").parse().unwrap_or(0);
            let nodes: Vec<Value> = prs.iter().skip(from).take(size).map(World::node).collect();
            let end = from + nodes.len();
            repo["pullRequests"] = json!({"nodes": nodes,
                "pageInfo": {"hasNextPage": end < prs.len(), "endCursor": end.to_string()}});
        }
        for n in numbers {
            let pr = prs.iter().find(|pr| pr.number == n);
            let item = if query.contains("issueOrPullRequest") {
                World::issue(n)
            } else if query.contains("message") {
                pr.map_or(Value::Null, |pr| World::talk(pr, true))
            } else {
                pr.map_or(Value::Null, World::node)
            };
            if item.is_null() {
                errors.push(json!({"type": "NOT_FOUND", "path": ["repository", format!("n{n}")]}));
            }
            repo[format!("n{n}")] = item;
        }
        let mut answer = json!({"data": {"repository": repo}});
        if !errors.is_empty() {
            answer["errors"] = json!(errors);
        }
        Ok(answer)
    }

    /// The text of a REST path: whole (the old calls), before paging.
    fn rest(&self, path: &str, jq: &str) -> Result<String, String> {
        let tail = path.strip_prefix(&format!("repos/{REPO}/")).unwrap_or(path);
        let parts: Vec<&str> = tail.split(['/', '?']).collect();
        let number: u64 = parts.get(1).and_then(|n| n.parse().ok()).unwrap_or(0);
        let prs = lock(&self.prs).clone();
        let pr = prs.iter().find(|pr| pr.number == number);
        let talk = |kind: Talk| {
            let found = pr.and_then(|pr| talk_answers(&World::talk(pr, false)).remove(&kind));
            found.ok_or_else(|| "HTTP 404".to_string())
        };
        match parts.as_slice() {
            ["contents", ..] => Err("HTTP 404".into()),
            ["collaborators", ..] => Ok("mkinney\nqsmits\nNeoTech\n".into()),
            ["issues", _, "comments", ..] => talk(Talk::Comments),
            ["pulls", _, "reviews", ..] => talk(Talk::Reviews),
            ["pulls", _, "commits", ..] if jq == COMMIT_TIMES_JQ => talk(Talk::CommitTimes),
            ["pulls", _, "commits", ..] if jq == COMMIT_MESSAGES_JQ => talk(Talk::CommitMessages),
            ["issues", _, "events", ..] => Ok(String::new()),
            ["pulls", _, "files", ..] => Ok(pr
                .map(|pr| format!("{}\n", json!({"f": pr.path, "p": ""})))
                .unwrap_or_default()),
            ["pulls", _] => {
                let word = if number % 5 == 1 { "collision" } else { "text" };
                let path = pr.map_or("", |pr| pr.path);
                Ok(format!(
                    "diff --git a/{path} b/{path}\n+++ b/{path}\n+{word}\n"
                ))
            }
            _ => Err(format!("HTTP 404 for {path}")),
        }
    }

    fn old(&self, args: &[&str]) -> Result<String, String> {
        let prs = lock(&self.prs).clone();
        match args {
            ["pr", "list", ..] => Ok(json!(prs
                .iter()
                .filter_map(|pr| list_item(&World::node(pr)))
                .collect::<Vec<_>>())
            .to_string()),
            ["issue", "list", .., "--json", "number,labels"] => {
                let open = (900..1200)
                    .map(World::issue)
                    .filter(|i| i["state"] == "OPEN");
                let open =
                    open.map(|i| json!({"number": i["number"], "labels": i["labels"]["nodes"]}));
                Ok(json!(open.collect::<Vec<_>>()).to_string())
            }
            ["issue", "list", ..] => Ok("[]".into()),
            ["issue", "view", n, ..] => {
                let mut item = World::issue(n.parse().unwrap_or(0));
                item["labels"] = item["labels"]["nodes"].take();
                item["state"]
                    .is_string()
                    .then(|| item.to_string())
                    .ok_or_else(|| "not found".into())
            }
            ["pr", "diff", n, ..] => self.rest(&format!("pulls/{n}"), ""),
            ["api", "graphql", "--paginate", rest @ ..] => {
                let n = rest
                    .iter()
                    .find_map(|a| a.strip_prefix("number=")?.parse::<u64>().ok());
                let pr = prs.iter().find(|pr| Some(pr.number) == n).ok_or("no PR")?;
                let reviews = rest.iter().any(|a| a.contains(" reviews(first"));
                let kind = if reviews {
                    Talk::ReviewEdits
                } else {
                    Talk::CommentEdits
                };
                talk_answers(&World::talk(pr, false))
                    .remove(&kind)
                    .ok_or_else(|| "no edits".into())
            }
            ["api", "--paginate", path, "--jq", jq] => self.rest(path, jq),
            ["api", "-H", _, path] => self.rest(path, ""),
            ["api", "user", ..] => Ok("qsmits\n".into()),
            _ => Err(format!("unknown call {args:?}")),
        }
    }

    /// The program: one start with these arguments.
    pub fn raw(&self, args: &[String]) -> Result<Reply, CoorError> {
        let line = args.join(" ");
        lock(&self.log).push(line.clone());
        let hook = lock(&self.hook).take();
        if let Some(hook) = hook {
            hook(self, &line);
            lock(&self.hook).get_or_insert(hook);
        }
        let failed = |text: String, err: &str| Reply {
            text,
            failed: Some(CoorError::Transport(format!("exit status: 1: gh: {err}"))),
        };
        // Two threads cannot both get the last request.
        let empty = {
            let _one = lock(&self.log);
            let left = self.left.load(Ordering::SeqCst);
            self.left.store(left.saturating_sub(1), Ordering::SeqCst);
            left == 0
        };
        if empty {
            let reset = self.now() + 700;
            let head = format!("HTTP/2.0 403 Forbidden\r\nX-Ratelimit-Limit: 5000\r\nX-Ratelimit-Remaining: 0\r\nX-Ratelimit-Reset: {reset}\r\nX-Ratelimit-Resource: graphql\r\n\r\n{REFUSED}");
            return Ok(failed(
                head,
                "API rate limit exceeded for user ID 1. (HTTP 403)",
            ));
        }
        let list: Vec<&str> = args.iter().map(String::as_str).collect();
        if list.get(..2) != Some(&["api", "--include"]) {
            return Ok(match self.old(&list) {
                Ok(text) => Reply { text, failed: None },
                Err(err) => failed(String::new(), &err),
            });
        }
        if list.get(2) == Some(&"graphql") {
            if lock(&self.refuse).is_some_and(|text| line.contains(text)) {
                return Ok(failed(String::new(), "HTTP 502"));
            }
            let answer = self.graph_answer(args).map_err(CoorError::Io)?;
            let text = format!("HTTP/2.0 200 OK\r\nX-Ratelimit-Remaining: 4000\r\n\r\n{answer}");
            let bad = answer["errors"].is_array();
            return Ok(if bad {
                failed(text, "Could not resolve")
            } else {
                Reply { text, failed: None }
            });
        }
        let url = list
            .iter()
            .find(|a| a.contains("repos/"))
            .copied()
            .unwrap_or("");
        let jq = list
            .iter()
            .skip_while(|a| **a != "--jq")
            .nth(1)
            .copied()
            .unwrap_or("");
        let path = url.trim_start_matches("https://api.github.com/");
        Ok(match self.rest(path, jq) {
            Err(err) => failed("HTTP/2.0 404 Not Found\r\n\r\n{}".into(), &err),
            Ok(text) if jq.is_empty() => Reply {
                text: format!("HTTP/2.0 200 OK\r\n\r\n{text}"),
                failed: None,
            },
            Ok(text) => {
                let page: usize = path
                    .split("&page=")
                    .nth(1)
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(1);
                let lines: Vec<&str> = text.split_inclusive('\n').collect();
                let shown: String = lines
                    .iter()
                    .skip((page - 1) * 100)
                    .take(100)
                    .copied()
                    .collect();
                let base = path.split("&page=").next().unwrap_or("");
                let link = if lines.len() > page * 100 {
                    format!(
                        "Link: <https://api.github.com/{base}&page={}>; rel=\"next\"\r\n",
                        page + 1
                    )
                } else {
                    String::new()
                };
                Reply {
                    text: format!("HTTP/2.0 200 OK\r\n{link}\r\n{shown}"),
                    failed: None,
                }
            }
        })
    }
}
