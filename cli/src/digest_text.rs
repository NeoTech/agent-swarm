//! The text markers that `coor digest` reads (NeoTech/agent-swarm#351): the `Agent:` line, the `<!-- pr-reviewer: <sha> -->` marker and the findings of NeoTech/Camcraft docs/process/review.md, the `Maintainer:` line of its AGENTS.md ("The maintainer's word"), and the word test of "A safety PR is read from the diff".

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

/// The head of the `<!-- pr-reviewer: <sha> -->` marker. It counts only as
/// the first line that is not empty (Camcraft review.md, Review law item
/// 2): a record that quotes the marker further down is not a review.
pub fn reviewer_marker(text: &str) -> Option<String> {
    let first = text.lines().find(|line| !line.trim().is_empty())?.trim();
    let rest = first.strip_prefix("<!-- pr-reviewer:")?;
    let sha = rest.strip_suffix("-->")?.trim();
    is_sha(sha).then(|| sha.to_ascii_lowercase())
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
/// Each line is given without its leading list, quote and emphasis marks.
fn own_lines(text: &str) -> Vec<&str> {
    let mut fenced = false;
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced || line.starts_with('>') {
            continue;
        }
        out.push(line.trim_start_matches(['-', '*', '_', '#', '>', ' ']));
    }
    out
}

/// A line in lower case without the emphasis and code marks (`*`, `_`,
/// `` ` ``), for the verdict words.
fn plain(line: &str) -> String {
    line.chars()
        .filter(|c| !matches!(c, '*' | '_' | '`'))
        .collect::<String>()
        .to_ascii_lowercase()
}

/// The verdict of a line without a `Verdict:` label in front.
fn verdict_text(line: &str) -> String {
    let line = plain(line);
    match line.strip_prefix("verdict:") {
        Some(rest) => rest.trim_start().to_string(),
        None => line,
    }
}

/// True for a verdict line that starts with `Not built` (Camcraft's
/// "Not built - needs a maintainer look", `Not built: ...`, `Verdict: Not
/// built ...`). A `not built` later in a line is not the verdict.
fn not_built(line: &str) -> bool {
    verdict_text(line).starts_with("not built")
}

/// True for a clean verdict line of Camcraft's reviews, the only forms
/// that stand for a missing `Findings:` line: `Verdict: clean ...`,
/// `Verdict: Ready ...`, `Clean: ...`, `Clean - ...`, `Ready to merge ...`,
/// `Counted review of <sha>: clean ...` and `No findings`. The real texts
/// are in schema/digest-review-cases.json.
fn clean_verdict(line: &str) -> bool {
    let text = verdict_text(line);
    let labelled = plain(line).starts_with("verdict:");
    (labelled && (text.starts_with("clean") || text.starts_with("ready")))
        || [
            "clean:",
            "clean -",
            "clean.",
            "ready to merge",
            "no findings",
        ]
        .iter()
        .any(|form| text.starts_with(form))
        || (text.starts_with("counted review of ") && text.contains(": clean"))
}

/// The rest of a line after a label, in any case (`Findings:` or
/// `New findings:` of a delta review).
fn after_label<'a>(line: &'a str, labels: &[&str]) -> Option<&'a str> {
    labels.iter().find_map(|label| {
        let head = line.get(..label.len())?;
        head.eq_ignore_ascii_case(label)
            .then(|| line.get(label.len()..))
            .flatten()
    })
}

/// The count of one tag on a counts or verdict line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Count {
    /// The line does not name the tag.
    Absent,
    Value(u32),
    /// The line names the tag, but no count is next to it.
    Unreadable,
}

/// A number word of a counts line: digits, or `no` for zero. A number with
/// `#` before it is an issue reference, never a count.
fn number(word: &str) -> Option<u32> {
    let word = word
        .trim_start_matches(['*', '_', '(', ':'])
        .trim_end_matches(['*', '_', ',', '.', ';', ':', ')']);
    if word.eq_ignore_ascii_case("no") {
        return Some(0);
    }
    word.parse::<u32>().ok()
}

/// The count of the first `<TAG>` of a line, in any case and also as the
/// plural (`2 BLOCKERS`, `2 should-fixes`): `<n> <TAG>`, `no <TAG>` or
/// `<TAG>: <n>`.
fn line_count(line: &str, tag: &str) -> Count {
    let words: Vec<&str> = line.split_whitespace().collect();
    let Some(tag_at) = words.iter().position(|word| {
        let word = word
            .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-')
            .to_ascii_uppercase();
        word == tag || word == format!("{tag}S") || word == format!("{tag}ES")
    }) else {
        return Count::Absent;
    };
    let before = tag_at.checked_sub(1).and_then(|at| words.get(at));
    if let Some(n) = before.and_then(|word| number(word)) {
        return Count::Value(n);
    }
    let labelled = words
        .get(tag_at)
        .is_some_and(|word| word.trim_end_matches(['*', '_']).ends_with(':'));
    match words.get(tag_at + 1).and_then(|word| number(word)) {
        Some(n) if labelled => Count::Value(n),
        _ => Count::Unreadable,
    }
}

/// True for a verdict line that asks for changes: `Verdict: changes
/// requested` or Camcraft's one-line verdict `Needs changes before merge`.
fn requests_changes(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.starts_with("needs changes")
        || after_label(line, &["Verdict:"]).is_some_and(|rest| {
            let rest = rest.to_ascii_lowercase();
            rest.contains("changes requested") || rest.contains("needs changes")
        })
}

/// The counts of the review's own `Findings:` line (Camcraft's `Findings:
/// <n> BLOCKER, <n> SHOULD-FIX, <n> NIT`; the first one that names a tag).
/// `None` when no such line names `BLOCKER` or `SHOULD-FIX`. A `BLOCKER`
/// count that is not there or cannot be read, or a `SHOULD-FIX` that is
/// named but cannot be read, makes the findings unreadable. A `SHOULD-FIX`
/// that is not named is zero.
fn counts_line(lines: &[&str]) -> Option<Findings> {
    lines.iter().find_map(|line| {
        let rest = after_label(line, &["Findings:", "New findings:"])?;
        let blockers = line_count(rest, "BLOCKER");
        let should_fix = line_count(rest, "SHOULD-FIX");
        if blockers == Count::Absent && should_fix == Count::Absent {
            return None;
        }
        Some(read_counts((blockers, false), (should_fix, true)))
    })
}

/// The counts of the first verdict line (clean, or one that asks for
/// changes), for a review without a `Findings:` line. A `BLOCKER` that is
/// not named is zero (a verdict that asks for changes adds one later). A
/// `SHOULD-FIX` that is not named is zero only when no own line of the
/// review names one; else the findings are unreadable.
fn verdict_counts(lines: &[&str]) -> Option<Findings> {
    let line = lines
        .iter()
        .find(|line| clean_verdict(line) || requests_changes(line))?;
    let named = lines
        .iter()
        .any(|line| line.to_ascii_uppercase().contains("SHOULD-FIX"));
    Some(read_counts(
        (line_count(line, "BLOCKER"), true),
        (line_count(line, "SHOULD-FIX"), !named),
    ))
}

/// The findings of two counts. An absent count is zero only when the
/// caller says so; an unreadable count is never zero.
fn read_counts(
    (blockers, absent_blocker_is_zero): (Count, bool),
    (should_fix, absent_fix_is_zero): (Count, bool),
) -> Findings {
    let mut found = Findings::default();
    let mut read = |count: Count, absent_is_zero: bool| match count {
        Count::Value(n) => n,
        Count::Absent if absent_is_zero => 0,
        Count::Absent | Count::Unreadable => {
            found.unreadable = true;
            0
        }
    };
    let b = read(blockers, absent_blocker_is_zero);
    let s = read(should_fix, absent_fix_is_zero);
    found.blockers = b;
    found.should_fix = s;
    found
}

/// The findings of a review text, read only from the review's own lines
/// (outside quotes and code blocks): the first `Findings:` counts line, or
/// without one a clean verdict line of Camcraft's forms. A count elsewhere
/// in the text (a quote of an earlier review, a `BLOCKER:` line, `#5781.`)
/// is not read. Without either line the findings are unreadable: in doubt,
/// they are open. A verdict that asks for changes is a blocker. A verdict
/// line that starts with `Not built` is never a counted review.
pub fn findings(text: &str) -> Findings {
    let lines = own_lines(text);
    let mut found = counts_line(&lines)
        .or_else(|| verdict_counts(&lines))
        .unwrap_or(Findings {
            unreadable: true,
            ..Findings::default()
        });
    if found.blockers == 0 && lines.iter().any(|line| requests_changes(line)) {
        found.blockers = 1;
    }
    found.not_built = lines.iter().any(|line| not_built(line));
    found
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

/// Read a `Maintainer:` line for this PR. A line that still holds the
/// `<decision>` or `<his words>` template part is not his word.
pub fn maintainer_line(line: &str, pr: u64) -> Option<MaintainerLine> {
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
