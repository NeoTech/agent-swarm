//! One run of `coor digest` at GitHub (NeoTech/agent-swarm#634): it stands between the reads of the digest and the GitHub CLI, answers from the disk cache or from one GraphQL query for many PRs, counts the requests, and stops at a rate limit; GitHub CLI manual (`gh api --include`), GitHub REST API docs (pagination, rate limits).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use serde_json::Value;

use crate::digest::words;
use crate::digest_cache::{name_of, Store};
use crate::digest_graph::{COMMIT_TIMES_JQ, NOTES_JQ};
use crate::digest_help_render::to_stderr;
use crate::digest_help_writer::COMMIT_MESSAGES_JQ;
use crate::digest_issue_labels::{LABEL_LIST_FIELDS, LABEL_VIEW_FIELDS};
use crate::digest_limit::{empty_limit, limit_of, stop_line, Http};
use crate::digest_live::LIVE_FIELDS;
use crate::digest_riders_github::{EVENTS_JQ, FILES_JQ};
use crate::digest_session_head::Pending;
use crate::digest_session_prs::{Kept, Snapshot};
use crate::error::CoorError;
use crate::issue_source::Reply;

/// One start of the GitHub CLI: the arguments in, its stdout and error out.
pub(crate) type Raw<'a> = &'a (dyn Fn(&[String]) -> Result<Reply, CoorError> + Sync);
/// The time in seconds since 1970.
pub(crate) type Clock<'a> = &'a (dyn Fn() -> i64 + Sync);
/// The cache of one scope (crate::digest_cache).
pub(crate) type OpenStore<'a> = &'a (dyn Fn(&str) -> Store + Sync);

/// An answer that can change is used for at most this many seconds.
pub(crate) const FRESH: i64 = 60;
/// A list with more pages than this is an error, not an endless loop.
const MAX_PAGES: usize = 1000;

#[derive(Default)]
pub(crate) struct State {
    pub snapshot: Option<Snapshot>,
    /// The program does not know the GraphQL query: each read goes to it as
    /// before #634, and nothing is cached.
    pub plain: bool,
    /// The PRs that the list gave to this run, in its order.
    pub scope: Vec<u64>,
    pub kept: HashMap<u64, Kept>,
    pub no_batch: HashSet<u64>,
    /// The batch size after a refused batch. `None`: the full size.
    pub batch_size: Option<usize>,
    /// The batches that GitHub refused in this run.
    pub batch_failed: usize,
    pub issues: Option<BTreeMap<u64, Option<Value>>>,
    pub pending: Vec<Pending>,
    /// A read came after the last [`Session::finish`].
    unsaved: bool,
    stopped: Option<String>,
}

pub(crate) struct Session<'a> {
    raw: Raw<'a>,
    clock: Clock<'a>,
    open: OpenStore<'a>,
    repo: OnceLock<(String, Store)>,
    used: AtomicUsize,
    calls: AtomicUsize,
    state: Mutex<State>,
    /// Only one thread reads the list or a batch of PRs; the others wait
    /// and then find the answer.
    pub(crate) batch: Mutex<()>,
}

/// A lock whose thread stopped still has a usable value.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<'a> Session<'a> {
    pub fn new(raw: Raw<'a>, clock: Clock<'a>, open: OpenStore<'a>) -> Self {
        Session {
            raw,
            clock,
            open,
            repo: OnceLock::new(),
            used: AtomicUsize::new(0),
            calls: AtomicUsize::new(0),
            state: Mutex::new(State::default()),
            batch: Mutex::new(()),
        }
    }

    pub fn now(&self) -> i64 {
        (self.clock)()
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    pub fn plain(&self) -> bool {
        self.state().plain
    }

    /// The number of requests to GitHub, or `None` when the command read
    /// nothing at GitHub.
    pub fn used(&self) -> Option<usize> {
        let asked = self.calls.load(Ordering::Relaxed) > 0;
        asked.then(|| self.used.load(Ordering::Relaxed))
    }

    /// The one line of a run that a rate limit stopped.
    pub fn stopped(&self) -> Option<String> {
        self.state().stopped.clone()
    }

    /// The repository of this run (the first that a read names) with its
    /// cache.
    fn bind(&self, repo: &str) -> Option<&Store> {
        let (name, store) = self
            .repo
            .get_or_init(|| (repo.to_string(), (self.open)(repo)));
        name.eq_ignore_ascii_case(repo).then_some(store)
    }

    pub fn repo(&self) -> &str {
        self.repo.get().map_or("", |(name, _)| name)
    }

    pub fn store(&self) -> &Store {
        static NONE: OnceLock<Store> = OnceLock::new();
        self.repo
            .get()
            .map_or_else(|| NONE.get_or_init(Store::default), |(_, store)| store)
    }

    /// Start the program one time and count `requests` for its answer.
    /// After a rate limit no program starts any more.
    fn start(&self, args: &[String], requests: impl Fn(&str) -> usize) -> Result<Reply, CoorError> {
        if let Some(line) = self.stopped() {
            return Err(CoorError::Service(line));
        }
        let reply = (self.raw)(args);
        let count = reply.as_ref().map_or(1, |r| requests(&r.text).max(1));
        self.used.fetch_add(count, Ordering::Relaxed);
        let reply = reply?;
        if let Some(err) = &reply.failed {
            let http = Http::split(&reply.text);
            if let Some(limit) = limit_of(http.as_ref(), &err.to_string(), self.now()) {
                return Err(self.stop(limit));
            }
        }
        Ok(reply)
    }

    fn stop(&self, mut limit: crate::digest_limit::Limit) -> CoorError {
        let mut state = self.state();
        if state.stopped.is_none() {
            if limit.reset.is_none() {
                // This read is free, also when a limit ran out.
                self.used.fetch_add(1, Ordering::Relaxed);
                let answer = (self.raw)(&words(&["api", "rate_limit"])).ok();
                if let Some(found) = answer.and_then(|reply| empty_limit(&reply.text)) {
                    limit = found;
                }
            }
            let used = self.used.load(Ordering::Relaxed);
            state.stopped = Some(stop_line(&limit, self.now(), used));
        }
        CoorError::Service(state.stopped.clone().unwrap_or_default())
    }

    /// The program as before #634, for a read that has no other way.
    pub fn pass(&self, args: &[String]) -> Result<String, CoorError> {
        let reply = self.start(args, |text| pages_of(args, text))?;
        reply.failed.map_or(Ok(reply.text), Err)
    }

    /// One `gh api` request with its headers: the text after them, and the
    /// status (0: the program gave none).
    pub fn api(&self, args: &[&str]) -> Result<(Reply, u16), CoorError> {
        let mut call = words(&["api", "--include"]);
        call.extend(words(args));
        let reply = self.start(&call, |_| 1)?;
        let (status, text) = match Http::split(&reply.text) {
            Some(http) => (http.status, http.body.to_string()),
            None => (0, reply.text),
        };
        let failed = reply.failed;
        Ok((Reply { text, failed }, status))
    }

    /// `gh api --paginate <path> --jq <jq>`, one request for each page.
    pub fn pages(&self, path: &str, jq: &str) -> Result<String, CoorError> {
        let mut out = String::new();
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let mut page = match query {
            "" => format!("{path}?per_page=100"),
            _ => format!("{path}?{query}"),
        };
        for _ in 0..MAX_PAGES {
            let call = words(&["api", "--include", &page, "--jq", jq]);
            let reply = self.start(&call, |_| 1)?;
            if let Some(err) = reply.failed {
                return Err(err);
            }
            let Some(http) = Http::split(&reply.text) else {
                out.push_str(&reply.text);
                return Ok(out);
            };
            out.push_str(http.body);
            match http.next() {
                Some(next) => page = format!("{path}?{next}"),
                None => return Ok(out),
            }
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
        }
        Err(crate::digest::bad("too many pages"))
    }

    /// One GraphQL request: the text of the answer, also of one with errors.
    pub fn graph(&self, query: &str, after: Option<&str>) -> Result<String, CoorError> {
        let (owner, name) = self
            .repo()
            .split_once('/')
            .ok_or_else(|| crate::digest::bad("no repository name"))?;
        let (owner, name) = (format!("owner={owner}"), format!("name={name}"));
        let query = format!("query={query}");
        let after = after.map(|cursor| format!("after={cursor}"));
        let mut args = vec!["graphql", "-f", &owner, "-f", &name];
        if let Some(after) = &after {
            args.extend(["-f", after]);
        }
        args.extend(["-f", &query]);
        Ok(self.api(&args)?.0.text)
    }

    /// The answer of one read of the digest, given as the arguments of `gh`.
    pub fn call(&self, args: &[String]) -> Result<String, CoorError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        if let Some(line) = self.stopped() {
            return Err(CoorError::Service(line));
        }
        self.state().unsaved = true;
        let list: Vec<&str> = args.iter().map(String::as_str).collect();
        if repo_of(&list).is_none_or(|repo| self.bind(&repo).is_none()) {
            return self.pass(args);
        }
        let number = |text: &str| text.parse::<u64>().ok();
        match list.as_slice() {
            ["pr", "list", ..] => self.list(args),
            ["issue", "list", .., "--json", fields] if *fields == LABEL_LIST_FIELDS => {
                self.issue_list(args)
            }
            ["issue", "view", n, .., "--json", fields] if *fields == LABEL_VIEW_FIELDS => {
                match number(n) {
                    Some(n) => self.issue_view(n, args),
                    None => self.pass(args),
                }
            }
            ["pr", "view", n, .., "--json", fields] if *fields == LIVE_FIELDS => match number(n) {
                Some(n) => self.live(n),
                None => self.pass(args),
            },
            ["pr", "diff", n, "--repo", _, rest @ ..] => match number(n) {
                Some(n) => self.diff(n, !rest.is_empty(), args),
                None => self.pass(args),
            },
            ["api", "--paginate", path, "--jq", jq] => self.paged(path, jq, args),
            ["api", "graphql", "--paginate", ..] => match args.iter().find_map(|a| edits_of(a)) {
                Some(n) => self.of_pr(n, args, || self.pass(args)),
                None => self.pass(args),
            },
            ["api", "-H", accept, path] => self.timed(args, || {
                let (reply, _) = self.api(&["-H", accept, path])?;
                reply.failed.map_or(Ok(reply.text), Err)
            }),
            _ => self.pass(args),
        }
    }

    /// A paged REST read. Only the known reads are kept: a read of `--post`
    /// must see the comment that the run before it wrote.
    fn paged(&self, path: &str, jq: &str, args: &[String]) -> Result<String, CoorError> {
        let read = || self.pages(path, jq);
        let tail = path
            .get("repos/".len() + self.repo().len() + 1..)
            .unwrap_or("");
        let parts: Vec<&str> = tail.split(['/', '?']).collect();
        let number = parts.get(1).and_then(|n| n.parse::<u64>().ok());
        match (parts.as_slice(), number) {
            (["collaborators"], _) => self.timed(args, read),
            (["pulls", _, "files", ..], Some(n)) if jq == FILES_JQ => self.files(n, read),
            (["issues", _, "comments"] | ["pulls", _, "reviews"], Some(n)) if jq == NOTES_JQ => {
                self.of_pr(n, args, read)
            }
            (["pulls", _, "commits"], Some(n))
                if jq == COMMIT_TIMES_JQ || jq == COMMIT_MESSAGES_JQ =>
            {
                self.of_pr(n, args, read)
            }
            (["issues", _, "events"], Some(n)) if jq == EVENTS_JQ => self.of_pr(n, args, read),
            _ => read(),
        }
    }

    /// Write what this run read, also after a stop, and clean the cache.
    /// It does nothing when no read came after the last time: the live check
    /// before a take does this work, so that no request follows the take.
    pub fn finish(&self) {
        if !std::mem::take(&mut self.state().unsaved) {
            return;
        }
        self.keep_heads();
        self.keep_answers();
        self.store().prune();
    }

    /// Say one time that the GraphQL read does not work, and go on with the
    /// reads of before #634.
    pub fn go_plain(&self) {
        let mut state = self.state();
        if !state.plain {
            state.plain = true;
            to_stderr("the GraphQL list of the PRs could not be read; each read goes to GitHub, nothing is cached");
        }
    }
}

/// The scope of the cache: the same repository name on a different host, or
/// from a different program, is not the same repository.
pub(crate) fn scope(host: Option<&str>, program: &str, repo: &str) -> String {
    let host = host.unwrap_or("github.com");
    name_of(&format!("{host}\n{program}\n{}", repo.to_ascii_lowercase()))
}

/// The repository that a call names: `--repo <name>`, `repos/<name>/...`,
/// or the fields `owner=` and `name=`.
fn repo_of(args: &[&str]) -> Option<String> {
    if let Some(at) = args.iter().position(|word| *word == "--repo") {
        return args.get(at + 1).map(|name| name.to_string());
    }
    let field = |key: &str| args.iter().find_map(|word| word.strip_prefix(key));
    if let Some(path) = field("repos/") {
        let end = path.match_indices('/').nth(1).map_or(path.len(), |m| m.0);
        return path.get(..end).map(str::to_string);
    }
    Some(format!("{}/{}", field("owner=")?, field("name=")?))
}

/// The PR of the `number=<n>` field.
fn edits_of(arg: &str) -> Option<u64> {
    arg.strip_prefix("number=")?.parse().ok()
}

/// The requests of one start of the program: it reads a list in pages of
/// 100, and a paged GraphQL answer has one line for the PR in each page.
fn pages_of(args: &[String], text: &str) -> usize {
    match (args.first().map(String::as_str), args.get(1)) {
        (Some("pr" | "issue"), Some(verb)) if verb == "list" => {
            let list: Vec<serde::de::IgnoredAny> = serde_json::from_str(text).unwrap_or_default();
            list.len().div_ceil(100)
        }
        _ => text.matches("\"u\":\"body\"").count(),
    }
}

#[cfg(test)]
#[path = "digest_session_tests.rs"]
mod tests;
