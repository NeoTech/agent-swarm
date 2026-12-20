//! The GitHub reads of `coor digest --riders` (NeoTech/agent-swarm#535): the file list with the old path of each renamed file, the label events, the editors, the workflow runs, the parents and the red-main issues of each PR; GitHub CLI manual (`gh api`, `gh api graphql --paginate`, `gh pr view`, `gh issue list`) and the GitHub REST and GraphQL API docs (issue events, workflow runs, `editor`).

use serde_json::Value;

use crate::digest::{bad, words, Gh};
use crate::digest_eval::{self, DiffCheck, Note, Pr};
use crate::digest_github as github;
use crate::digest_riders_eval::{Ctx, Edits, Facts, LabelEvent};
use crate::digest_riders_text::{run_ids, stacked_parents, GateRun};
use crate::error::CoorError;
use crate::pick_issue::parse_time;

/// At most this many workflow runs are read for one PR, the newest names.
const RUNS_LIMIT: usize = 8;
const EVENTS_JQ: &str = ".[] | select(.event == \"labeled\" or .event == \"unlabeled\") | {e: .event, l: (.label.name // \"\"), a: (.actor.login // \"\"), t: (.created_at // \"\")}";
const RUN_JQ: &str = "{p: (.path // \"\"), t: (.display_title // \"\"), s: (.status // \"\"), c: (.conclusion // \"\"), b: (.head_branch // \"\"), e: (.event // \"\")}";
/// GitHub lists at most this many files of one PR ("List pull requests
/// files", GitHub REST API docs). A list of this length can be cut.
const FILES_MAX: usize = 3000;
const FILES_JQ: &str = ".[] | {f: (.filename // \"\"), p: (.previous_filename // \"\")}";

fn lines(text: &str, what: &str) -> Result<Vec<Value>, CoorError> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).map_err(|_| bad(what)))
        .collect()
}

pub(crate) fn text_of(item: &Value, key: &str) -> String {
    item[key].as_str().unwrap_or("").to_string()
}

/// Read the JSON lines `{"e": event, "l": label, "a": actor, "t": time}`.
pub fn parse_events(text: &str) -> Result<Vec<LabelEvent>, CoorError> {
    let mut events = Vec::new();
    for item in lines(text, "a bad label event line")? {
        let added = match item["e"].as_str() {
            Some("labeled") => true,
            Some("unlabeled") => false,
            _ => return Err(bad("a label event of an unknown kind")),
        };
        let at =
            parse_time(&text_of(&item, "t")).ok_or_else(|| bad("a label event with no time"))?;
        events.push(LabelEvent {
            label: text_of(&item, "l"),
            added,
            actor: text_of(&item, "a"),
            at,
        });
    }
    events.sort_by_key(|event| event.at);
    Ok(events)
}

/// Read the JSON lines `{"u": link, "a": author, "e": editor}`. The line
/// with the link `body` is the PR body; without it the answer is not whole.
pub fn parse_edits(text: &str) -> Result<Edits, CoorError> {
    let mut edits = Edits::default();
    let mut body = false;
    for item in lines(text, "a bad editor line")? {
        let (url, author, editor) = (
            text_of(&item, "u"),
            text_of(&item, "a"),
            text_of(&item, "e"),
        );
        let by_other = !editor.is_empty() && !digest_eval::same_login(&editor, &author);
        if url == "body" {
            body = true;
            edits.body_by_other |= by_other;
        } else if !url.is_empty() {
            if by_other {
                edits.by_other.insert(url.clone());
            }
            edits.known.insert(url);
        }
    }
    if !body {
        return Err(bad("no editor of the PR body"));
    }
    Ok(edits)
}

/// The author and the last editor of the PR body, of each comment and of
/// each review (GraphQL `editor`; the REST answers do not have it).
fn read_edits(repo: &str, number: u64, gh: Gh<'_>) -> Result<Edits, CoorError> {
    let (owner, name) = repo
        .split_once('/')
        .ok_or_else(|| bad("no repository name"))?;
    let mut text = String::new();
    for list in ["comments", "reviews"] {
        let query = format!(
            "query($owner:String!,$name:String!,$number:Int!,$endCursor:String){{repository(owner:$owner,name:$name){{pullRequest(number:$number){{author{{login}} editor{{login}} {list}(first:100,after:$endCursor){{pageInfo{{hasNextPage endCursor}} nodes{{url author{{login}} editor{{login}}}}}}}}}}}}"
        );
        let jq = format!(
            ".data.repository.pullRequest | ({{u: \"body\", a: (.author.login // \"\"), e: (.editor.login // \"\")}}, (.{list}.nodes[] | {{u: .url, a: (.author.login // \"\"), e: (.editor.login // \"\")}}))"
        );
        text.push_str(&gh(&words(&[
            "api",
            "graphql",
            "--paginate",
            "-f",
            &format!("owner={owner}"),
            "-f",
            &format!("name={name}"),
            "-F",
            &format!("number={number}"),
            "-f",
            &format!("query={query}"),
            "--jq",
            &jq,
        ]))?);
        text.push('\n');
    }
    parse_edits(&text)
}

/// Read one JSON line `{"p": workflow file, "t": title, "s": status, "c":
/// conclusion, "b": head branch, "e": event}` of a workflow run.
pub fn parse_run(text: &str) -> Option<GateRun> {
    let item: Value = serde_json::from_str(text.trim()).ok()?;
    item.is_object().then(|| GateRun {
        path: text_of(&item, "p"),
        title: text_of(&item, "t"),
        status: text_of(&item, "s"),
        conclusion: text_of(&item, "c"),
        branch: text_of(&item, "b"),
        event: text_of(&item, "e"),
    })
}

fn read_run(repo: &str, id: u64, gh: Gh<'_>) -> Option<GateRun> {
    let path = format!("repos/{repo}/actions/runs/{id}");
    parse_run(&gh(&words(&["api", &path, "--jq", RUN_JQ])).ok()?)
}

/// Read the JSON lines `{"f": path, "p": path before a rename}` of the
/// files of a PR: each path, and for a renamed file also its old path.
/// `None` when the list is not whole: a bad line, a file with no path, a
/// list of the length at which GitHub cuts it, or a path of `listed` (the
/// paths of the PR list) that is not in it.
pub fn parse_files(text: &str, listed: &[String]) -> Option<Vec<String>> {
    let items = lines(text, "a bad file line").ok()?;
    if items.len() >= FILES_MAX {
        return None;
    }
    let mut files = Vec::new();
    for item in &items {
        let (path, old) = (text_of(item, "f"), text_of(item, "p"));
        if path.is_empty() {
            return None;
        }
        files.push(path);
        if !old.is_empty() {
            files.push(old);
        }
    }
    let whole = listed.iter().all(|path| files.contains(path));
    whole.then_some(files)
}

/// The whole file list of a PR with the old path of each renamed file, from
/// `repos/<repo>/pulls/<n>/files` (a GET). `gh pr list` and `gh pr diff
/// --name-only` give only the new path of a renamed file.
fn read_files(repo: &str, pr: &Pr, gh: Gh<'_>) -> Option<Vec<String>> {
    let path = format!("repos/{repo}/pulls/{}/files?per_page=100", pr.number);
    let text = gh(&words(&["api", "--paginate", &path, "--jq", FILES_JQ])).ok()?;
    parse_files(&text, &pr.files)
}

/// The workflow runs that the PR body and the comments of collaborators
/// name, when no different account edited them, and `true` when a named run
/// could not be read (it is not in the list).
fn read_runs(
    pr: &Pr,
    notes: &[Note],
    edits: &Edits,
    ctx: &Ctx<'_>,
    repo: &str,
    gh: Gh<'_>,
) -> (Vec<GateRun>, bool) {
    let mut ids = Vec::new();
    if !edits.body_by_other {
        ids.extend(run_ids(&pr.body, repo));
    }
    for note in notes {
        if edits.clean(&note.url) && ctx.collaborator(&note.author) {
            ids.extend(run_ids(&note.body, repo));
        }
    }
    let mut newest: Vec<u64> = Vec::new();
    for id in ids.into_iter().rev() {
        if !newest.contains(&id) && newest.len() < RUNS_LIMIT {
            newest.push(id);
        }
    }
    let read: Vec<Option<GateRun>> = newest
        .into_iter()
        .map(|id| read_run(repo, id, gh))
        .collect();
    let unread = read.iter().any(Option::is_none);
    (read.into_iter().flatten().collect(), unread)
}

/// One PR of the list, with what `parse_prs` does not keep.
#[derive(Debug, Clone)]
pub(crate) struct Listed {
    pub pr: Pr,
    pub state: String,
    pub base: String,
}

/// The open issues that say that the base is red, each with the text of
/// its comments.
pub(crate) fn read_red_main(
    repo: &str,
    title: &str,
    gh: Gh<'_>,
) -> Result<Vec<(u64, String)>, CoorError> {
    let search = format!("{title} in:title");
    let list = words(&[
        "issue",
        "list",
        "--repo",
        repo,
        "--state",
        "open",
        "--search",
        &search,
        "--limit",
        "20",
        "--json",
        "number,title",
    ]);
    let issues: Vec<Value> = serde_json::from_str(&gh(&list)?).map_err(|_| bad("no issue list"))?;
    let mut out = Vec::new();
    for issue in &issues {
        let named = text_of(issue, "title")
            .to_ascii_lowercase()
            .contains(&title.to_ascii_lowercase());
        let Some(number) = issue["number"].as_u64().filter(|_| named) else {
            continue;
        };
        let path = format!("repos/{repo}/issues/{number}/comments");
        let jq = ".[] | (.body // \"\")";
        out.push((
            number,
            gh(&words(&["api", "--paginate", &path, "--jq", jq]))?,
        ));
    }
    Ok(out)
}

/// True when a text names `#<number>` and no longer number.
pub(crate) fn names_pr(text: &str, number: u64) -> bool {
    let key = format!("#{number}");
    text.match_indices(&key).any(|(at, _)| {
        !text
            .get(at + key.len()..)
            .and_then(|rest| rest.chars().next())
            .is_some_and(|c| c.is_ascii_digit())
    })
}

/// The facts of a PR when nothing was read.
pub(crate) fn unread(listed: &Listed) -> Facts {
    Facts {
        pr: listed.pr.clone(),
        state: listed.state.clone(),
        base: listed.base.clone(),
        reasons: Vec::new(),
        files_read: false,
        notes: None,
        edits: None,
        events: None,
        runs: Vec::new(),
        runs_unread: false,
        p1_unread: false,
        parents: Vec::new(),
        stacked_unread: false,
        red_main: None,
    }
}

/// Each read of one PR, and the result of the word test on its diff. A
/// read that fails leaves its fact as "not read"; it does not stop the run.
pub(crate) fn read_one(
    listed: &Listed,
    red: &[(u64, String)],
    ctx: &Ctx<'_>,
    repo: &str,
    gh: Gh<'_>,
) -> (Facts, DiffCheck) {
    let mut facts = unread(listed);
    // The path checks read the new and the old path of each file. Without
    // the whole list the paths of the PR list stay, and condition 5 fails.
    if let Some(files) = read_files(repo, &listed.pr, gh) {
        facts.pr.files = files;
        facts.files_read = true;
    }
    let pr = &facts.pr.clone();
    let diff = if facts.files_read {
        github::diff_check(pr, ctx.rules, repo, gh)
    } else {
        DiffCheck::Failed
    };
    facts.notes = github::read_notes(repo, pr.number, gh).ok();
    facts.edits = read_edits(repo, pr.number, gh).ok();
    let path = format!("repos/{repo}/issues/{}/events", pr.number);
    facts.events = gh(&words(&["api", "--paginate", &path, "--jq", EVENTS_JQ]))
        .and_then(|text| parse_events(&text))
        .ok();
    if let (Some(notes), Some(edits)) = (&facts.notes, &facts.edits) {
        (facts.runs, facts.runs_unread) = read_runs(pr, notes, edits, ctx, repo, gh);
    }
    let marker = ctx.riders.stacked_marker.as_deref().unwrap_or("");
    let (parents, stacked_unread) = stacked_parents(&pr.body, marker);
    facts.stacked_unread = stacked_unread;
    facts.parents = parents
        .into_iter()
        .map(|parent| {
            let number = parent.to_string();
            let view = words(&[
                "pr", "view", &number, "--repo", repo, "--json", "state", "--jq", ".state",
            ]);
            let state = gh(&view).ok().map(|text| text.trim().to_string());
            (parent, state.filter(|state| !state.is_empty()))
        })
        .collect();
    facts.red_main = red
        .iter()
        .find(|(issue, text)| pr.linked.contains(issue) || names_pr(text, pr.number))
        .map(|(issue, _)| *issue);
    (facts, diff)
}
