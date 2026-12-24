//! The writers of a PR for `coor digest --help-wanted` (NeoTech/agent-swarm#590): an agent that wrote a commit of a PR is not independent (NeoTech/Camcraft docs/process/review.md, "Review law"), so it gets no review and no audit of it. Read from the writer record of NeoTech/Camcraft `issue-claims` (references/ownership.md) and from the `Agent:` lines of the commit messages (GitHub REST docs, "List commits on a pull request").

use crate::digest::{words, Gh};
use crate::digest_eval::{same_login, Note};
use crate::digest_github::parallel;
use crate::digest_help_eval::{CallerIdentity, HelpKind, WantedEntry};
use crate::error::CoorError;

/// The message of each commit.
pub(crate) const COMMIT_MESSAGES_JQ: &str = ".[] | (.commit.message // \"\")";

/// True when a line of the text names this agent after the key: the first
/// word of `Agent: <id> · <account>`, also with a remark after the id.
fn agent_line(text: &str, agent: &str) -> bool {
    text.lines().any(|line| {
        line.trim()
            .strip_prefix("Agent:")
            .and_then(|rest| rest.split_whitespace().next())
            == Some(agent)
    })
}

/// True when the `Owner:` line names this agent. Its form is free
/// (`<login> / <session> / <worker>`), so each word of it is compared.
fn owner_line(text: &str, agent: &str) -> bool {
    text.lines().any(|line| {
        line.trim().strip_prefix("Owner:").is_some_and(|rest| {
            rest.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')))
                .any(|word| word == agent)
        })
    })
}

/// True for a comment that starts a writer or takeover record.
fn is_writer_record(text: &str) -> bool {
    text.lines().any(|line| {
        line.trim()
            .strip_prefix("<!-- ownership:")
            .and_then(|rest| rest.strip_suffix("-->"))
            .is_some_and(|role| matches!(role.trim(), "writer" | "takeover"))
    })
}

/// True when a writer record of a collaborator on the PR names the caller.
/// A released record counts too: the agent wrote on the branch.
pub(crate) fn has_writer_record(
    notes: &[Note],
    collaborators: &[String],
    caller: &CallerIdentity,
) -> bool {
    let Some(agent) = caller.agent.as_deref() else {
        return false;
    };
    notes.iter().any(|note| {
        is_writer_record(&note.body)
            && collaborators.iter().any(|c| same_login(c, &note.author))
            && (owner_line(&note.body, agent) || agent_line(&note.body, agent))
    })
}

/// Remove each review and audit of a PR with a commit message that names
/// the caller. One read for each such entry, only when the agent id of the
/// caller is known. When the read fails, the entry is removed with a note:
/// in doubt the caller is not independent. A takeover stays: a writer can
/// continue its own work.
pub(crate) fn drop_commit_writers(
    repo: &str,
    entries: Vec<WantedEntry>,
    caller: &CallerIdentity,
    gh: Gh<'_>,
    notes_out: &mut Vec<String>,
) -> Vec<WantedEntry> {
    let Some(agent) = caller.agent.as_deref() else {
        return entries;
    };
    let wrote = parallel(&entries, |entry| -> Result<bool, CoorError> {
        if entry.kind == HelpKind::Takeover {
            return Ok(false);
        }
        let path = format!("repos/{repo}/pulls/{}/commits", entry.pr.number);
        let call = ["api", "--paginate", &path, "--jq", COMMIT_MESSAGES_JQ];
        let text = gh(&words(&call))?;
        Ok(agent_line(&text, agent))
    });
    let mut kept = Vec::new();
    for (entry, wrote) in entries.into_iter().zip(wrote) {
        match wrote {
            Some(Ok(false)) => kept.push(entry),
            Some(Ok(true)) => {}
            Some(Err(_)) | None => notes_out.push(format!(
                "the commit messages of #{} could not be read; it is not listed, because {agent} can be a writer of it",
                entry.pr.number
            )),
        }
    }
    kept
}

#[cfg(test)]
#[path = "digest_help_writer_tests.rs"]
mod tests;
