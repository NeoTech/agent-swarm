//! The text markers that `coor digest` reads (NeoTech/agent-swarm#351): the `Agent:` line, the `<!-- pr-reviewer: <sha> -->` marker and the blocker count of NeoTech/Camcraft docs/process/review.md, and the word test of "A safety PR is read from the diff".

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

/// The head of a `<!-- pr-reviewer: <sha> -->` marker.
pub fn reviewer_marker(text: &str) -> Option<String> {
    let start = text.find("<!-- pr-reviewer:")? + "<!-- pr-reviewer:".len();
    let rest = &text[start..];
    let end = rest.find("-->")?;
    let sha = rest[..end].trim();
    is_sha(sha).then(|| sha.to_ascii_lowercase())
}

/// True when a review text reports a blocker (`<N> BLOCKER` with N > 0).
pub fn has_blocker(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.windows(2).any(|pair| {
        pair[1]
            .trim_end_matches([',', '.', ';'])
            .starts_with("BLOCKER")
            && pair[0].parse::<u32>().is_ok_and(|n| n > 0)
    })
}
