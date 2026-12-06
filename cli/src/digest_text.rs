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
}

impl Findings {
    pub fn any(self) -> bool {
        self.blockers > 0 || self.should_fix > 0
    }
}

/// The count of one finding tag. The largest `<N> <TAG>` count wins. A tag
/// word without a count (`- BLOCKER cli/a.rs:12 ...`) counts as one: in
/// doubt, the finding is open.
fn tag_count(words: &[&str], tag: &str) -> u32 {
    let clean = |word: &str| -> String {
        word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-')
            .to_string()
    };
    let mut counted: Option<u32> = None;
    let mut bare = false;
    for (i, word) in words.iter().enumerate() {
        let word = clean(word);
        if !(word == tag || word == format!("{tag}S")) {
            continue;
        }
        match i
            .checked_sub(1)
            .and_then(|j| clean(words[j]).parse::<u32>().ok())
        {
            Some(n) => counted = Some(counted.map_or(n, |c| c.max(n))),
            None => bare = true,
        }
    }
    match counted {
        Some(n) => n,
        None => u32::from(bare),
    }
}

/// The findings of a review text: `<N> BLOCKER` and `<N> SHOULD-FIX` counts
/// (Camcraft's `Findings: <n> BLOCKER, <n> SHOULD-FIX, <n> NIT` line), a tag
/// word without a count, and a `changes requested` verdict (a blocker).
pub fn findings(text: &str) -> Findings {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut found = Findings {
        blockers: tag_count(&words, "BLOCKER"),
        should_fix: tag_count(&words, "SHOULD-FIX"),
    };
    if found.blockers == 0 && text.to_ascii_lowercase().contains("changes requested") {
        found.blockers = 1;
    }
    found
}

/// True when a review text reports a blocker.
pub fn has_blocker(text: &str) -> bool {
    findings(text).blockers > 0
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
