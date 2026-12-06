//! The agent id pattern of the channel notes (NeoTech/agent-swarm#338); grammar in docs/protocol.md, section 27. The broker has the same rule in worker/src/agent_pattern.ts.

/// The longest pattern, in characters.
pub const MAX_PATTERN_LENGTH: usize = 64;

/// One part of a pattern: literal text, or a placeholder (`None`) that
/// matches one or more name characters.
type Part = Option<String>;

fn placeholder(rest: &str) -> Option<usize> {
    let body = rest.strip_prefix('<')?;
    let end = body.find('>')?;
    let name = &body[..end];
    let mut bytes = name.bytes();
    let first_ok = bytes.next().is_some_and(|b| b.is_ascii_lowercase());
    let rest_ok = bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    (first_ok && rest_ok && name.len() <= 20).then_some(end + 2)
}

fn parts(pattern: &str) -> Option<Vec<Part>> {
    if pattern.is_empty() || pattern.len() > MAX_PATTERN_LENGTH {
        return None;
    }
    let mut out: Vec<Part> = Vec::new();
    let mut rest = pattern;
    while let Some(c) = rest.chars().next() {
        if let Some(len) = placeholder(rest) {
            if matches!(out.last(), Some(None)) {
                return None;
            }
            out.push(None);
            rest = &rest[len..];
            continue;
        }
        if !(c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-')) {
            return None;
        }
        match out.last_mut() {
            Some(Some(text)) => text.push(c),
            _ => out.push(Some(c.to_string())),
        }
        rest = &rest[1..];
    }
    Some(out)
}

/// True for a text that is a valid pattern.
pub fn is_agent_pattern(text: &str) -> bool {
    parts(text).is_some()
}

fn name_char(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-')
}

/// True when `name` matches `pattern`. The check is a table of (part,
/// position) pairs, so its time is at most parts × length². A text that is
/// not a pattern matches nothing.
pub fn matches(pattern: &str, name: &str) -> bool {
    let Some(list) = parts(pattern) else {
        return false;
    };
    let bytes = name.as_bytes();
    if bytes.len() > 64 {
        return false;
    }
    let mut reach: Vec<bool> = (0..=bytes.len()).map(|i| i == 0).collect();
    for part in &list {
        let mut next = vec![false; bytes.len() + 1];
        for start in 0..=bytes.len() {
            if !reach[start] {
                continue;
            }
            match part {
                Some(text) => {
                    if bytes[start..].starts_with(text.as_bytes()) {
                        next[start + text.len()] = true;
                    }
                }
                None => {
                    let mut end = start;
                    while end < bytes.len() && name_char(bytes[end]) {
                        end += 1;
                        next[end] = true;
                    }
                }
            }
        }
        reach = next;
    }
    reach[bytes.len()]
}

/// The part of an agent id that the pattern checks: the alias of a GitHub
/// login id (`gh-<account>.<alias>`), else the whole id. A login id without
/// an alias gives `None`: it has no name to check.
pub fn subject(agent: &str) -> Option<&str> {
    let Some(rest) = agent.strip_prefix("gh-") else {
        return Some(agent);
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let (account, tail) = rest.split_at(digits);
    if account.is_empty() || account.starts_with('0') {
        return Some(agent);
    }
    match tail {
        "" => None,
        _ => match tail.strip_prefix('.') {
            Some(alias) if !alias.is_empty() => Some(alias),
            _ => Some(agent),
        },
    }
}

/// True when the agent id passes the pattern.
pub fn fits(pattern: &str, agent: &str) -> bool {
    subject(agent).is_some_and(|name| matches(pattern, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar() {
        for good in ["<login>-<host>-<tool>", "ci-bot", "w.<n>_<m>"] {
            assert!(is_agent_pattern(good), "{good}");
        }
        for bad in [
            "",
            "<a><b>",
            "<A>",
            "<>",
            "<a",
            "a>",
            "a b",
            "é",
            "<a_very_long_placeholder_name>",
        ] {
            assert!(!is_agent_pattern(bad), "{bad}");
        }
        assert!(!is_agent_pattern(&"x".repeat(65)));
    }

    #[test]
    fn matching_and_the_login_alias() {
        let form = "<login>-<host>-<tool>";
        for good in ["mk-m5-claude", "mike-k-m5-codex", "a-b-c"] {
            assert!(matches(form, good), "{good}");
        }
        for bad in ["worker-one", "a--c", "-b-c", "a-b-", "a-b-c.review", "abc"] {
            assert!(!matches(form, bad), "{bad}");
        }
        assert!(matches("ci-bot", "ci-bot") && !matches("ci-bot", "ci-bot2"));
        assert_eq!(subject("gh-123.mk-m5-claude"), Some("mk-m5-claude"));
        assert_eq!(subject("gh-123"), None);
        assert_eq!(subject("gh-0123"), Some("gh-0123"));
        assert_eq!(subject("coor338-mkinney"), Some("coor338-mkinney"));
        assert!(fits(form, "gh-1.mk-m5-claude") && !fits(form, "gh-1"));
        assert!(!fits(form, "coor338-mkinney"));
    }

    #[test]
    fn many_placeholders_stay_fast() {
        let start = std::time::Instant::now();
        let pattern = "<a>-<b>-<c>-<d>-<e>-<f>-<g>-<h>-<i>-<j>-<k>-<l>-<m>";
        assert!(!matches(pattern, &format!("{}.", "a-".repeat(31))));
        assert!(start.elapsed() < std::time::Duration::from_secs(1));
    }

    #[test]
    fn random_input_never_panics_and_a_literal_matches_only_itself() {
        let alphabet = ['a', 'b', '-', '_', '.', '<', '>', 'x', 'Z', ' ', '\0', 'é'];
        let mut seed: u64 = 338;
        let mut next = |n: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % n
        };
        for _ in 0..2000 {
            let len = next(20);
            let pattern: String = (0..len).map(|_| alphabet[next(alphabet.len())]).collect();
            let len = next(20);
            let id: String = (0..len).map(|_| alphabet[next(alphabet.len())]).collect();
            let matched = matches(&pattern, &id);
            if !is_agent_pattern(&pattern) {
                assert!(!matched);
            } else if !pattern.contains('<') {
                assert_eq!(matched, pattern == id);
            }
        }
    }
}
