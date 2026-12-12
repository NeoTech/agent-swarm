//! The checks of the repository on GitHub before each runner (decisions D1 and D2 of docs/decisions/304-runner-enrolment.md): the owner kind and the permission, the runner group, the fork approval policy and the workflow triggers.

use serde_json::Value;

use super::broker::Settings;
use super::github::{Call, Failure, GitHub, Scope};
use super::workflows;
use crate::channel::Channel;
use crate::error::CoorError;

/// The one fork approval policy that stops each outside contributor (D2, control 1).
const FORK_POLICY: &str = "all_external_contributors";
/// The contents API gives at most 1000 entries of a folder.
const MAX_FILES: usize = 1000;

/// Why no runner can be made now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Problem {
    /// GitHub did not answer. Try again.
    Later(Failure),
    /// A setting is wrong. `code` goes to the broker, `text` to the operator.
    Refuse { code: &'static str, text: String },
}

impl From<Failure> for Problem {
    fn from(failure: Failure) -> Problem {
        if failure.is_transient() {
            return Problem::Later(failure);
        }
        Problem::Refuse {
            code: failure.code(),
            text: CoorError::from(failure).to_string(),
        }
    }
}

impl From<Problem> for CoorError {
    fn from(problem: Problem) -> CoorError {
        match problem {
            Problem::Later(failure) => failure.into(),
            Problem::Refuse { text, .. } => CoorError::Config(text),
        }
    }
}

fn refuse(code: &'static str, text: impl Into<String>) -> Problem {
    Problem::Refuse {
        code,
        text: text.into(),
    }
}

fn is_channel(value: &Value, channel: &Channel) -> bool {
    value["full_name"]
        .as_str()
        .is_some_and(|name| name.eq_ignore_ascii_case(channel.as_str()))
}

/// The repository, as GitHub shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Site {
    pub scope: Scope,
    pub public: bool,
}

/// Find where the runners of the repository are, with the smallest permission.
pub(super) fn site(
    github: &GitHub,
    channel: &Channel,
    settings: &Settings,
) -> Result<Site, Problem> {
    let repo = github.json(&Call::Repository, None)?;
    if !is_channel(&repo, channel) {
        return Err(refuse(
            "repository",
            "GitHub has this repository under another name: make the channel again",
        ));
    }
    // An answer without the field counts as public: the checks are then the strict ones.
    let public = repo["private"].as_bool() != Some(true);
    let scope = if settings.wide_permission {
        Scope::Repository
    } else if repo["owner"]["type"].as_str() == Some("Organization") {
        one_repository_group(github, channel, settings.runner_group_id)?
    } else {
        return Err(refuse(
            "wide_permission",
            "a repository of a personal account needs the wide permission Administration (write): an admin sets coor runner config --wide-permission",
        ));
    };
    Ok(Site { scope, public })
}

/// An organization runner serves each repository of its group, so the group has this one only.
fn one_repository_group(github: &GitHub, channel: &Channel, id: u64) -> Result<Scope, Problem> {
    let group = github.json(&Call::Group(id), None)?;
    let list = github.json(&Call::GroupRepositories(id), None)?;
    let only_ours = group["visibility"].as_str() == Some("selected")
        && list["total_count"].as_u64() == Some(1)
        && list["repositories"]
            .as_array()
            .is_some_and(|repos| repos.len() == 1 && is_channel(&repos[0], channel));
    if only_ours {
        Ok(Scope::Group(id))
    } else {
        Err(refuse(
            "runner_group",
            format!("the runner group {id} must be for selected repositories and have only this one repository"),
        ))
    }
}

/// The two controls of D2 on GitHub. A private repository has no fork of an
/// outside person, and the token has no right to read its files; the
/// job-started hook on the host stays the control there.
pub(super) fn fork_controls(
    github: &GitHub,
    site: &Site,
    settings: &Settings,
) -> Result<(), Problem> {
    if !site.public {
        return Ok(());
    }
    let policy = github.json(&Call::ForkPolicy, None)?;
    if policy["approval_policy"].as_str() != Some(FORK_POLICY) {
        return Err(refuse(
            "fork_policy",
            "the repository is public: set the approval for fork pull request workflows to all external contributors (Settings, Actions, General)",
        ));
    }
    let files = match github.json(&Call::Workflows, None) {
        Ok(Value::Array(files)) => files,
        Ok(_) => return Err(refuse("workflow_trigger", "cannot read .github/workflows")),
        // No folder: no workflow.
        Err(Failure { status: 404, .. }) => return Ok(()),
        Err(failure) => return Err(failure.into()),
    };
    if files.len() >= MAX_FILES {
        return Err(refuse("workflow_trigger", "too many workflow files"));
    }
    for file in &files {
        let name = file["name"].as_str().unwrap_or_default();
        if !(name.ends_with(".yml") || name.ends_with(".yaml")) {
            continue;
        }
        let shown = crate::error::one_line(name);
        if file["type"].as_str() != Some("file") {
            let text = format!("the workflow {shown} is not a regular file");
            return Err(refuse("workflow_trigger", text));
        }
        let text = github.text(&Call::Workflow(name.into()))?;
        workflows::check(&text, &settings.labels, &settings.label_events)
            .map_err(|why| refuse("workflow_trigger", format!("the workflow {shown}: {why}")))?;
    }
    Ok(())
}
