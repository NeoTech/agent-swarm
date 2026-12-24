//! The open PRs of one `coor digest` run and what belongs to one state of a PR (NeoTech/agent-swarm#634): the list from one paged GraphQL query, and the comments, reviews, commits and label events, which are read again only when the PR changed; GitHub GraphQL API docs.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::digest::bad;
use crate::digest_cache::name_of;
use crate::digest_github::{LIST_FIELDS, LIST_LIMIT};
use crate::digest_graph::{self as graph, Talk, COMMIT_TIMES_JQ, NOTES_JQ};
use crate::digest_help_writer::COMMIT_MESSAGES_JQ;
use crate::digest_riders::PR_FIELDS;
use crate::digest_session::{lock, Session, FRESH};
use crate::error::CoorError;
use crate::pick_issue::parse_time;

const LIST_FILE: &str = "prs";
/// The PRs of one page. GitHub refuses a query that takes too long: then a
/// smaller page is tried.
const PAGES: [usize; 3] = [100, 40, 15];
/// The PRs whose comments one request reads.
const BATCH: usize = 20;
/// After this number of refused batches a run makes no more of them. One PR
/// that GitHub cannot answer costs 6: 20, 10, 5, 3, 2 and 1.
const MAX_REFUSED: usize = 8;
/// GitHub gives `updatedAt` in seconds: a change in the same second as the
/// read does not show. A PR that changed this short before its read is read
/// again after [`FRESH`] seconds. It also covers a clock that is not exact.
const SETTLED: i64 = 120;

/// The open PRs, as `gh pr list --json` gives them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    /// The time before the read started.
    pub at: i64,
    pub prs: Vec<Value>,
}

impl Snapshot {
    pub fn find(&self, number: u64) -> Option<&Value> {
        self.prs.iter().find(|pr| pr["number"] == number)
    }
}

/// True for an answer that is at most [`FRESH`] seconds old. A time in the
/// future (the clock went back) is not fresh.
pub(crate) fn fresh(at: i64, now: i64) -> bool {
    (0..=FRESH).contains(&now.saturating_sub(at))
}

/// The answers for one state of one PR, by the hash of the call.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Kept {
    stamp: String,
    at: i64,
    settled: bool,
    answers: BTreeMap<String, String>,
    #[serde(skip)]
    new: bool,
}

/// What moves when a PR changes: the head, the base, `updatedAt` and the
/// probe of the comments and reviews (crate::digest_graph).
fn stamp(pr: &Value) -> String {
    name_of(&format!(
        "{} {} {} {}",
        pr["headRefOid"], pr["baseRefName"], pr["updatedAt"], pr["probe"]
    ))
}

fn file_of(number: u64) -> String {
    format!("pr-{number}")
}

fn call_key(args: &[String]) -> String {
    name_of(&args.join("\n"))
}

impl Session<'_> {
    /// `gh pr list`. The first list of a run can be [`FRESH`] seconds old;
    /// each later one is read at GitHub, because it must show what changed.
    pub(crate) fn list(&self, args: &[String]) -> Result<String, CoorError> {
        let fields = args.last().map(String::as_str);
        if self.plain() || !(fields == Some(LIST_FIELDS) || fields == Some(PR_FIELDS)) {
            return self.pass(args);
        }
        let author = args
            .iter()
            .position(|word| word == "--author")
            .and_then(|at| args.get(at + 1));
        let _one = lock(&self.batch);
        let first = self.state().snapshot.is_none();
        let stored = first
            .then(|| self.store().get(LIST_FILE))
            .flatten()
            .and_then(|text| serde_json::from_str::<Snapshot>(&text).ok())
            .filter(|snapshot| fresh(snapshot.at, self.now()));
        let snapshot = match stored {
            Some(snapshot) => snapshot,
            None => match self.read_list()? {
                Some(snapshot) => {
                    if let Ok(text) = serde_json::to_string(&snapshot) {
                        self.store().put(LIST_FILE, &text);
                    }
                    snapshot
                }
                None => {
                    self.go_plain();
                    return self.pass(args);
                }
            },
        };
        let prs: Vec<&Value> = snapshot
            .prs
            .iter()
            .filter(|pr| {
                let login = pr["author"]["login"].as_str().unwrap_or("");
                author.is_none_or(|author| author.eq_ignore_ascii_case(login))
            })
            .collect();
        let answer = serde_json::to_string(&prs).map_err(|_| bad("no PR list"))?;
        // `--riders` also reads drafts, the other lists do not.
        let drafts = fields == Some(PR_FIELDS);
        let scope = prs
            .iter()
            .filter(|pr| drafts || pr["isDraft"] != true)
            .filter_map(|pr| pr["number"].as_u64())
            .collect();
        let mut state = self.state();
        state.scope = scope;
        state.snapshot = Some(snapshot);
        state.issues = None;
        Ok(answer)
    }

    /// Each page of the open PRs. `None`: the query does not work here. A
    /// list that is not whole is never an answer.
    fn read_list(&self) -> Result<Option<Snapshot>, CoorError> {
        for size in PAGES {
            let at = self.now();
            let query = graph::list_query(size);
            let mut prs: Vec<Value> = Vec::new();
            let mut after: Option<String> = None;
            loop {
                let page = self.graph(&query, after.as_deref());
                if let (Some(_), Err(err)) = (self.stopped(), &page) {
                    return Err(err.clone());
                }
                let Some((items, next)) = page.ok().and_then(|text| graph::list_page(&text)) else {
                    break;
                };
                for item in items {
                    // A PR that moved between two pages is in both.
                    if !prs.iter().any(|pr| pr["number"] == item["number"]) {
                        prs.push(item);
                    }
                }
                if next.is_none() || prs.len() >= LIST_LIMIT {
                    prs.truncate(LIST_LIMIT);
                    return Ok(Some(Snapshot { at, prs }));
                }
                if next == after {
                    break;
                }
                after = next;
            }
        }
        Ok(None)
    }

    /// The kept answers of a PR, when they belong to its state now.
    fn kept(&self, number: u64) -> Option<Kept> {
        let mut state = self.state();
        let stamp = stamp(state.snapshot.as_ref()?.find(number)?);
        let now = self.now();
        let valid = |kept: &Kept| kept.stamp == stamp && (kept.settled || fresh(kept.at, now));
        if let Some(kept) = state.kept.get(&number).filter(|kept| valid(kept)) {
            return Some(kept.clone());
        }
        let text = self.store().get(&file_of(number))?;
        let kept: Kept = serde_json::from_str(&text).ok().filter(valid)?;
        state.kept.insert(number, kept.clone());
        Some(kept)
    }

    /// Keep answers for the state of the PR in the list. They were read
    /// after the list, so a change between the two moves the state of the next
    /// list, and they are read again.
    fn keep(&self, number: u64, answers: Vec<(String, String)>) {
        let known = self.kept(number);
        let mut state = self.state();
        let Some((at, pr)) = state
            .snapshot
            .as_ref()
            .and_then(|s| Some((s.at, s.find(number)?)))
        else {
            return;
        };
        let updated = pr["updatedAt"].as_str().and_then(parse_time);
        let mut kept = known.unwrap_or_else(|| Kept {
            stamp: stamp(pr),
            at,
            settled: updated.is_some_and(|updated| at.saturating_sub(updated) >= SETTLED),
            ..Kept::default()
        });
        kept.answers.extend(answers);
        kept.new = true;
        state.kept.insert(number, kept);
    }

    /// One read of one PR: kept, or from a batch of PRs, or with `read`.
    pub(crate) fn of_pr(
        &self,
        number: u64,
        args: &[String],
        read: impl Fn() -> Result<String, CoorError>,
    ) -> Result<String, CoorError> {
        let listed = |state: &crate::digest_session::State| {
            state
                .snapshot
                .as_ref()
                .is_some_and(|s| s.find(number).is_some())
        };
        if self.plain() || !listed(&self.state()) {
            return read();
        }
        let key = call_key(args);
        let find = || self.kept(number)?.answers.get(&key).cloned();
        if let Some(answer) = find() {
            return Ok(answer);
        }
        if talk_calls(self.repo(), number)
            .iter()
            .any(|(_, k)| *k == key)
        {
            let _one = lock(&self.batch);
            if find().is_none() {
                self.read_batch(number);
            }
            if let Some(answer) = find() {
                return Ok(answer);
            }
        }
        let answer = read()?;
        self.keep(number, vec![(key, answer.clone())]);
        Ok(answer)
    }

    /// Read the comments, reviews and commits of this PR, and of the next
    /// PRs of the list that need it, in one request. A batch that GitHub
    /// refuses is halved, and the size that works stays for the next ones; a
    /// PR that fails alone is read one by one. After [`MAX_REFUSED`] refused
    /// batches each PR is.
    fn read_batch(&self, number: u64) {
        if !self.can_batch(number) {
            return;
        }
        let (scope, size) = {
            let state = self.state();
            (state.scope.clone(), state.batch_size.unwrap_or(BATCH))
        };
        let start = scope.iter().position(|n| *n == number).unwrap_or(0);
        let mut numbers = vec![number];
        for n in scope.iter().cycle().skip(start).take(scope.len()) {
            if numbers.len() >= size {
                break;
            }
            let tried = self.state().no_batch.contains(n);
            if !numbers.contains(n) && !tried && !self.has_talk(*n) {
                numbers.push(*n);
            }
        }
        while self.can_batch(number) {
            let answer = self.graph(&graph::talk_query(&numbers), None);
            if self.stopped().is_some() {
                return;
            }
            if let Some(repo) = answer.ok().and_then(|text| graph::repository(&text)) {
                for n in &numbers {
                    self.keep_talk(*n, graph::numbered(&repo, *n).flatten());
                }
                return;
            }
            let mut state = self.state();
            state.batch_failed += 1;
            if numbers.len() == 1 {
                // This PR was the cause: the others get the full size again.
                state.no_batch.insert(number);
                state.batch_size = None;
            } else {
                numbers.truncate(numbers.len().div_ceil(2));
                state.batch_size = Some(numbers.len());
            }
        }
    }

    fn can_batch(&self, number: u64) -> bool {
        let state = self.state();
        state.batch_failed < MAX_REFUSED && !state.no_batch.contains(&number)
    }

    fn has_talk(&self, number: u64) -> bool {
        let Some(kept) = self.kept(number) else {
            return false;
        };
        talk_calls(self.repo(), number)
            .iter()
            .any(|(_, key)| kept.answers.contains_key(key))
    }

    /// Keep the answers of a batch under the calls that they replace. A list
    /// with a second page has no answer here: its own read gets each page.
    fn keep_talk(&self, number: u64, pr: Option<&Value>) {
        let Some(pr) = pr else {
            self.state().no_batch.insert(number);
            return;
        };
        let mut found = graph::talk_answers(pr);
        if found.len() < talk_calls(self.repo(), number).len() {
            self.state().no_batch.insert(number);
        }
        let answers = talk_calls(self.repo(), number)
            .into_iter()
            .filter_map(|(talk, key)| Some((key, found.remove(&talk)?)))
            .collect();
        self.keep(number, answers);
    }

    /// Write the new answers. A different agent can have written answers for
    /// the same state: both stay.
    pub(crate) fn keep_answers(&self) {
        let new: Vec<(u64, Kept)> = {
            let state = self.state();
            let new = state.kept.iter().filter(|(_, kept)| kept.new);
            new.map(|(n, kept)| (*n, kept.clone())).collect()
        };
        for (number, mut kept) in new {
            let name = file_of(number);
            let other = self.store().get(&name);
            if let Some(other) = other.and_then(|text| serde_json::from_str::<Kept>(&text).ok()) {
                if other.stamp == kept.stamp && (other.settled || !kept.settled) {
                    for (key, answer) in other.answers {
                        kept.answers.entry(key).or_insert(answer);
                    }
                    kept.at = kept.at.min(other.at);
                }
            }
            if let Ok(text) = serde_json::to_string(&kept) {
                self.store().put(&name, &text);
            }
        }
    }
}

/// The calls that one batch answers, each with its key.
fn talk_calls(repo: &str, number: u64) -> [(Talk, String); 6] {
    let rest = |tail: &str, jq: &str| {
        let path = format!("repos/{repo}/{tail}");
        call_key(&crate::digest::words(&[
            "api",
            "--paginate",
            &path,
            "--jq",
            jq,
        ]))
    };
    let edits = |list: &str| {
        let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
        call_key(&crate::digest_riders_github::edits_call(
            owner, name, number, list,
        ))
    };
    let commits = format!("pulls/{number}/commits");
    [
        (
            Talk::Comments,
            rest(&format!("issues/{number}/comments"), NOTES_JQ),
        ),
        (
            Talk::Reviews,
            rest(&format!("pulls/{number}/reviews"), NOTES_JQ),
        ),
        (Talk::CommentEdits, edits("comments")),
        (Talk::ReviewEdits, edits("reviews")),
        (Talk::CommitTimes, rest(&commits, COMMIT_TIMES_JQ)),
        (Talk::CommitMessages, rest(&commits, COMMIT_MESSAGES_JQ)),
    ]
}
