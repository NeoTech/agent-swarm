//! PR leases of the terminal console (issue #293): an `issue:N` lease on a pull request shows as `pr:N` with its title and link, and a `file:` lease shows its linked pull request (issue #425); GitHub REST "Get an issue" (`pull_request` field), the rules of worker/src/web_console_github.ts.
use super::{doing::issue_number, extras, model::Model};
use ratatui::text::Line;
use serde_json::Value;
use std::time::Instant;

/// The most issue numbers kept from one PR body; the web console keeps the same.
const MAX_REFS: usize = 10;
/// The keywords before `#N` that reference an issue (schema/pr-lease-refs.json).
const KEYWORDS: [&str; 11] = [
    "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved", "ref",
    "refs",
];

/// A word character of a JavaScript regular expression `\b`.
fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// True when the text before a `#` ends with a keyword, an optional colon and white space.
fn keyword_before(before: &str) -> bool {
    let trimmed = before.trim_end();
    if trimmed.len() == before.len() {
        return false;
    }
    let trimmed = trimmed.strip_suffix(':').unwrap_or(trimmed);
    let start = trimmed
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_ascii_alphabetic())
        .last()
        .map_or(trimmed.len(), |(index, _)| index);
    let keyword = &trimmed[start..];
    !trimmed[..start].chars().next_back().is_some_and(word)
        && KEYWORDS.contains(&keyword.to_ascii_lowercase().as_str())
}

/// The issue numbers that a PR body closes or names, in body order, each once, at most 10.
pub(super) fn refs(body: Option<&str>) -> Vec<u64> {
    let mut out = Vec::new();
    let Some(body) = body else { return out };
    for (index, _) in body.match_indices('#') {
        let after = &body[index + 1..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        let next_is_word = after[digits..].chars().next().is_some_and(word);
        if digits == 0 || digits > 10 || after.starts_with('0') || next_is_word {
            continue;
        }
        if !keyword_before(&body[..index]) {
            continue;
        }
        if let Ok(number) = after[..digits].parse::<u64>() {
            if !out.contains(&number) {
                out.push(number);
            }
        }
        if out.len() == MAX_REFS {
            break;
        }
    }
    out
}

/// The holder of a lease; an older broker names it `agent` (the web `holder()` rule).
fn holder(lease: &Value) -> Option<&str> {
    lease["holder"].as_str().or_else(|| lease["agent"].as_str())
}

/// The pull request that a `file:` lease names (issue #425), for example the lease `file:pr/<N>` of
/// the agent that drives PR N. It is a pull request of the channel repository, whatever the path says.
pub(super) fn file_pr(lease: &Value) -> Option<u64> {
    lease["key"].as_str()?.strip_prefix("file:")?;
    lease["pr"].as_u64().filter(|number| *number > 0)
}

/// True for an `owner/repo` channel that can be part of a GitHub URL.
fn repo_path(channel: &str) -> bool {
    let mut parts = channel.split('/');
    let (Some(owner), Some(repo), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let ok = |part: &str, extra: &[char]| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || extra.contains(&c))
    };
    ok(owner, &['-']) && ok(repo, &['-', '.', '_']) && !matches!(repo, "." | "..")
}

impl Model {
    /// The PR number of an `issue:N` key when the GitHub reader says that N is a pull request.
    pub(super) fn pr_number(&self, key: &str) -> Option<u64> {
        let number = issue_number(key)?;
        self.doing
            .github
            .get(number, Instant::now())
            .filter(|issue| issue.pr)
            .map(|_| number)
    }
    /// The PR that a lease is on: an `issue:N` lease on a pull request, or the link of a `file:` lease.
    pub(super) fn lease_pr(&self, lease: &Value) -> Option<u64> {
        self.pr_number(lease["key"].as_str().unwrap_or(""))
            .or_else(|| file_pr(lease))
    }
    /// The key as the console shows it: `pr:N` for a lease on a pull request.
    pub(super) fn shown_key(&self, key: &str) -> String {
        self.pr_number(key)
            .map_or_else(|| key.to_owned(), |number| format!("pr:{number}"))
    }
    /// The lease line text: `pr:N <title> | 3 min` for a PR, `file:<path> → pr:N <title> | 3 min` for
    /// a file lease with a linked PR, else the plain key line.
    pub(super) fn lease_text(&self, lease: &Value, now: i64) -> String {
        let text = extras::lease_text(lease, now);
        let key = lease["key"].as_str().unwrap_or("");
        let Some(number) = self.lease_pr(lease) else {
            return text;
        };
        // Issue #425: the path of a file lease is its identity, so it stays before the PR.
        let path = if file_pr(lease).is_some() {
            format!("{key} → ")
        } else {
            String::new()
        };
        let title = self
            .doing
            .github
            .get(number, Instant::now())
            .map_or("", |issue| issue.title.as_str());
        let rest = text.strip_prefix(key).unwrap_or(&text);
        let title = if title.is_empty() {
            String::new()
        } else {
            format!(" {title}")
        };
        // Issue #388: the blocker state follows the PR number.
        let state = self
            .pr_blocker(number)
            .map_or_else(String::new, |state| format!(" [{state}]"));
        format!("{path}pr:{number}{state}{title}{rest}")
    }
    /// The GitHub link of a PR lease: `https://github.com/<channel>/pull/<N>`.
    pub(super) fn pr_url(&self, lease: &Value) -> Option<String> {
        self.github_url("pull", self.lease_pr(lease)?)
    }
    /// `https://github.com/<channel>/<kind>/<number>`, when the channel is a repository.
    pub(super) fn github_url(&self, kind: &str, number: u64) -> Option<String> {
        if !repo_path(&self.channel) {
            return None;
        }
        // Display text only; the checked builder still refuses a token in it.
        crate::url_check::checked_url(format!(
            "https://github.com/{}/{kind}/{number}",
            self.channel
        ))
        .ok()
    }
    /// One line of the Leases view: `[↳ ]<lease text> | <holder>[ | <PR link>]`.
    pub(super) fn lease_panel_line(&self, lease: &Value, grouped: bool, now: i64) -> Line<'static> {
        let link = self.pr_url(lease).map(|link| format!(" | {link}"));
        let text = format!(
            "{}{} | {}{}",
            if grouped { "↳ " } else { "" },
            self.lease_text(lease, now),
            self.display(lease["holder"].as_str().unwrap_or("")),
            link.unwrap_or_default()
        );
        self.lease_line(text, lease, self.lease_tone(lease, now))
    }
    /// The leases in show order: a PR lease follows the issue lease of the same holder that it
    /// references (its body refs or the `pr` of the issue lease). True marks a grouped PR lease.
    pub(super) fn grouped<'a>(&self, leases: &[&'a Value]) -> Vec<(&'a Value, bool)> {
        let at = Instant::now();
        let anchor_of = |lease: &Value| {
            let number = self.pr_number(lease["key"].as_str().unwrap_or(""))?;
            let refs = self.doing.github.get(number, at).map(|issue| &issue.refs)?;
            leases.iter().position(|other| {
                let key = other["key"].as_str().unwrap_or("");
                !std::ptr::eq(*other, lease)
                    && holder(other).is_some_and(|id| Some(id) == holder(lease))
                    && self.pr_number(key).is_none()
                    && issue_number(key).is_some_and(|issue| {
                        refs.contains(&issue) || other["pr"].as_u64() == Some(number)
                    })
            })
        };
        let anchors: Vec<Option<usize>> = leases.iter().map(|lease| anchor_of(lease)).collect();
        let mut order = Vec::with_capacity(leases.len());
        for (index, lease) in leases.iter().enumerate() {
            if anchors[index].is_some() {
                continue;
            }
            order.push((*lease, false));
            for (grouped, anchor) in leases.iter().zip(&anchors) {
                if *anchor == Some(index) {
                    order.push((*grouped, true));
                }
            }
        }
        order
    }
}

/// The issue numbers of all live `issue:N` leases: the reader tells PR or issue.
pub(super) fn lease_numbers(leases: &[&Value]) -> Vec<u64> {
    leases
        .iter()
        .filter_map(|lease| issue_number(lease["key"].as_str().unwrap_or("")))
        .collect()
}

#[cfg(test)]
#[path = "pr_lease_tests.rs"]
mod tests;
