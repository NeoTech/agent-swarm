//! What blocks a pull request, for the terminal console (issue #388): GitHub REST "Get a pull request", "List check runs for a Git reference" and "List reviews for a pull request", read without a credential.
use super::github::{self, Fetch, Got};
use crate::error::CoorError;
use serde_json::Value;

/// The review pages read for one PR (100 reviews each); the newest reviews are on the last page.
const MAX_PAGES: u32 = 5;
/// The check runs that one PR keeps for the detail; the reviews are capped on display.
const MAX_KEPT: usize = 100;
/// The newest review lines that the detail shows.
const MAX_REVIEW_LINES: usize = 20;

/// The state of the check runs of the head commit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Checks {
    /// No check run, or each one passed or was skipped.
    #[default]
    Clear,
    Pending,
    Red,
}

/// One GitHub review: the author, the state and the commit that it reviewed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Review {
    pub user: String,
    pub state: String,
    pub commit: String,
}

/// The facts that decide what blocks a PR.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct PrState {
    pub draft: bool,
    /// `mergeable` is false. A PR that GitHub still computes (null) is not a conflict.
    pub conflicts: bool,
    pub head: String,
    pub checks: Checks,
    /// Name and conclusion (or status) of each check run.
    pub runs: Vec<(String, String)>,
    /// The reviews in the order of GitHub: the oldest first; no pending review.
    pub reviews: Vec<Review>,
}

/// A text without control characters, for display.
fn text(value: &Value) -> String {
    super::view::safe(value.as_str().unwrap_or(""))
}

/// A commit sha from GitHub, or an empty text when it is not a hex sha of 40 or 64 digits.
fn hex_sha(value: &Value) -> String {
    value
        .as_str()
        .filter(|sha| matches!(sha.len(), 40 | 64) && sha.bytes().all(|b| b.is_ascii_hexdigit()))
        .map_or_else(String::new, str::to_ascii_lowercase)
}

/// The draft flag, the conflict flag and the head sha of a "Get a pull request" answer.
pub(super) fn parse_pull(value: &Value) -> Option<(bool, bool, String)> {
    let head = hex_sha(&value["head"]["sha"]);
    (!head.is_empty()).then(|| (value["draft"] == true, value["mergeable"] == false, head))
}

/// The check state and the runs of a "List check runs" answer.
pub(super) fn parse_runs(value: &Value) -> Option<(Checks, Vec<(String, String)>)> {
    let runs = value["check_runs"].as_array()?;
    let mut checks = Checks::Clear;
    let mut named = Vec::new();
    for run in runs {
        let status = run["status"].as_str().unwrap_or("");
        let conclusion = run["conclusion"].as_str();
        let red = matches!(
            conclusion,
            Some("failure" | "timed_out" | "cancelled" | "action_required" | "startup_failure")
        );
        if red {
            checks = Checks::Red;
        } else if status != "completed" && checks == Checks::Clear {
            checks = Checks::Pending;
        }
        if named.len() < MAX_KEPT {
            named.push((
                text(&run["name"]),
                conclusion.map_or_else(|| text(&run["status"]), super::view::safe),
            ));
        }
    }
    Some((checks, named))
}

/// The reviews of a "List reviews" answer. A pending review is the review of the reader alone.
pub(super) fn parse_reviews(value: &Value) -> Option<Vec<Review>> {
    Some(
        value
            .as_array()?
            .iter()
            .filter(|review| review["state"] != "PENDING")
            .map(|review| Review {
                user: text(&review["user"]["login"]),
                state: text(&review["state"]),
                commit: hex_sha(&review["commit_id"]),
            })
            .collect(),
    )
}

impl PrState {
    /// The short head sha.
    pub fn short(sha: &str) -> &str {
        sha.get(..7).unwrap_or(sha)
    }
    /// The review state. A change request counts while its author did not approve or get
    /// dismissed later (a comment does not change it). On the current head it is
    /// `changes requested @ head`. Else the newest review of an older head is
    /// `reviewed @ old head`. No review gives `None`.
    pub fn review(&self) -> Option<&'static str> {
        let mut standing: Vec<&Review> = Vec::new();
        for review in &self.reviews {
            if matches!(
                review.state.as_str(),
                "CHANGES_REQUESTED" | "APPROVED" | "DISMISSED"
            ) {
                standing.retain(|other| other.user != review.user);
                standing.push(review);
            }
        }
        let asked = standing
            .iter()
            .rev()
            .find(|review| review.state == "CHANGES_REQUESTED");
        if asked.is_some_and(|review| review.commit == self.head) {
            return Some("changes requested @ head");
        }
        let newest = self.reviews.last()?;
        (!self.head.is_empty() && newest.commit != self.head).then_some("reviewed @ old head")
    }
    /// The one short state: `draft, conflicts, checks red, changes requested @ head`; `None`
    /// when nothing blocks.
    pub fn label(&self) -> Option<String> {
        let mut parts: Vec<&str> = Vec::new();
        if self.draft {
            parts.push("draft");
        }
        if self.conflicts {
            parts.push("conflicts");
        }
        match self.checks {
            Checks::Red => parts.push("checks red"),
            Checks::Pending => parts.push("checks pending"),
            Checks::Clear => {}
        }
        parts.extend(self.review());
        (!parts.is_empty()).then(|| parts.join(", "))
    }
    /// The detail lines: the head, each review with its commit and each check run.
    pub fn detail(&self) -> Vec<String> {
        let mut out = vec![format!("  head {}", Self::short(&self.head))];
        let hidden = self.reviews.len().saturating_sub(MAX_REVIEW_LINES);
        if hidden > 0 {
            out.push(format!("  {hidden} older reviews not shown"));
        }
        for review in &self.reviews[hidden..] {
            out.push(format!(
                "  review {} {} @ {}",
                review.user,
                review.state,
                Self::short(&review.commit)
            ));
        }
        if self.reviews.is_empty() {
            out.push("  no review".to_owned());
        }
        for (name, result) in &self.runs {
            out.push(format!("  check {name}: {result}"));
        }
        if self.runs.is_empty() {
            out.push("  no check run".to_owned());
        }
        out
    }
}

impl super::model::Model {
    /// The detail lines of the PR that a lease is about (head, reviews, check names); empty
    /// when the lease is not on a PR or the state is not loaded.
    pub(super) fn pr_detail(&self, lease: &Value) -> Vec<String> {
        let key = lease["key"].as_str().unwrap_or("");
        self.pr_number(key)
            .and_then(|number| self.doing.states.get(number, std::time::Instant::now()))
            .map_or_else(Vec::new, PrState::detail)
    }
}

/// Read one URL; a failure or a bad shape is `Ok(None)`, a pause gives the pause.
fn read<T>(
    agent: &ureq::Agent,
    url: String,
    parse: impl Fn(&Value) -> Option<T>,
) -> Result<Result<Option<T>, std::time::Duration>, CoorError> {
    let url = crate::url_check::checked_url(url)?;
    Ok(match github::get_json(agent, &url) {
        Got::Paused(wait) => Err(wait),
        Got::Failed => Ok(None),
        Got::Json(value) => Ok(parse(&value)),
    })
}

/// Read the state of PR `number` of `repo`: the PR, the check runs of its head and its reviews.
/// A failed call gives `Data(None)` (no state shown); a rate limit answer gives the pause.
pub(super) fn fetch(
    agent: &ureq::Agent,
    base: &str,
    repo: &str,
    number: u64,
) -> Result<Fetch<PrState>, CoorError> {
    macro_rules! got {
        ($call:expr) => {
            match $call? {
                Err(wait) => return Ok(Fetch::Paused(wait)),
                Ok(None) => return Ok(Fetch::Data(None)),
                Ok(Some(data)) => data,
            }
        };
    }
    let pulls = format!("{base}/repos/{repo}/pulls/{number}");
    let (draft, conflicts, head) = got!(read(agent, pulls.clone(), parse_pull));
    let runs_at = format!("{base}/repos/{repo}/commits/{head}/check-runs?per_page=100");
    let (checks, runs) = got!(read(agent, runs_at, parse_runs));
    let mut reviews = Vec::new();
    for page in 1..=MAX_PAGES {
        let page_at = format!("{pulls}/reviews?per_page=100&page={page}");
        let mut got = got!(read(agent, page_at, |value| {
            Some((parse_reviews(value)?, value.as_array()?.len()))
        }));
        reviews.append(&mut got.0);
        if got.1 < 100 {
            break;
        }
    }
    Ok(Fetch::Data(Some(PrState {
        draft,
        conflicts,
        head,
        checks,
        runs,
        reviews,
    })))
}

#[cfg(test)]
#[path = "pr_state_tests.rs"]
pub(in crate::console) mod tests;

#[cfg(test)]
#[path = "pr_state_screen_tests.rs"]
mod screen_tests;
