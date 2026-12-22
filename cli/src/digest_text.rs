//! The text markers that `coor digest` reads (NeoTech/agent-swarm#351): the `Agent:` line, the `<!-- pr-reviewer: <sha> -->` marker and the findings of NeoTech/Camcraft docs/process/review.md, the `Maintainer:` line of its AGENTS.md ("The maintainer's word"), and the word test of "A safety PR is read from the diff".

use crate::digest_fence::unfenced;

/// Test 2 of the safety rule: a word in a changed line, a file name or a
/// hunk header (a line that starts with `+`, `-` or `@@`), in any case.
pub fn diff_hits(diff: &str, words: &[String]) -> bool {
    let words: Vec<String> = words.iter().map(|w| w.to_ascii_lowercase()).collect();
    diff.lines()
        .filter(|line| line.starts_with('+') || line.starts_with('-') || line.starts_with("@@"))
        .any(|line| {
            let line = line.to_ascii_lowercase();
            words.iter().any(|word| line.contains(word.as_str()))
        })
}

/// The agent id of the first `Agent: <id> · <account>` line of a text.
pub fn agent_id(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("Agent:")?;
        let id = rest.split('·').next()?.trim();
        (!id.is_empty()).then(|| id.to_string())
    })
}

pub fn is_sha(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn head_marker(text: &str, prefix: &str) -> Option<String> {
    let first = text.lines().find(|line| !line.trim().is_empty())?.trim();
    let rest = first.strip_prefix(prefix)?;
    let sha = rest.strip_suffix("-->")?.trim();
    is_sha(sha).then(|| sha.to_ascii_lowercase())
}

/// The head of the `<!-- pr-reviewer: <sha> -->` marker. It counts only as
/// the first line that is not empty (Camcraft review.md, Review law item
/// 2): a record that quotes the marker further down is not a review.
pub fn reviewer_marker(text: &str) -> Option<String> {
    head_marker(text, "<!-- pr-reviewer:")
}

/// The head of the `<!-- review-audit: <sha> -->` marker on its first
/// non-empty line (Camcraft review.md, Audit marker).
pub fn audit_marker(text: &str) -> Option<String> {
    head_marker(text, "<!-- review-audit:")
}

/// The open findings of a review text that hold the reviewed mark.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Findings {
    pub blockers: u32,
    pub should_fix: u32,
    /// True when the counts cannot be read for sure. In doubt, the findings
    /// are open.
    pub unreadable: bool,
    /// True when the review's own verdict line starts with `Not built`
    /// (Camcraft PR-reviewer.md: "Not built" is never a clean counted
    /// review). The PR needs a maintainer look.
    pub not_built: bool,
}

impl Findings {
    pub fn any(self) -> bool {
        self.unreadable || self.not_built || self.blockers > 0 || self.should_fix > 0
    }

    /// True when the review is not a counted review: a blocker, a `Not
    /// built` verdict or counts that cannot be read.
    pub fn stops_count(self) -> bool {
        self.unreadable || self.not_built || self.blockers > 0
    }

    /// The findings for the digest line.
    pub fn describe(self) -> String {
        if self.not_built {
            "not built - maintainer look".to_string()
        } else if self.unreadable {
            "findings unreadable".to_string()
        } else {
            format!("{} BLOCKER, {} SHOULD-FIX", self.blockers, self.should_fix)
        }
    }
}

/// The lines of the review's own text: not in a fenced code block and not
/// in a `>` quote. A quote of an earlier review is not this review's word.
/// Each line is given without its leading list, quote and emphasis marks
/// and without a number list mark (`1.`, `2)`).
fn own_lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for line in unfenced(text) {
        let line = line.trim();
        if line.starts_with('>') {
            continue;
        }
        let line = line.trim_start_matches(['-', '*', '_', '#', '>', ' ']);
        out.push(strip_list_number(line).trim_start_matches(['*', '_', ' ']));
    }
    out
}

/// A line without a number list mark in front (`1. `, `12) `).
pub(crate) fn strip_list_number(line: &str) -> &str {
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() == line.len() {
        return line;
    }
    match rest.strip_prefix(['.', ')']) {
        Some(after) if after.starts_with(' ') => after.trim_start(),
        _ => line,
    }
}

/// A line in lower case without the emphasis and code marks (`*`, `_`,
/// `` ` ``), for the verdict words.
fn plain(line: &str) -> String {
    line.chars()
        .filter(|c| !matches!(c, '*' | '_' | '`'))
        .collect::<String>()
        .to_ascii_lowercase()
}

/// The rest of a plain line after one label of words: `verdict:`,
/// `result:`, `status:`, `verdict - `, `verdict — `. `None` without such a
/// label.
fn after_word_label(line: &str) -> Option<&str> {
    let (at, sep) = [":", " - ", " — ", " – ", " -- "]
        .iter()
        .filter_map(|sep| line.find(sep).map(|at| (at, *sep)))
        .min_by_key(|(at, _)| *at)?;
    let head = line.get(..at)?.trim();
    let words = !head.is_empty()
        && head.len() <= 40
        && head.chars().all(|c| c.is_ascii_alphabetic() || c == ' ');
    words
        .then(|| line.get(at + sep.len()..).map(str::trim_start))
        .flatten()
}

/// True for an own line that starts with `Not built`, also after one label
/// of words (`Verdict:`, `Result:`, `Status:`, `Verdict — `) or a number
/// list mark: Camcraft's "Not built - needs a maintainer look" and "not
/// built: needs maintainer look at ...". A `not built` later in a line
/// (`Run: read only, not built`) is not the verdict.
fn not_built(line: &str) -> bool {
    let line = plain(line);
    line.starts_with("not built")
        || after_word_label(&line).is_some_and(|rest| rest.starts_with("not built"))
}

/// The verdict words that ask for changes.
const CHANGES: [&str; 3] = ["changes requested", "needs changes", "needs rework"];

/// True for an own verdict line that asks for changes: `Verdict: changes
/// requested`, `Verdict: needs rework`, `Status: needs changes`, or
/// Camcraft's one-line verdict `Needs changes before merge`.
fn requests_changes(line: &str) -> bool {
    let line = plain(line);
    let asks = |text: &str| CHANGES.iter().any(|words| text.starts_with(words));
    asks(&line)
        || after_word_label(&line).is_some_and(asks)
        || (line.starts_with("verdict") && CHANGES.iter().any(|words| line.contains(words)))
}

/// True for an own verdict line whose clean word is negated or asked:
/// `Ready to merge: no.`, `Clean: no.`, `Verdict: ready? No.`, `Verdict:
/// not clean`. Such a review is ambiguous: its findings are unreadable.
fn negated_verdict(line: &str) -> bool {
    let line = plain(line);
    let text = line.strip_prefix("verdict").map_or(line.as_str(), |rest| {
        rest.trim_start_matches([':', ' ', '-', '—', '–'])
    });
    if text.starts_with("not ready") || text.starts_with("not clean") {
        return true;
    }
    let Some(rest) = ["ready to merge", "ready", "clean"]
        .iter()
        .find_map(|word| text.strip_prefix(word))
    else {
        return false;
    };
    if rest.trim_start().starts_with('?') {
        return true;
    }
    let rest = rest.trim_start_matches([' ', ':', '.', ',', ';', '-', '—', '–']);
    let first = rest
        .split(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or("");
    first == "no" || first == "not"
}

/// The labels of a findings line, in the case of the real reviews.
const FINDINGS_LABELS: [&str; 2] = ["Findings:", "New findings:"];

/// True for an own line that starts with a findings label in any case
/// (`Findings:`, `**new findings:**`), canonical or not.
fn findings_labelled(line: &str) -> bool {
    let line = plain(line);
    line.starts_with("findings:") || line.starts_with("new findings:")
}

/// A count: ASCII digits only, read in full.
fn count(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// True for a remark in brackets after the `NIT` count (`inline`, `in this
/// body`; #594): no bracket in it, no finding tag and no `not built`.
fn free_remark(remark: &str) -> bool {
    const HOLDS: [&str; 4] = ["blocker", "should-fix", "should fix", "not built"];
    let lower = remark.to_ascii_lowercase();
    !remark.trim().is_empty()
        && remark.len() <= 200
        && !remark.contains(['(', ')'])
        && !HOLDS.iter().any(|word| lower.contains(word))
}

/// The counts `(BLOCKER, SHOULD-FIX)` of one canonical findings line, read
/// in full by one anchored form (NeoTech/Camcraft PR-reviewer.md: "one line
/// with the counts: `Findings: <n> BLOCKER, <n> SHOULD-FIX, <n> NIT
/// (inline)`"):
///
/// `^(Findings|New findings):\s*<n> BLOCKER,\s*<n> SHOULD-FIX,\s*<n> (new )?NIT( \(<remark>\))?\.?$`
///
/// The remark is free text with no brackets and no finding tag
/// ([`free_remark`]). The labels and the tags are only in the case and the
/// singular form of the real reviews (schema/digest-review-cases.json).
/// Each other text gives `None`.
fn canonical_counts(line: &str) -> Option<(u32, u32)> {
    let rest = FINDINGS_LABELS
        .iter()
        .find_map(|label| line.strip_prefix(label))?
        .trim_end();
    let rest = rest.strip_suffix('.').unwrap_or(rest);
    let rest = match rest.strip_suffix(')') {
        Some(open) => {
            let (counts, remark) = open.split_once(" (")?;
            if !free_remark(remark) {
                return None;
            }
            counts
        }
        None => rest,
    };
    let mut fields = rest.split(',');
    let mut field = |tags: &[&str]| -> Option<u32> {
        let (n, word) = fields.next()?.trim_start().split_once(' ')?;
        if !tags.contains(&word) {
            return None;
        }
        count(n)
    };
    let blockers = field(&["BLOCKER"])?;
    let should_fix = field(&["SHOULD-FIX"])?;
    field(&["NIT", "new NIT"])?;
    fields.next().is_none().then_some((blockers, should_fix))
}

/// True for an own line that starts with the tag word (`BLOCKER: x.rs:3`,
/// a `### BLOCKER` heading, `1. **SHOULD-FIX (...)**`), in any case and as
/// the plural.
fn starts_with_tag(line: &str, tag: &str) -> bool {
    let line = plain(line);
    let word = line
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .next()
        .unwrap_or("");
    let tag = tag.to_ascii_lowercase();
    word == tag || word == format!("{tag}s") || word == format!("{tag}es")
}

/// The counts of the review's own lines, strict: exactly one canonical
/// findings line ([`canonical_counts`]), no other own line with a findings
/// label, and no own line that starts with a tag whose count is 0. Each
/// other text is `None`: the findings are unreadable.
fn strict_counts(lines: &[&str]) -> Option<Findings> {
    let mut canonical = lines.iter().filter_map(|line| canonical_counts(line));
    let (blockers, should_fix) = canonical.next()?;
    if canonical.next().is_some() {
        return None;
    }
    if lines.iter().filter(|line| findings_labelled(line)).count() != 1 {
        return None;
    }
    let named = |tag: &str| lines.iter().any(|line| starts_with_tag(line, tag));
    if (blockers == 0 && named("BLOCKER")) || (should_fix == 0 && named("SHOULD-FIX")) {
        return None;
    }
    Some(Findings {
        blockers,
        should_fix,
        ..Findings::default()
    })
}

/// The findings of a review text, read only from the review's own lines
/// (outside quotes and code blocks), strict and fail-closed: the counts of
/// exactly one canonical findings line ([`strict_counts`]). Each other
/// text is `findings unreadable`: the review is not counted and holds the
/// mark. A clean verdict line without that line is not read, and a negated
/// clean verdict ([`negated_verdict`]) makes the findings unreadable. An
/// own verdict line that asks for changes is a blocker. An own line that
/// starts with `Not built` is never a counted review.
pub fn findings(text: &str) -> Findings {
    let lines = own_lines(text);
    let mut found = strict_counts(&lines).unwrap_or(Findings {
        unreadable: true,
        ..Findings::default()
    });
    if lines.iter().any(|line| negated_verdict(line)) {
        found.unreadable = true;
    }
    if found.blockers == 0 && lines.iter().any(|line| requests_changes(line)) {
        found.blockers = 1;
    }
    found.not_built = lines.iter().any(|line| not_built(line));
    found
}

/// True when the own lines say nothing about findings (#594): no findings
/// label, finding tag, negated or changes verdict, and no `Not built`.
pub(crate) fn no_findings_text(text: &str) -> bool {
    !own_lines(text).iter().any(|line| {
        findings_labelled(line)
            || starts_with_tag(line, "BLOCKER")
            || starts_with_tag(line, "SHOULD-FIX")
            || negated_verdict(line)
            || requests_changes(line)
            || not_built(line)
    })
}

/// True when a review text is not a counted review: a blocker, a `Not
/// built` verdict or findings that cannot be read.
pub fn has_blocker(text: &str) -> bool {
    findings(text).stops_count()
}

/// One `Maintainer: #<PR> · <full head sha> · <decision> · ...` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaintainerLine {
    /// The head, in lower case.
    pub head: String,
    /// The decision field, as written.
    pub decision: String,
}

/// The `Maintainer:` lines of a text for this PR, in the order of the text.
/// A line in a fenced code block or in a `>` quote is an example or a quote:
/// it is not his word.
pub fn maintainer_lines(text: &str, pr: u64) -> Vec<MaintainerLine> {
    unfenced(text)
        .into_iter()
        .filter_map(|line| maintainer_line(line, pr))
        .collect()
}

/// Read a `Maintainer:` line for this PR. A line that still holds the
/// `<decision>` or `<his words>` template part is not his word, and a line
/// that starts with `>` is a quote.
fn maintainer_line(line: &str, pr: u64) -> Option<MaintainerLine> {
    if line.contains("<decision>") || line.contains("<his words>") {
        return None;
    }
    let rest = line.trim().strip_prefix(&format!("Maintainer: #{pr} "))?;
    let mut fields = rest.trim_start().strip_prefix('·')?.split('·');
    let sha = fields.next()?.trim();
    if !is_sha(sha) {
        return None;
    }
    let decision = fields.next().map(str::trim).unwrap_or("").to_string();
    Some(MaintainerLine {
        head: sha.to_ascii_lowercase(),
        decision,
    })
}

/// True when the decision of a `Maintainer:` line is one of the merge
/// decisions of the rules: the whole field, in any case, without the end
/// punctuation. Each other decision ("build and review", "rework first",
/// "merge after the rework") is not a merge approval.
pub fn is_merge_decision(decision: &str, merge_decisions: &[String]) -> bool {
    let decision = decision
        .trim()
        .trim_end_matches(['.', '!'])
        .trim()
        .to_ascii_lowercase();
    !decision.is_empty()
        && merge_decisions
            .iter()
            .any(|d| d.trim().eq_ignore_ascii_case(&decision))
}
