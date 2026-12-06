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
    /// False when the text has no `Findings:` line with a `BLOCKER` count.
    /// In doubt, the findings are open.
    pub unreadable: bool,
}

impl Findings {
    pub fn any(self) -> bool {
        self.unreadable || self.blockers > 0 || self.should_fix > 0
    }

    /// The findings for the digest line.
    pub fn describe(self) -> String {
        if self.unreadable {
            "findings unreadable".to_string()
        } else {
            format!("{} BLOCKER, {} SHOULD-FIX", self.blockers, self.should_fix)
        }
    }
}

/// The lines of the review's own text: not in a fenced code block and not
/// in a `>` quote. A quote of an earlier review is not this review's word.
/// Each line is given without its leading list and emphasis marks.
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
        out.push(line.trim_start_matches(['-', '*', '_', '#', ' ']));
    }
    out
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

/// The `<N>` before the first `<TAG>` (or `<TAG>S`) of a findings line. A
/// number with `#` before it is an issue reference, never a count.
fn line_count(line: &str, tag: &str) -> Option<u32> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let tag_at = words.iter().position(|word| {
        let word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-');
        word == tag || word == format!("{tag}S")
    })?;
    let number = words.get(tag_at.checked_sub(1)?)?;
    number
        .trim_start_matches(['*', '_', '(', ':'])
        .trim_end_matches(['*', '_', ',', '.', ';', ':', ')'])
        .parse::<u32>()
        .ok()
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

/// The findings of a review text, read only from the review's own counts
/// line (Camcraft's `Findings: <n> BLOCKER, <n> SHOULD-FIX, <n> NIT`; the
/// first one, outside quotes and code blocks) and its verdict line. A count
/// elsewhere in the text (a quote of an earlier review, a `BLOCKER:` line,
/// `#5781.`) is not read. Without a counts line that has a `BLOCKER` count,
/// the findings are unreadable: in doubt, they are open. A missing
/// `SHOULD-FIX` count is zero. A verdict that asks for changes is a blocker.
pub fn findings(text: &str) -> Findings {
    let lines = own_lines(text);
    let counts = lines
        .iter()
        .find_map(|line| after_label(line, &["Findings:", "New findings:"]));
    let mut found = match counts.and_then(|line| Some((line, line_count(line, "BLOCKER")?))) {
        Some((line, blockers)) => Findings {
            blockers,
            should_fix: line_count(line, "SHOULD-FIX").unwrap_or(0),
            unreadable: false,
        },
        None => Findings {
            unreadable: true,
            ..Findings::default()
        },
    };
    if found.blockers == 0 && lines.iter().any(|line| requests_changes(line)) {
        found.blockers = 1;
    }
    found
}

/// True when a review text reports a blocker or its findings are
/// unreadable.
pub fn has_blocker(text: &str) -> bool {
    let found = findings(text);
    found.unreadable || found.blockers > 0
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
