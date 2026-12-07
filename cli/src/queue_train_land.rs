//! The `land` and `done` steps of `coor queue merge train` (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md section 8, steps 5 and 6): the GitHub CLI and git as child processes, then one broker queue operation.
use std::time::Duration;

use crate::error::CoorError;
use crate::queue_parse::is_sha;
use serde_json::{json, Map, Value};

/// The tries to read the merge commit of a landed PR, and the wait between them (section 8, step 5.5).
pub(crate) const MERGE_COMMIT_TRIES: usize = 5;
pub(crate) const MERGE_COMMIT_WAIT: Duration = Duration::from_secs(10);

/// Run a program with arguments; the answer is its standard output.
pub(crate) type RunTool<'a> = dyn Fn(&str, &[String]) -> Result<String, CoorError> + 'a;

/// The outside calls of `land` and `done`: a child process, a wait and a broker request.
pub(crate) struct Tools<'a> {
    pub run: &'a RunTool<'a>,
    pub sleep: &'a dyn Fn(Duration),
    pub post: &'a dyn Fn(&Value) -> Result<Value, CoorError>,
    /// The GitHub CLI program (`gh`, or the value of COOR_GH).
    pub gh: &'a str,
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// The commit that `git rev-parse --verify --quiet <spec>` names, or None.
fn rev(tools: &Tools, spec: &str) -> Option<String> {
    (tools.run)("git", &strings(&["rev-parse", "--verify", "--quiet", spec]))
        .ok()
        .map(|out| out.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// The train of `train` id on `base` from the broker `list` answer.
fn listed_train(tools: &Tools, base: &str, id: u64) -> Result<Value, CoorError> {
    let list = (tools.post)(&json!({"op": "list", "kind": "merge"}))?;
    list["trains"]
        .as_array()
        .and_then(|all| {
            all.iter()
                .find(|t| t["id"].as_u64() == Some(id) && t["base"].as_str() == Some(base))
        })
        .cloned()
        .ok_or_else(|| CoorError::Refused {
            status: 404,
            code: "not_found".into(),
            message: format!("no live train {id} on {base}"),
        })
}

/// Read the merge commit of PR `pr` with the GitHub CLI: up to MERGE_COMMIT_TRIES tries (section 8, step 5.5).
fn merge_commit(tools: &Tools, pr: u64, repo: Option<&str>) -> Result<Option<String>, CoorError> {
    let mut args = strings(&["pr", "view", &pr.to_string(), "--json", "mergeCommit"]);
    if let Some(repo) = repo {
        args.extend(strings(&["--repo", repo]));
    }
    for attempt in 0..MERGE_COMMIT_TRIES {
        let out = (tools.run)(tools.gh, &args)?;
        let value: Value = serde_json::from_str(&out)
            .map_err(|_| CoorError::Protocol("gh pr view gave no JSON".into()))?;
        if let Some(oid) = value["mergeCommit"]["oid"].as_str().filter(|s| is_sha(s)) {
            return Ok(Some(oid.to_string()));
        }
        if attempt + 1 < MERGE_COMMIT_TRIES {
            (tools.sleep)(MERGE_COMMIT_WAIT);
        }
    }
    Ok(None)
}

/// True when the merge commit `main_head` has the train base as first parent and the PR head as second parent.
pub(crate) fn parents_match(tools: &Tools, main_head: &str, base_head: &str, head: &str) -> bool {
    rev(tools, &format!("{main_head}^1")).as_deref() == Some(base_head)
        && rev(tools, &format!("{main_head}^2")).as_deref() == Some(head)
}

/// `land`: read the merge commit, check its parents, and send `train_land` (or `train_stop`).
pub(crate) fn land(
    body: &Map<String, Value>,
    repo: Option<&str>,
    tools: &Tools,
) -> Result<Value, CoorError> {
    let text = |k: &str| {
        body.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let (base, head) = (text("base"), text("head"));
    let id = body
        .get("train")
        .and_then(Value::as_u64)
        .unwrap_or_default();
    let pr = body.get("pr").and_then(Value::as_u64).unwrap_or_default();
    let train = listed_train(tools, &base, id)?;
    let base_head = train["base_head"]
        .as_str()
        .filter(|s| is_sha(s))
        .ok_or_else(|| CoorError::Protocol("the train has no base_head yet".into()))?
        .to_string();
    let Some(main_head) = merge_commit(tools, pr, repo)? else {
        let reason = format!("merge commit unknown: #{pr}");
        let mut stop = json!({"op": "train_stop", "kind": "merge", "base": base, "train": id, "reason": reason});
        stop["lease_id"] = json!(text("lease_id"));
        (tools.post)(&stop)?;
        return Err(CoorError::Protocol(format!(
            "GitHub gave no merge commit of #{pr}: the train was stopped ({reason})"
        )));
    };
    (tools.run)("git", &strings(&["fetch", "--quiet", "origin"]))?;
    if rev(tools, &format!("{main_head}^{{commit}}")).is_none() {
        return Err(CoorError::Protocol(format!(
            "the merge commit {main_head} of #{pr} is not in the local clone after git fetch"
        )));
    }
    let mut land = Value::Object(body.clone());
    land["main_head"] = json!(main_head);
    if !parents_match(tools, &main_head, &base_head, &head) {
        land["base_moved"] = json!(true);
    }
    (tools.post)(&land)
}

/// `done`: compare the landed tree with the tested tree and send `train_done`.
pub(crate) fn done(
    body: &Map<String, Value>,
    candidate: &str,
    tools: &Tools,
) -> Result<Value, CoorError> {
    let main_head = body
        .get("main_head")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let tree = |c: &str| rev(tools, &format!("{c}^{{tree}}"));
    let (landed, tested) = (tree(main_head), tree(candidate));
    let (Some(landed), Some(tested)) = (landed, tested) else {
        return Err(CoorError::Protocol(
            "the landed or the candidate commit is not in the local clone: run git fetch".into(),
        ));
    };
    let mut done = Value::Object(body.clone());
    done["tree_match"] = json!(landed == tested);
    (tools.post)(&done)
}

#[cfg(test)]
#[path = "queue_train_land_tests.rs"]
mod tests;
