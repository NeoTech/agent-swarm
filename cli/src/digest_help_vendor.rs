//! Reviews by another vendor than the writer for `coor digest --help-wanted` (NeoTech/agent-swarm#622): the vendor word of an `Agent: <id> · <vendor>` line (the record lines of NeoTech/Camcraft docs/process/review.md) and the rules keys `other_vendor_reviews` and `other_vendor_wait_hours`.

use crate::digest::Gh;
use crate::digest_eval::{collect_reviews, same_login, Counted, Note, Pr};
use crate::digest_github::{parallel, read_last_commit};
use crate::digest_help_eval::{CallerIdentity, HelpKind, WantedEntry};
use crate::digest_rules::DigestRules;
use crate::digest_text::{agent_id, reviewer_marker};
use crate::error::{one_line, CoorError};

/// The known vendor words, in lower case, and the vendor that each names.
const VENDORS: [(&str, &str); 14] = [
    ("claude", "Claude"),
    ("anthropic", "Claude"),
    ("codex", "Codex"),
    ("openai", "Codex"),
    ("gpt", "Codex"),
    ("chatgpt", "Codex"),
    ("gemini", "Gemini"),
    ("google", "Gemini"),
    ("grok", "Grok"),
    ("xai", "Grok"),
    ("mistral", "Mistral"),
    ("qwen", "Qwen"),
    ("deepseek", "DeepSeek"),
    ("kimi", "Kimi"),
];

/// The vendor that the first word of a text names, in any case. The word
/// ends at the first character that is not an ASCII letter or digit:
/// `Claude`, `claude-opus-5-6)` and `Codex,` give a vendor. `None` for
/// each other word, also for an account (`mkinney`).
pub fn vendor_name(text: &str) -> Option<&'static str> {
    let word = text
        .trim_start()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .next()?;
    VENDORS
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(word))
        .map(|(_, vendor)| *vendor)
}

/// The value of `--vendor`: one known vendor word and nothing else.
pub fn parse_vendor(value: &str) -> Result<&'static str, CoorError> {
    let value = value.trim();
    let known = value.chars().all(|c| c.is_ascii_alphanumeric());
    known.then(|| vendor_name(value)).flatten().ok_or_else(|| {
        let names: Vec<&str> = VENDORS.iter().map(|(key, _)| *key).collect();
        CoorError::Usage(format!(
            "--vendor needs one of these words: {}",
            names.join(", ")
        ))
    })
}

/// The vendor of the first `Agent:` line of a text (the line that
/// crate::digest_text `agent_id` reads): the first word after the first `·`
/// when it names a vendor (`Agent: rock-jay · Claude`), else the first word
/// in parentheses that names one (`Agent: m5 triage job (Claude)`). `None`:
/// not known. An account after the `·` (`Agent: egg-mk · mkinney`) is no
/// vendor, and a vendor word in the id (`review-job-codex`) is not read.
pub fn vendor_of(text: &str) -> Option<&'static str> {
    let rest = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("Agent:"))?;
    rest.split_once('·')
        .and_then(|(_, after)| vendor_name(after))
        .or_else(|| rest.split('(').skip(1).find_map(vendor_name))
}

/// True when the wait of `other_vendor_wait_hours` is over: that time
/// passed since the newer of the opening and the last commit of the PR. An
/// unknown commit time is not over.
fn wait_over(pr: &Pr, rules: &DigestRules, now: i64) -> bool {
    let (Some(hours), Some(commit)) = (rules.other_vendor_wait_hours, pr.last_commit_at) else {
        return false;
    };
    now.saturating_sub(commit.max(pr.created_at)) >= i64::from(hours).saturating_mul(3600)
}

/// True when a review of the `reviewer` vendor counts for a PR of the
/// `writer` vendor: both are known and differ, or both are known and the
/// wait is over.
fn counts(writer: Option<&str>, reviewer: Option<&str>, wait: bool) -> bool {
    match (writer, reviewer) {
        (Some(writer), Some(reviewer)) => writer != reviewer || wait,
        _ => false,
    }
}

/// With `other_vendor_reviews`, the notes without each review record that
/// does not count by [`counts`]; `None` when the setting is off. The records
/// go before the reviews are counted, one of each agent: so a corrected
/// record of an agent counts after one that does not.
pub(crate) fn countable(
    notes: &[Note],
    pr: &Pr,
    rules: &DigestRules,
    now: i64,
) -> Option<Vec<Note>> {
    if !rules.other_vendor_reviews {
        return None;
    }
    let writer = vendor_of(&pr.body);
    let wait = wait_over(pr, rules, now);
    let kept = notes.iter().filter(|note| {
        reviewer_marker(&note.body).is_none() || counts(writer, vendor_of(&note.body), wait)
    });
    Some(kept.cloned().collect())
}

/// The end of the reason of a `review` entry with `other_vendor_reviews`:
/// how many agents have a review in `all` and none in `counted`, the
/// reviews of the [`countable`] notes. Empty when there is none.
pub(crate) fn dropped_text(pr: &Pr, all: &[Counted], counted: &[Counted]) -> String {
    let dropped = all
        .iter()
        .filter(|old| !counted.iter().any(|new| new.agent == old.agent))
        .count();
    match (vendor_of(&pr.body), dropped) {
        (None, _) => {
            "; the PR text names no vendor of the writer: no review counts (other_vendor_reviews)"
                .into()
        }
        (Some(_), 0) => String::new(),
        (Some(writer), n) => format!(
            "; {n} review(s) of the writer's vendor ({writer}) or of an unknown vendor do not count (other_vendor_reviews)"
        ),
    }
}

/// The note for a caller whose own clean review of the head names no known
/// vendor: it does not count, and the caller gets no second review of the
/// same head, so only a corrected record helps.
pub(crate) fn caller_record_note(
    pr: &Pr,
    notes: &[Note],
    collaborators: &[String],
    caller: &CallerIdentity,
    rules: &DigestRules,
) -> Option<String> {
    let me = caller.agent.as_deref()?;
    if !rules.other_vendor_reviews || vendor_of(&pr.body).is_none() {
        return None;
    }
    let (all, _) = collect_reviews(pr, notes, collaborators);
    let named = notes.iter().any(|note| {
        reviewer_marker(&note.body).is_some_and(|sha| sha.eq_ignore_ascii_case(&pr.head))
            && agent_id(&note.body).as_deref() == Some(me)
            && vendor_of(&note.body).is_some()
    });
    (!named && all.iter().any(|c| c.agent == me)).then(|| {
        format!(
            "the review of #{} by {me} names no known vendor, so it does not count (other_vendor_reviews); post the record again with `Agent: {me} · <vendor>`",
            pr.number,
            me = one_line(me)
        )
    })
}

/// True when the caller of the `caller` vendor may get the entry: each
/// kind but `review`, and with `other_vendor_reviews` a review only when it
/// would count ([`counts`]). An unknown caller vendor gets no review.
pub(crate) fn caller_may_review(
    entry: &WantedEntry,
    caller: Option<&str>,
    rules: &DigestRules,
    now: i64,
) -> bool {
    entry.kind != HelpKind::Review
        || !rules.other_vendor_reviews
        || counts(
            vendor_of(&entry.pr.body),
            caller,
            wait_over(&entry.pr, rules, now),
        )
}

/// The entries that the caller may get ([`caller_may_review`]), with a note
/// when an unknown caller vendor removed a review, or when a PR text names no
/// vendor of the writer: then no vendor can review the PR.
pub(crate) fn for_caller(
    entries: Vec<WantedEntry>,
    caller: Option<&str>,
    rules: &DigestRules,
    now: i64,
    notes_out: &mut Vec<String>,
) -> Vec<WantedEntry> {
    let (kept, removed): (Vec<WantedEntry>, Vec<WantedEntry>) = entries
        .into_iter()
        .partition(|entry| caller_may_review(entry, caller, rules, now));
    let unnamed: Vec<String> = removed
        .iter()
        .filter(|entry| vendor_of(&entry.pr.body).is_none())
        .map(|entry| format!("#{}", entry.pr.number))
        .collect();
    if !unnamed.is_empty() {
        notes_out.push(format!(
            "the text of {} names no vendor of the writer, so no review of it counts (other_vendor_reviews) and none is given; name the vendor in its Agent: line",
            unnamed.join(", ")
        ));
    }
    if caller.is_none() && !removed.is_empty() {
        notes_out.push(
            "other_vendor_reviews is on and the vendor of the caller is not known, so no review is given; give --vendor <name>".into(),
        );
    }
    kept
}

/// With `other_vendor_wait_hours`, read the time of the last commit of each
/// PR that has none yet, one read each. A read that fails leaves no time:
/// the wait of that PR is not over, and a note says so.
pub(crate) fn read_commit_times(
    repo: &str,
    prs: &mut [Pr],
    rules: &DigestRules,
    gh: Gh<'_>,
    notes_out: &mut Vec<String>,
) {
    if !rules.other_vendor_reviews || rules.other_vendor_wait_hours.is_none() {
        return;
    }
    let mut unread: Vec<&mut Pr> = prs
        .iter_mut()
        .filter(|pr| pr.last_commit_at.is_none())
        .collect();
    let numbers: Vec<u64> = unread.iter().map(|pr| pr.number).collect();
    let times = parallel(&numbers, |number| read_last_commit(repo, *number, gh));
    for (pr, time) in unread.iter_mut().zip(times) {
        match time.flatten() {
            Some(at) => pr.last_commit_at = Some(at),
            None => notes_out.push(format!(
                "the commits of #{} could not be read; its wait of other_vendor_wait_hours is not over",
                pr.number
            )),
        }
    }
}

/// The note of a PR with no `Agent:` line and a review record of the
/// account of its author: such a review is read as the author's own
/// (crate::digest_eval `collect_reviews`), so it never counts.
pub(crate) fn own_account_note(pr: &Pr, notes: &[Note]) -> Option<String> {
    if agent_id(&pr.body).is_some() {
        return None;
    }
    let own = notes
        .iter()
        .any(|note| reviewer_marker(&note.body).is_some() && same_login(&note.author, &pr.author));
    own.then(|| {
        format!(
            "#{} has no Agent: line and a review from the account of its author ({}): a review from that account does not count; add an Agent: line to the PR text, or get a review from a different account",
            pr.number,
            one_line(&pr.author)
        )
    })
}

#[cfg(test)]
#[path = "digest_help_vendor_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "digest_help_vendor_take_tests.rs"]
mod take_tests;

#[cfg(test)]
#[path = "digest_help_vendor_run_tests.rs"]
mod run_tests;
