//! What belongs to one head of a PR, and the small lists of one `coor digest` run (NeoTech/agent-swarm#634): the diff and the file list by the full head SHA, the labels of the linked issues in one query, and the answers that hold for a minute; GitHub REST API docs ("Get a pull request", diff media type) and GraphQL API docs.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::digest::bad;
use crate::digest_cache::name_of;
use crate::digest_github::parse_prs;
use crate::digest_graph as graph;
use crate::digest_issue_labels::is_issue_url;
use crate::digest_session::Session;
use crate::digest_session_prs::fresh;
use crate::error::CoorError;

/// The numbers of one query.
const NUMBERS: usize = 100;
/// The diffs in memory before they are written.
const PENDING_BYTES: usize = 32 * 1024 * 1024;
/// The first line of a kept diff, and of one that GitHub refuses to make.
const WHOLE: &str = "whole";
const TOO_LARGE: &str = "too large";

/// A diff or a file list that this run read. It is written only after a
/// second read of the head: a push between the list and the diff gives the
/// diff of a different head.
#[derive(Debug, Clone)]
pub(crate) struct Pending {
    number: u64,
    head: String,
    base: String,
    file: String,
    text: String,
}

/// An answer with its time.
#[derive(Debug, Serialize, Deserialize)]
struct Timed {
    at: i64,
    ok: bool,
    text: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Issues {
    at: i64,
    /// `None`: GitHub does not have the number.
    items: BTreeMap<u64, Option<Value>>,
}

/// The new path of each file of a diff, as `gh pr diff --name-only` reads
/// it from the `diff --git` lines (a name in quotes stays in quotes).
fn names_of(diff: &str) -> String {
    let mut out = String::new();
    for line in diff.lines().filter_map(|l| l.strip_prefix("diff --git ")) {
        let quoted = line.rfind(" \"b/").map(|at| (at, "\""));
        let found = quoted.or_else(|| line.rfind(" b/").map(|at| (at, "")));
        if let Some((at, quote)) = found {
            let name = line.get(at + 3 + quote.len()..).unwrap_or("");
            out.push_str(&format!("{quote}{name}\n"));
        }
    }
    out
}

fn is_sha(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Session<'_> {
    /// The head, the base and the file name of what is kept for a PR. The
    /// base is a part of the name: a PR that gets a different base has a
    /// different diff at the same head.
    fn head_file(&self, number: u64, kind: &str) -> Option<(String, String, String)> {
        let state = self.state();
        let pr = state.snapshot.as_ref()?.find(number)?;
        let head = pr["headRefOid"].as_str().filter(|sha| is_sha(sha))?;
        let base = pr["baseRefName"].as_str()?;
        let mut short = name_of(base);
        short.truncate(12);
        let file = format!("head-{number}-{head}-{short}-{kind}");
        Some((head.to_string(), base.to_string(), file))
    }

    /// The kept text for the head of a PR, or the one that `read` gives.
    fn of_head(
        &self,
        number: u64,
        kind: &str,
        read: impl Fn() -> Result<String, CoorError>,
    ) -> Result<String, CoorError> {
        let Some((head, base, file)) = self.head_file(number, kind) else {
            return read();
        };
        let known = |p: &&Pending| p.file == file;
        let pending = self
            .state()
            .pending
            .iter()
            .find(known)
            .map(|p| p.text.clone());
        if let Some(text) = pending.or_else(|| self.store().get(&file)) {
            return Ok(text);
        }
        let text = read()?;
        let size: usize = {
            let mut state = self.state();
            state.pending.push(Pending {
                number,
                head,
                base,
                file,
                text: text.clone(),
            });
            state.pending.iter().map(|p| p.text.len()).sum()
        };
        if size > PENDING_BYTES {
            self.keep_heads();
        }
        Ok(text)
    }

    /// `gh pr diff <n>`, with `--name-only` the paths in it.
    pub(crate) fn diff(
        &self,
        number: u64,
        names: bool,
        args: &[String],
    ) -> Result<String, CoorError> {
        if self.plain() {
            return self.pass(args);
        }
        let path = format!("repos/{}/pulls/{number}", self.repo());
        let text = self.of_head(number, "diff", || {
            let accept = "Accept: application/vnd.github.v3.diff";
            match self.api(&["-H", accept, &path])? {
                // 406: the diff has too many lines or files. That does not
                // change for a head, so it is kept too.
                (_, 406) => Ok(format!("{TOO_LARGE}\n")),
                (reply, _) => match reply.failed {
                    Some(err) => Err(err),
                    None => Ok(format!("{WHOLE}\n{}", reply.text)),
                },
            }
        })?;
        match text.split_once('\n') {
            Some((WHOLE, diff)) if names => Ok(names_of(diff)),
            Some((WHOLE, diff)) => Ok(diff.to_string()),
            _ => Err(bad(&format!("no diff of #{number}: it is too large"))),
        }
    }

    /// The file list of `--riders`, with the old path of a renamed file.
    pub(crate) fn files(
        &self,
        number: u64,
        read: impl Fn() -> Result<String, CoorError>,
    ) -> Result<String, CoorError> {
        if self.plain() {
            return read();
        }
        self.of_head(number, "files", read)
    }

    /// Write the new diffs and file lists whose PR still has the head and the
    /// base of the list: one request for up to 100 PRs. A PR that has a new
    /// head, or a head that GitHub does not know any more, is not written;
    /// that is no error.
    pub(crate) fn keep_heads(&self) {
        let pending = std::mem::take(&mut self.state().pending);
        let numbers: BTreeSet<u64> = pending.iter().map(|p| p.number).collect();
        let numbers: Vec<u64> = numbers.into_iter().collect();
        for part in numbers.chunks(NUMBERS) {
            let answer = self.graph(&graph::heads_query(part), None).ok();
            let Some(repo) = answer.and_then(|text| graph::repository(&text)) else {
                continue;
            };
            for item in pending.iter().filter(|p| part.contains(&p.number)) {
                let now = graph::numbered(&repo, item.number).flatten();
                if now.is_some_and(|pr| {
                    pr["headRefOid"] == item.head.as_str()
                        && pr["baseRefName"] == item.base.as_str()
                }) {
                    self.store().put(&item.file, &item.text);
                }
            }
        }
    }

    /// An answer that holds for a minute: the rules file (also that there is
    /// none) and the collaborators.
    pub(crate) fn timed(
        &self,
        args: &[String],
        read: impl Fn() -> Result<String, CoorError>,
    ) -> Result<String, CoorError> {
        if self.plain() {
            return read();
        }
        let name = format!("answer-{}", name_of(&args.join("\n")));
        let at = self.now();
        let kept = self
            .store()
            .get(&name)
            .and_then(|text| serde_json::from_str::<Timed>(&text).ok())
            .filter(|kept| fresh(kept.at, at));
        if let Some(kept) = kept {
            return if kept.ok {
                Ok(kept.text)
            } else {
                Err(CoorError::Transport(kept.text))
            };
        }
        let answer = read();
        let kept = match &answer {
            Ok(text) => Some((true, text.clone())),
            Err(err) if err.to_string().contains("HTTP 404") => {
                Some((false, "GitHub has no such file (HTTP 404)".into()))
            }
            Err(_) => None,
        };
        if let Some((ok, text)) = kept {
            if let Ok(text) = serde_json::to_string(&Timed { at, ok, text }) {
                self.store().put(&name, &text);
            }
        }
        answer
    }

    /// The issues that the PRs of the list link, by number. `None`: they
    /// could not be read together.
    fn linked(&self) -> Option<BTreeMap<u64, Option<Value>>> {
        let numbers: BTreeSet<u64> = {
            let state = self.state();
            if state.plain {
                return None;
            }
            if let Some(issues) = &state.issues {
                return Some(issues.clone());
            }
            let snapshot = state.snapshot.as_ref()?;
            let scope: Vec<&Value> = snapshot
                .prs
                .iter()
                .filter(|pr| {
                    pr["number"]
                        .as_u64()
                        .is_some_and(|n| state.scope.contains(&n))
                })
                .collect();
            let prs = parse_prs(&serde_json::to_string(&scope).ok()?, self.repo()).ok()?;
            prs.into_iter().flat_map(|pr| pr.linked).collect()
        };
        let at = self.now();
        let mut kept = self
            .store()
            .get("issues")
            .and_then(|text| serde_json::from_str::<Issues>(&text).ok())
            .filter(|kept| fresh(kept.at, at))
            .unwrap_or(Issues {
                at,
                ..Issues::default()
            });
        // A number that GraphQL cannot hold is not an issue.
        let missing: Vec<u64> = numbers
            .into_iter()
            .filter(|n| i32::try_from(*n).is_ok() && !kept.items.contains_key(n))
            .collect();
        for part in missing.chunks(NUMBERS) {
            let answer = self.graph(&graph::issues_query(part), None).ok()?;
            let repo = graph::repository(&answer)?;
            for number in part {
                let mut item = graph::numbered(&repo, *number)?.cloned();
                if let Some(item) = &mut item {
                    item["labels"] = item["labels"]["nodes"].clone();
                }
                kept.items.insert(*number, item);
            }
        }
        if !missing.is_empty() {
            if let Ok(text) = serde_json::to_string(&kept) {
                self.store().put("issues", &text);
            }
        }
        self.state().issues = Some(kept.items.clone());
        Some(kept.items)
    }

    /// `gh issue list --json number,labels`: the open issues that a PR of
    /// the list links. The digest reads the labels of no other issue.
    pub(crate) fn issue_list(&self, args: &[String]) -> Result<String, CoorError> {
        let Some(issues) = self.linked() else {
            return self.pass(args);
        };
        let open: Vec<Value> = issues
            .iter()
            .filter_map(|(number, item)| Some((number, item.as_ref()?)))
            .filter(|(number, item)| {
                item["state"] == "OPEN" && is_issue_url(&item["url"], **number)
            })
            .map(|(number, item)| json!({"number": number, "labels": item["labels"]}))
            .collect();
        Ok(json!(open).to_string())
    }

    /// `gh issue view <n> --json labels,state,url`.
    pub(crate) fn issue_view(&self, number: u64, args: &[String]) -> Result<String, CoorError> {
        let known = match &self.state().issues {
            Some(issues) => issues.get(&number).cloned(),
            None => None,
        };
        match known {
            Some(Some(item)) => Ok(item.to_string()),
            Some(None) => Err(bad(&format!("no issue #{number}"))),
            None => self.pass(args),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::names_of;

    #[test]
    fn the_names_of_a_diff_are_the_new_paths() {
        let diff = "diff --git a/a.rs b/b.rs\nrename from a.rs\n--- a/a.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-diff --git a/x b/x\n+y\ndiff --git \"a/\\303\\244.rs\" \"b/\\303\\244.rs\"\nindex 1..2\n";
        assert_eq!(names_of(diff), "b.rs\n\"\\303\\244.rs\"\n");
        assert_eq!(names_of(""), "");
    }
}
