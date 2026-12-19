//! The job rows of the presence answer and the jobs table of `coor who` and `coor job list` (NeoTech/agent-swarm#420); wire format in docs/protocol.md, section 26.

use std::fmt::Write;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::CoorError;
use crate::job_stall::valid_name;
use crate::message;

/// A running job in the presence answer. An older broker sends none.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct JobRow {
    pub owner: String,
    pub name: String,
    pub started_at: String,
    #[serde(default)]
    pub progress_at: Option<String>,
    #[serde(default)]
    pub stall_min: Option<u64>,
    #[serde(default)]
    pub limit_min: Option<u64>,
    pub stalled: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

impl JobRow {
    /// The state column: `running`, or `stalled` with the trigger.
    pub fn state(&self) -> &'static str {
        match (self.stalled, self.reason.as_deref()) {
            (false, _) => "running",
            (true, Some("over_time")) => "stalled (over time)",
            (true, _) => "stalled (no growth)",
        }
    }
    /// A row of a broker that is out of line is refused, as a bad stream row is.
    pub fn valid(&self) -> bool {
        message::is_agent_id(&self.owner)
            && valid_name(&self.name)
            && self.started_at.len() <= 40
            && !self.started_at.chars().any(char::is_control)
            && self.stalled == self.reason.is_some()
            && self
                .reason
                .as_deref()
                .is_none_or(|r| matches!(r, "no_growth" | "over_time"))
    }
}

/// The `jobs` value of the presence answer. An older broker sends none; each other value that is not a
/// list of valid rows is an error, so a bad answer never reads as "no running job".
pub fn rows(value: &Value) -> Result<Vec<JobRow>, CoorError> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    Vec::<JobRow>::deserialize(value)
        .ok()
        .filter(|jobs| jobs.iter().all(JobRow::valid))
        .ok_or_else(|| CoorError::Protocol("the presence response has invalid job data".into()))
}

/// The jobs table of `coor who` and `coor job list`; empty text without a job.
pub fn table(jobs: &[JobRow]) -> String {
    if jobs.is_empty() {
        return String::new();
    }
    let width =
        |f: fn(&JobRow) -> usize, head: &str| jobs.iter().map(f).fold(head.len(), usize::max);
    let owner = width(|j| j.owner.len(), "OWNER");
    let name = width(|j| j.name.len(), "JOB");
    let state = width(|j| j.state().len(), "STATE");
    let mut text = format!(
        "\n{:<owner$}  {:<name$}  {:<state$}  {:<24}  {:>5}  {:>5}\n",
        "OWNER", "JOB", "STATE", "STARTED_AT", "STALL", "LIMIT"
    );
    let min = |m: Option<u64>| m.map_or("-".to_owned(), |m| m.to_string());
    for job in jobs {
        let _ = writeln!(
            text,
            "{:<owner$}  {:<name$}  {:<state$}  {:<24}  {:>5}  {:>5}",
            job.owner,
            job.name,
            job.state(),
            job.started_at,
            min(job.stall_min),
            min(job.limit_min)
        );
    }
    text
}
