//! The red-main issues of `coor digest --riders` (NeoTech/agent-swarm#535): which PR a comment of such an issue names as its fix ("do not ride" list of NeoTech/Camcraft docs/process/merge.md, "Train riders"); GitHub CLI manual (`gh issue list`, `gh api`).

use serde_json::Value;

use crate::digest::{bad, words, Gh};
use crate::digest_riders_github::text_of;
use crate::error::CoorError;

/// The limit of the issue search. A list of this size can be cut.
const RED_LIMIT: usize = 100;

/// The open issues that say that the base is red, each with the text of
/// its body and its comments. A list that can be cut is an error: the issue that it does
/// not show can name a PR as its fix.
pub(crate) fn read_red_main(
    repo: &str,
    title: &str,
    gh: Gh<'_>,
) -> Result<Vec<(u64, String)>, CoorError> {
    let search = format!("{title} in:title");
    let limit = RED_LIMIT.to_string();
    let list = words(&[
        "issue",
        "list",
        "--repo",
        repo,
        "--state",
        "open",
        "--search",
        &search,
        "--limit",
        &limit,
        "--json",
        "number,title,body",
    ]);
    let issues: Vec<Value> = serde_json::from_str(&gh(&list)?).map_err(|_| bad("no issue list"))?;
    if issues.len() >= RED_LIMIT {
        return Err(bad(&format!(
            "{RED_LIMIT} open issues for the red main title, the limit; the list can be cut"
        )));
    }
    let mut out = Vec::new();
    for issue in &issues {
        let named = text_of(issue, "title")
            .to_ascii_lowercase()
            .contains(&title.to_ascii_lowercase());
        let Some(number) = issue["number"].as_u64().filter(|_| named) else {
            continue;
        };
        let path = format!("repos/{repo}/issues/{number}/comments");
        let jq = ".[] | (.body // \"\")";
        let comments = gh(&words(&["api", "--paginate", &path, "--jq", jq]))?;
        // The body of the issue can name the fix too (NeoTech/agent-swarm#572).
        out.push((number, format!("{}\n{comments}", text_of(issue, "body"))));
    }
    Ok(out)
}

fn tokens(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect()
}

/// True when the words before a PR number say that it is not the fix:
/// `unrelated to #30`, `not related to PR #30`, `the fix is not #30`, also
/// for a later number of the same list (`unrelated to #29 and #30`).
fn denied_before(before: &str) -> bool {
    let mut words = tokens(before);
    loop {
        while words.last().is_some_and(|w| matches!(*w, "pr" | "prs")) {
            words.pop();
        }
        let joined = matches!(words.as_slice(), [.., number, "and" | "or"]
            if number.bytes().all(|b| b.is_ascii_digit()));
        if !joined {
            break;
        }
        words.truncate(words.len().saturating_sub(2));
    }
    matches!(
        words.as_slice(),
        [.., "unrelated", "to"]
            | [.., "not", "related", "to"]
            | [.., "independent", "of"]
            | [.., "is" | "was", "not"]
    )
}

/// True when the words after a PR number say that it is not the fix: `#30
/// is unrelated`, `#30 is not the fix`, `#30 is not a fix`, `#30 does not
/// fix it`. `#30 is not a rider` says nothing about the fix.
fn denied_after(after: &str) -> bool {
    matches!(
        tokens(after).as_slice(),
        ["is", "unrelated", ..]
            | ["is", "not", "related", ..]
            | ["is", "not", "the" | "a", "fix", ..]
            | ["does", "not", "fix", ..]
    )
}

/// True when a comment names this PR (`#<number>` or `/pull/<number>`, and
/// no longer number) and does not say there that it is not the fix. In
/// doubt, a named PR is the fix: a fix must not ride a train.
pub(crate) fn names_fix(text: &str, number: u64) -> bool {
    let text = text.to_ascii_lowercase();
    let keys = [format!("#{number}"), format!("/pull/{number}")];
    text.split(['\n', '.', ';', '!', '?']).any(|sentence| {
        keys.iter().any(|key| {
            sentence.match_indices(key.as_str()).any(|(at, _)| {
                let before = sentence.get(..at).unwrap_or("");
                let after = sentence.get(at + key.len()..).unwrap_or("");
                !after.starts_with(|c: char| c.is_ascii_digit())
                    && !denied_before(before)
                    && !denied_after(after)
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pr_that_a_comment_calls_unrelated_is_not_the_fix() {
        let text = "Unrelated to #30. Fix is #31.";
        assert!(!names_fix(text, 30) && names_fix(text, 31));
        for other in [
            "This is not related to PR #30",
            "independent of #30",
            "The fix is not #30, #31 is",
            "Unrelated to #29 and PR #30",
            "#30 is unrelated",
            "#30 is not the fix",
            "#30 is not a fix for this",
            "#30 does not fix it",
            "see #300",
        ] {
            assert!(!names_fix(other, 30), "{other}");
        }
        assert!(names_fix("The fix is not #30, #31 is", 31));
    }

    #[test]
    fn in_doubt_a_named_pr_is_the_fix() {
        for fix in [
            "the fix is #30.",
            "PR #30 opened",
            "Fix: https://github.com/o/r/pull/30",
            "The old fix #29 is closed. New PR: #30",
            "Do not merge others before #30",
            "Unrelated to #30.\nCorrection: #30 is the fix",
            "unrelated to the flake, #30 fixes it",
            // NeoTech/agent-swarm#572: only `not a fix` denies the fix.
            "#30 is not a rider because it fixes main.",
            "#30 is not a candidate for the train",
        ] {
            assert!(names_fix(fix, 30), "{fix}");
        }
    }
}
