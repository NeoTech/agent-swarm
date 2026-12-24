//! The GraphQL queries of `coor digest` (NeoTech/agent-swarm#634) and their answers in the form of the GitHub CLI and REST reads that they replace; GitHub GraphQL API docs (`pullRequests`, `issueOrPullRequest`), GitHub CLI manual (`gh pr list --json`).

use std::collections::BTreeMap;

use serde_json::{json, Value};

/// One line for each comment or review (crate::digest_github `parse_notes`).
pub(crate) const NOTES_JQ: &str = ".[] | {a: (.user.login // \"\"), b: (.body // \"\"), u: .html_url, s: (.state // \"\"), t: (.submitted_at // .created_at // \"\")}";
/// One line for each commit: its time.
pub(crate) const COMMIT_TIMES_JQ: &str =
    ".[] | (.commit.committer.date // .commit.author.date // \"\")";

/// The fields of one open PR. The last two lines are the probe: an edit of a
/// comment or the end of a review shows there also when it does not move
/// `updatedAt`.
const PR: &str = "number title state isDraft headRefOid headRefName baseRefName mergeable createdAt updatedAt body
author{__typename login} labels(first:100){nodes{name}} files(first:100){nodes{path}}
closingIssuesReferences(first:100){nodes{number repository{name owner{login}}}}
commits(last:1){nodes{commit{statusCheckRollup{contexts(first:100){nodes{__typename
... on CheckRun{name status conclusion startedAt completedAt detailsUrl}
... on StatusContext{context state createdAt targetUrl}}}}}}}
talk:comments(last:100){totalCount nodes{lastEditedAt}}
judged:reviews(last:100){totalCount nodes{lastEditedAt state}}";

/// The comments, the reviews and the commits of one PR.
const TALK: &str = "number author{login} editor{login}
comments(first:100){pageInfo{hasNextPage} nodes{url body createdAt author{__typename login} editor{login}}}
reviews(first:100){pageInfo{hasNextPage} nodes{url body state submittedAt author{__typename login} editor{login}}}
commits(first:100){pageInfo{hasNextPage} nodes{commit{message committedDate authoredDate}}}";

const REPO: &str = "query($owner:String!,$name:String!){repository(owner:$owner,name:$name){";

/// One page of the open PRs, in the order of `gh pr list`.
pub fn list_query(size: usize) -> String {
    format!(
        "query($owner:String!,$name:String!,$after:String){{repository(owner:$owner,name:$name){{pullRequests(states:OPEN,first:{size},after:$after,orderBy:{{field:CREATED_AT,direction:DESC}}){{pageInfo{{hasNextPage endCursor}} nodes{{{PR}}}}}}}}}"
    )
}

fn aliases(numbers: &[u64], field: &str, body: &str) -> String {
    let parts: Vec<String> = numbers
        .iter()
        .map(|n| format!("n{n}:{field}(number:{n}){{{body}}}"))
        .collect();
    format!("{REPO}{}}}}}", parts.join(" "))
}

/// The same fields for one PR, open or not.
pub fn live_query(number: u64) -> String {
    aliases(&[number], "pullRequest", PR)
}

pub fn talk_query(numbers: &[u64]) -> String {
    aliases(numbers, "pullRequest", TALK)
}

/// The head and the base of each PR.
pub fn heads_query(numbers: &[u64]) -> String {
    aliases(numbers, "pullRequest", "headRefOid baseRefName")
}

/// The labels of each issue. `gh issue view` answers for a PR too.
pub fn issues_query(numbers: &[u64]) -> String {
    let fields = "number state url labels(first:100){nodes{name}}";
    let body = format!("... on Issue{{{fields}}} ... on PullRequest{{{fields}}}");
    aliases(numbers, "issueOrPullRequest", &body)
}

/// The `repository` of an answer. `None`: the answer has an error other
/// than a number that is not there, or no data.
pub fn repository(text: &str) -> Option<Value> {
    let answer: Value = serde_json::from_str(text.trim()).ok()?;
    let errors = answer["errors"].as_array().cloned().unwrap_or_default();
    if errors.iter().any(|e| e["type"] != "NOT_FOUND") {
        return None;
    }
    let repo = answer["data"]["repository"].clone();
    repo.is_object().then_some(repo)
}

/// The item of a number. `Some(None)`: GitHub does not have the number.
pub fn numbered(repo: &Value, number: u64) -> Option<Option<&Value>> {
    let alias = format!("n{number}");
    let item = repo.get(&alias)?;
    Some(item.is_object().then_some(item))
}

fn nodes(list: &Value) -> Vec<Value> {
    list["nodes"].as_array().cloned().unwrap_or_default()
}

/// The login as `gh pr list --json author` gives it: `app/` before the
/// login of an account that is not a user.
fn list_login(author: &Value) -> String {
    let login = author["login"].as_str().unwrap_or("");
    if author["__typename"] == "User" {
        login.to_string()
    } else {
        format!("app/{login}")
    }
}

/// The login as REST gives it: `[bot]` after the login of an app, and
/// `ghost` for an account that was deleted.
fn rest_login(author: &Value) -> String {
    match (author["login"].as_str(), author["__typename"].as_str()) {
        (Some(login), Some("Bot")) => format!("{login}[bot]"),
        (Some(login), _) => login.to_string(),
        (None, _) => "ghost".into(),
    }
}

/// One PR of [`list_query`] in the form of `gh pr list --json`, with the
/// probe. `None`: a field that the rules need is not there.
pub fn list_item(node: &Value) -> Option<Value> {
    let mut item = json!({});
    node["number"].as_u64()?;
    for key in ["headRefOid", "updatedAt", "state", "baseRefName"] {
        node[key].as_str().filter(|text| !text.is_empty())?;
    }
    for key in [
        "number",
        "title",
        "state",
        "isDraft",
        "headRefOid",
        "headRefName",
        "baseRefName",
        "mergeable",
        "createdAt",
        "updatedAt",
        "body",
    ] {
        item[key] = node[key].clone();
    }
    let commit = &node["commits"]["nodes"][0]["commit"];
    let checks: Vec<Value> = nodes(&commit["statusCheckRollup"]["contexts"])
        .into_iter()
        .map(|mut check| {
            if check["__typename"] == "StatusContext" {
                check["startedAt"] = check["createdAt"].take();
            }
            check
        })
        .collect();
    item["author"] = json!({"login": list_login(&node["author"])});
    item["labels"] = json!(nodes(&node["labels"]));
    item["files"] = json!(nodes(&node["files"]));
    item["statusCheckRollup"] = json!(checks);
    item["closingIssuesReferences"] = json!(nodes(&node["closingIssuesReferences"]));
    item["probe"] = json!([node["talk"], node["judged"]]);
    Some(item)
}

/// One page of the list: the PRs and the cursor of the next page.
pub fn list_page(text: &str) -> Option<(Vec<Value>, Option<String>)> {
    let repo = repository(text)?;
    let list = &repo["pullRequests"];
    let items: Option<Vec<Value>> = list["nodes"].as_array()?.iter().map(list_item).collect();
    let next = if list["pageInfo"]["hasNextPage"].as_bool()? {
        Some(list["pageInfo"]["endCursor"].as_str()?.to_string())
    } else {
        None
    };
    Some((items?, next))
}

/// The reads of one PR that [`talk_query`] answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Talk {
    Comments,
    Reviews,
    CommentEdits,
    ReviewEdits,
    CommitTimes,
    CommitMessages,
}

/// The whole list, or `None` when it has a second page: the caller then
/// uses the paged read.
fn whole(list: &Value) -> Option<Vec<Value>> {
    let last = !list["pageInfo"]["hasNextPage"].as_bool()?;
    list["nodes"].as_array().filter(|_| last).cloned()
}

fn lines(items: impl Iterator<Item = Value>) -> String {
    items.map(|item| format!("{item}\n")).collect()
}

/// The lines that the paged reads of one PR give (`NOTES_JQ`, the editor
/// lines of `read_edits`, the commit times and messages).
pub fn talk_answers(pr: &Value) -> BTreeMap<Talk, String> {
    let mut out = BTreeMap::new();
    let text = |value: &Value| value.as_str().unwrap_or("").to_string();
    for (list, notes, edits, time) in [
        ("comments", Talk::Comments, Talk::CommentEdits, "createdAt"),
        ("reviews", Talk::Reviews, Talk::ReviewEdits, "submittedAt"),
    ] {
        let Some(items) = whole(&pr[list]) else {
            continue;
        };
        let note = items.iter().map(|item| {
            json!({"a": rest_login(&item["author"]), "b": text(&item["body"]),
                "u": item["url"], "s": text(&item["state"]), "t": text(&item[time])})
        });
        out.insert(notes, lines(note));
        let edit = |url: &Value, item: &Value| {
            json!({"u": url, "a": text(&item["author"]["login"]),
                "e": text(&item["editor"]["login"])})
        };
        let body = std::iter::once(edit(&json!("body"), pr));
        let each = items.iter().map(|item| edit(&item["url"], item));
        out.insert(edits, lines(body.chain(each)));
    }
    if let Some(commits) = whole(&pr["commits"]) {
        let each = |f: &dyn Fn(&Value) -> String| -> String {
            commits
                .iter()
                .map(|item| format!("{}\n", f(&item["commit"])))
                .collect()
        };
        let times = each(&|commit| {
            let time = text(&commit["committedDate"]);
            if time.is_empty() {
                text(&commit["authoredDate"])
            } else {
                time
            }
        });
        out.insert(Talk::CommitTimes, times);
        out.insert(
            Talk::CommitMessages,
            each(&|commit| text(&commit["message"])),
        );
    }
    out
}

#[cfg(test)]
#[path = "digest_graph_tests.rs"]
mod tests;
