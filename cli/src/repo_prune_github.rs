//! The GitHub calls of `coor repo prune` and `restore` (NeoTech/agent-swarm#530): the branches of a fork with the PRs that each one is the head of, and a ref update that GitHub does only when the branch is at the expected commit; GitHub GraphQL API (`Ref.associatedPullRequests`, `Ref.rules`, `updateRefs` with `beforeOid`) through `gh api graphql`.

use std::collections::HashMap;

use serde_json::Value;

use crate::digest::{bad, words, Gh};
use crate::error::CoorError;
use crate::pick_issue::parse_time;

/// The commit id that means "no branch" in a ref update.
pub const NO_COMMIT: &str = "0000000000000000000000000000000000000000";
/// The limit of `gh pr list`. A list of this size can be cut.
const LIST_LIMIT: usize = 1000;

/// The fields of one branch, for the two queries.
const REF_FIELDS: &str = "name target { oid } branchProtectionRule { pattern } rules(first: 1) { totalCount } associatedPullRequests(first: 50, orderBy: {field: CREATED_AT, direction: DESC}) { totalCount nodes { number state closedAt headRefOid headRefName headRepository { nameWithOwner } } }";
const REPO_FIELDS: &str = "id nameWithOwner isFork defaultBranchRef { name }";

/// One PR that has the branch as its head, in the fork or in another repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pr {
    pub number: u64,
    /// `OPEN`, `MERGED` or `CLOSED`.
    pub state: String,
    pub closed_at: Option<i64>,
    /// The last head of the PR.
    pub head: String,
    /// True when the answer names this branch of this fork as the head.
    pub from_branch: bool,
}

/// One branch of the fork.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub tip: String,
    /// A branch protection rule of GitHub matches the name.
    pub protected: bool,
    /// A rule of an active repository or organization ruleset applies to it.
    pub in_ruleset: bool,
    /// An open PR in the fork has the branch as its base.
    pub is_base: bool,
    /// The PRs, newest first.
    pub prs: Vec<Pr>,
    /// GitHub has more PRs of the branch than the answer holds.
    pub cut: bool,
}

/// The fork and what GitHub says about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fork {
    /// The node id, for a ref update.
    pub id: String,
    pub default_branch: String,
    pub branches: Vec<Branch>,
    /// The list of open PRs can be cut, so `Branch::is_base` can be false
    /// for a base. Read each branch again before it is reported for delete.
    pub bases_cut: bool,
}

/// True for a full commit id (SHA-1 or SHA-256, lower case hex). An id with
/// only zeros is no commit: git uses it for "no object" (#578).
pub fn is_commit(text: &str) -> bool {
    (text.len() == 40 || text.len() == 64)
        && text.bytes().any(|b| b != b'0')
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn text(value: &Value, what: &str) -> Result<String, CoorError> {
    value
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .ok_or_else(|| bad(what))
}

fn commit(value: &Value) -> Result<String, CoorError> {
    text(value, "no commit id").and_then(|id| {
        if is_commit(&id) {
            Ok(id)
        } else {
            Err(bad("a bad commit id"))
        }
    })
}

fn pr(node: &Value, fork: &str, branch: &str) -> Result<Pr, CoorError> {
    let repo = node["headRepository"]["nameWithOwner"]
        .as_str()
        .unwrap_or("");
    Ok(Pr {
        number: node["number"]
            .as_u64()
            .ok_or_else(|| bad("a PR without a number"))?,
        state: text(&node["state"], "a PR without a state")?,
        closed_at: node["closedAt"].as_str().and_then(parse_time),
        head: commit(&node["headRefOid"])?,
        from_branch: repo.eq_ignore_ascii_case(fork)
            && node["headRefName"].as_str() == Some(branch),
    })
}

fn branch(node: &Value, fork: &str, is_base: bool) -> Result<Branch, CoorError> {
    let name = text(&node["name"], "a branch without a name")?;
    let list = &node["associatedPullRequests"];
    let nodes = list["nodes"].as_array().ok_or_else(|| bad("no PR list"))?;
    let total = list["totalCount"]
        .as_u64()
        .ok_or_else(|| bad("no PR count"))?;
    Ok(Branch {
        tip: commit(&node["target"]["oid"])?,
        protected: !node["branchProtectionRule"].is_null(),
        in_ruleset: node["rules"]["totalCount"]
            .as_u64()
            .ok_or_else(|| bad("no ruleset count"))?
            > 0,
        is_base,
        prs: nodes
            .iter()
            .map(|node| pr(node, fork, &name))
            .collect::<Result<_, _>>()?,
        cut: total > nodes.len() as u64,
        name,
    })
}

/// The repository of one answer. A renamed repository, or one that is not a
/// fork, is refused: the command must touch only what the user named.
fn repository<'a>(answer: &'a Value, fork: &str) -> Result<&'a Value, CoorError> {
    let repo = &answer["data"]["repository"];
    let name = text(&repo["nameWithOwner"], "no such repository")?;
    if !name.eq_ignore_ascii_case(fork) {
        return Err(CoorError::Usage(format!(
            "GitHub gives {name} for {fork} (renamed?); use --fork {name}"
        )));
    }
    if repo["isFork"].as_bool() != Some(true) {
        return Err(CoorError::Usage(format!(
            "{name} is not a fork; this command deletes branches only in a fork"
        )));
    }
    Ok(repo)
}

fn owner_name(fork: &str) -> Result<(&str, &str), CoorError> {
    fork.split_once('/')
        .ok_or_else(|| CoorError::Usage("--fork needs <owner>/<repo>".into()))
}

fn head(repo: &Value, branches: Vec<Branch>) -> Result<Fork, CoorError> {
    Ok(Fork {
        id: text(&repo["id"], "a repository without an id")?,
        default_branch: text(&repo["defaultBranchRef"]["name"], "no default branch")?,
        branches,
        bases_cut: false,
    })
}

/// Read each branch of the fork.
pub fn read_fork(fork: &str, gh: Gh<'_>) -> Result<Fork, CoorError> {
    let (owner, name) = owner_name(fork)?;
    let limit = LIST_LIMIT.to_string();
    let open = gh(&words(&[
        "pr",
        "list",
        "--repo",
        fork,
        "--state",
        "open",
        "--limit",
        &limit,
        "--json",
        "baseRefName",
    ]))?;
    let open: Vec<Value> = serde_json::from_str(&open).map_err(|_| bad("no PR list"))?;
    // A cut list is not an error: each branch to delete is read again.
    let bases_cut = open.len() >= LIST_LIMIT;
    let mut bases: HashMap<&str, usize> = HashMap::new();
    for base in open.iter().filter_map(|pr| pr["baseRefName"].as_str()) {
        *bases.entry(base).or_default() += 1;
    }
    let query = format!("query=query($owner: String!, $name: String!, $endCursor: String) {{ repository(owner: $owner, name: $name) {{ {REPO_FIELDS} refs(refPrefix: \"refs/heads/\", first: 50, after: $endCursor) {{ pageInfo {{ hasNextPage endCursor }} nodes {{ {REF_FIELDS} }} }} }} }}");
    let pages = gh(&words(&[
        "api",
        "graphql",
        "--paginate",
        "-f",
        &format!("owner={owner}"),
        "-f",
        &format!("name={name}"),
        "-f",
        &query,
    ]))?;
    let mut found: Option<Fork> = None;
    // `gh api --paginate` writes one JSON document for each page.
    for page in serde_json::Deserializer::from_str(&pages).into_iter::<Value>() {
        let page = page.map_err(|_| bad("no branch list"))?;
        let repo = repository(&page, fork)?;
        let nodes = repo["refs"]["nodes"]
            .as_array()
            .ok_or_else(|| bad("no branch list"))?;
        let mut branches = Vec::new();
        for node in nodes {
            let is_base = node["name"].as_str().is_some_and(|n| bases.contains_key(n));
            branches.push(branch(node, fork, is_base)?);
        }
        match &mut found {
            Some(fork) => fork.branches.append(&mut branches),
            None => found = Some(head(repo, branches)?),
        }
    }
    let mut read = found.ok_or_else(|| bad("no branch list"))?;
    read.bases_cut = bases_cut;
    Ok(read)
}

/// Read one branch again. `branches` is empty when the branch does not exist.
pub fn read_branch(fork: &str, name: &str, gh: Gh<'_>) -> Result<Fork, CoorError> {
    let (owner, repo_name) = owner_name(fork)?;
    let query = format!("query=query($owner: String!, $name: String!, $ref: String!, $branch: String!) {{ repository(owner: $owner, name: $name) {{ {REPO_FIELDS} ref(qualifiedName: $ref) {{ {REF_FIELDS} }} pullRequests(states: OPEN, baseRefName: $branch, first: 1) {{ totalCount }} }} }}");
    let answer = gh(&words(&[
        "api",
        "graphql",
        "-f",
        &format!("owner={owner}"),
        "-f",
        &format!("name={repo_name}"),
        "-f",
        &format!("ref=refs/heads/{name}"),
        "-f",
        &format!("branch={name}"),
        "-f",
        &query,
    ]))?;
    let answer: Value = serde_json::from_str(&answer).map_err(|_| bad("no branch"))?;
    let repo = repository(&answer, fork)?;
    let count = repo["pullRequests"]["totalCount"]
        .as_u64()
        .ok_or_else(|| bad("no PR count"))?;
    let branches = match &repo["ref"] {
        Value::Null => Vec::new(),
        node => vec![branch(node, fork, count > 0)?],
    };
    head(repo, branches)
}

/// Move a branch from one commit to another. GitHub does it only when the
/// branch is at `before` at that moment. `NO_COMMIT` means "no branch":
/// as `after` it deletes the branch, as `before` the branch must not exist.
pub fn update_ref(
    id: &str,
    branch: &str,
    before: &str,
    after: &str,
    gh: Gh<'_>,
) -> Result<(), CoorError> {
    let query = "query=mutation($id: ID!, $ref: GitRefname!, $before: GitObjectID!, $after: GitObjectID!) { updateRefs(input: {repositoryId: $id, refUpdates: [{name: $ref, beforeOid: $before, afterOid: $after}]}) { clientMutationId } }";
    let answer = gh(&words(&[
        "api",
        "graphql",
        "-f",
        &format!("id={id}"),
        "-f",
        &format!("ref=refs/heads/{branch}"),
        "-f",
        &format!("before={before}"),
        "-f",
        &format!("after={after}"),
        "-f",
        query,
    ]))?;
    let answer: Value = serde_json::from_str(&answer).map_err(|_| bad("no ref update"))?;
    if answer["errors"].is_null() && answer["data"]["updateRefs"].is_object() {
        Ok(())
    } else {
        Err(bad("no ref update"))
    }
}
