//! The live check of the chosen PR before `coor digest --help-wanted --take` leases it (NeoTech/agent-swarm#634): one read of the PR at GitHub, never from the cache; GitHub CLI manual (`gh pr view --json`), GitHub GraphQL API docs.

use serde_json::Value;

use crate::digest::{bad, words, Gh};
use crate::digest_eval::Pr;
use crate::digest_github::{parse_prs, LIST_FIELDS, LIST_LIMIT};
use crate::digest_graph as graph;
use crate::digest_session::Session;
use crate::error::CoorError;

/// The fields of the check. crate::digest_session answers this read.
pub(crate) const LIVE_FIELDS: &str = "number,title,author,isDraft,headRefOid,headRefName,mergeable,labels,createdAt,updatedAt,body,statusCheckRollup,closingIssuesReferences,state";

/// True when the PR at GitHub is still the one that the list was made of:
/// open, with the same head, labels, text, merge and CI state and the same
/// last update. An error means that it was not checked: do not take it.
pub(crate) fn unchanged(repo: &str, pr: &Pr, gh: Gh<'_>) -> Result<bool, CoorError> {
    let number = pr.number.to_string();
    let text = gh(&words(&[
        "pr",
        "view",
        &number,
        "--repo",
        repo,
        "--json",
        LIVE_FIELDS,
    ]))?;
    let item: Value =
        serde_json::from_str(&text).map_err(|_| bad(&format!("no PR #{}", pr.number)))?;
    // A PR that is not in the open list any more.
    if item.is_null() || !matches!(item["state"].as_str(), None | Some("OPEN")) {
        return Ok(false);
    }
    let now = parse_prs(&Value::Array(vec![item]).to_string(), repo)?
        .pop()
        .ok_or_else(|| bad(&format!("no PR #{}", pr.number)))?;
    let labels = |pr: &Pr| {
        let mut names = pr.labels.clone();
        names.sort();
        names
    };
    Ok(now.number == pr.number
        && now.head == pr.head
        && now.draft == pr.draft
        && now.mergeable == pr.mergeable
        && now.body == pr.body
        && now.linked == pr.linked
        && now.ci == pr.ci
        && now.updated_at == pr.updated_at
        && labels(&now) == labels(pr))
}

impl Session<'_> {
    /// The PR as GitHub has it now. The cache is written before this read: a
    /// take can follow it, and the caller must get its lease without a wait
    /// for GitHub.
    pub(crate) fn live(&self, number: u64) -> Result<String, CoorError> {
        self.finish();
        if self.plain() {
            // The same read that this program answered for the list.
            let limit = LIST_LIMIT.to_string();
            let list = self.pass(&words(&[
                "pr",
                "list",
                "--repo",
                self.repo(),
                "--state",
                "open",
                "--limit",
                &limit,
                "--json",
                LIST_FIELDS,
            ]))?;
            let prs: Vec<Value> = serde_json::from_str(&list).map_err(|_| bad("no PR list"))?;
            let found = prs.into_iter().find(|pr| pr["number"] == number);
            return Ok(found.unwrap_or(Value::Null).to_string());
        }
        let answer = self.graph(&graph::live_query(number), None)?;
        let item = graph::repository(&answer)
            .and_then(|repo| graph::numbered(&repo, number).map(|pr| pr.map(graph::list_item)));
        match item {
            Some(Some(Some(item))) => Ok(item.to_string()),
            Some(None) => Ok(Value::Null.to_string()),
            _ => Err(bad(&format!("no PR #{number}"))),
        }
    }
}
