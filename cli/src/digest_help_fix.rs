//! The strict reader of "this PR is the fix of the red main" for the order of `coor digest --help-wanted` (NeoTech/agent-swarm#590). `names_fix` of crate::digest_riders_red takes each named PR in doubt, which is the safe side for `--riders`; here a wrong hit puts a wrong PR first, so a comment must call the PR the fix.

/// Words that make a statement about a fix a different one: `not the fix`,
/// `reverted the fix #30`, `#30 needs a fix`.
const DENY: [&str; 12] = [
    "broke",
    "needs",
    "no",
    "not",
    "old",
    "previous",
    "revert",
    "reverted",
    "reverts",
    "unrelated",
    "without",
    "wrong",
];
/// The words after the number that keep it the subject of a fix: `#30 is
/// the fix`, `#30 will fix it`. Each other first word makes a different
/// statement: `#30 blocks the fix #31`.
const LINK: [&str; 11] = [
    "is", "was", "will", "would", "should", "can", "could", "must", "may", "does", "also",
];
/// The words after a fix word that make the next number the object of the
/// fix: in `the fix for #30`, #30 is broken and the fix is a different PR.
const OBJECT: [&str; 4] = ["for", "of", "to", "against"];
/// How many words after the number can say that it is the fix: `#30 is the
/// fix`, `#30 will fix it`.
const AFTER: usize = 3;

/// True for `#29` and `camcraft#29`. A bare number (`run 512`) is no PR.
fn is_number(word: &str) -> bool {
    word.rsplit_once('#')
        .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn tokens(text: &str) -> Vec<&str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
        .filter(|word| !word.is_empty())
        .collect()
}

/// The clauses of a text. A mark ends a clause only before a space or the
/// end, so that `github.com` stays whole.
fn clauses(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for (at, c) in text.char_indices() {
        let next = at + c.len_utf8();
        let after = text.get(next..).unwrap_or("");
        let open = after.chars().next().is_none_or(char::is_whitespace);
        if c == '\n' || (matches!(c, '.' | ',' | ';' | '!' | '?') && open) {
            out.push(text.get(start..at).unwrap_or(""));
            start = next;
        }
    }
    out.push(text.get(start..).unwrap_or(""));
    out
}

fn is_fix(word: &str) -> bool {
    matches!(word, "fix" | "fixes" | "fixed" | "fixing" | "hotfix")
}

fn says_fix(words: &[&str]) -> bool {
    words.iter().any(|w| is_fix(w)) && !words.iter().any(|w| DENY.contains(w))
}

/// True when the words after the number say that it is the fix: the number
/// is the subject, and a fix word or a word of [`LINK`] comes first.
fn after_says_fix(words: &[&str]) -> bool {
    words
        .first()
        .is_some_and(|first| is_fix(first) || LINK.contains(first))
        && says_fix(words)
}

/// True when the number after these words is the object of the fix: a word
/// of [`OBJECT`] comes after the last fix word, and no word of [`LINK`]
/// comes after it. `the fix for #30` is about #30; `the fix for the red
/// main is #30` calls #30 the fix.
fn is_object(words: &[&str]) -> bool {
    let Some(at) = words.iter().rposition(|w| is_fix(w)) else {
        return false;
    };
    let rest = words.get(at + 1..).unwrap_or(&[]);
    rest.first().is_some_and(|w| OBJECT.contains(w)) && !rest.iter().any(|w| LINK.contains(w))
}

/// True when the words before the number call it the fix. In `the fix for
/// #30 is #31`, [`before`] reads past `#30 is`, and #31 is the fix. When the
/// number before is the subject of the fix, the fix words are its own: in
/// `#31 fixes the regression of #30`, #30 is not the fix.
fn before_says_fix(head: &str) -> bool {
    if last_number_end(head)
        .is_some_and(|end| after_says_fix(&after(head.get(end..).unwrap_or(""))))
    {
        return false;
    }
    let (words, linked) = before(head);
    says_fix(&words) && (linked || !is_object(&words))
}

/// The byte position after the last `#<digits>` of the text that is a whole
/// word, as [`is_number`] reads it.
fn last_number_end(text: &str) -> Option<usize> {
    text.match_indices('#').rev().find_map(|(at, _)| {
        let rest = text.get(at + 1..)?;
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let end = at + 1 + digits;
        let whole = !text
            .get(end..)
            .and_then(|t| t.chars().next())
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '#');
        (digits > 0 && whole).then_some(end)
    })
}

/// The words before the number, back to the number before it, and true when
/// it read past `<number> <link word>`. A list has one statement: in `the
/// fixes are #29 and #30`, both are the fix.
fn before(text: &str) -> (Vec<&str>, bool) {
    let mut words = tokens(text);
    loop {
        while matches!(words.last(), Some(&("pr" | "prs"))) {
            words.pop();
        }
        let joined = matches!(words.as_slice(), [.., n, "and" | "or"] if is_number(n));
        if !joined {
            break;
        }
        words.truncate(words.len().saturating_sub(2));
    }
    let links = words.iter().rev().take_while(|w| LINK.contains(w)).count();
    let linked = links > 0
        && words
            .len()
            .checked_sub(links + 1)
            .and_then(|at| words.get(at))
            .is_some_and(|w| is_number(w));
    if linked {
        words.truncate(words.len() - links - 1);
    }
    let from = words
        .iter()
        .rposition(|w| is_number(w))
        .map_or(0, |i| i + 1);
    (words.split_off(from), linked)
}

/// The words after the number, up to the next number or an opening bracket.
fn after(text: &str) -> Vec<&str> {
    let text = text.split('(').next().unwrap_or("");
    tokens(text)
        .into_iter()
        .take_while(|w| !is_number(w))
        .take(AFTER)
        .collect()
}

/// True when a clause of the text calls this PR (`#<number>` or
/// `/pull/<number>`) the fix, before or after the number.
pub(crate) fn is_called_fix(text: &str, number: u64) -> bool {
    let text = text.to_ascii_lowercase();
    let keys = [format!("#{number}"), format!("/pull/{number}")];
    clauses(&text).into_iter().any(|clause| {
        keys.iter().any(|key| {
            clause.match_indices(key.as_str()).any(|(at, _)| {
                let head = clause.get(..at).unwrap_or("");
                let tail = clause.get(at + key.len()..).unwrap_or("");
                if tail.starts_with(|c: char| c.is_ascii_digit()) {
                    return false;
                }
                // The address in front of `/pull/<number>` or of
                // `<owner>/<repo>#<number>` is no statement.
                let word = head
                    .rfind(|c: char| c.is_whitespace() || c == '(')
                    .map_or(0, |i| i + 1);
                let head = head.get(..word).unwrap_or("");
                let after = after(tail);
                let denied = after.iter().any(|w| DENY.contains(w));
                (before_says_fix(head) && !denied) || after_says_fix(&after)
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_that_calls_the_pr_the_fix_counts() {
        for text in [
            "The fix is #30.",
            "Fix: #30",
            "fix: https://github.com/o/r/pull/30",
            "The fix for the red main is PR #30",
            "The fix of run 512 is NeoTech/Camcraft#30.",
            "The fix (#30) is open",
            "Unrelated to the flake, #30 fixes it",
            "#30 is the fix",
            "#30 will fix it",
            "PRs #29 and #30 are open. The fixes are #29 and #30",
            "Broken by #29 (fix: #30)",
            "Unrelated to #30.\nCorrection: #30 is the fix",
            // Review of PR 615 at 34fa5eff: #30 is the fix of #29.
            "The fix for #29 is #30",
        ] {
            assert!(is_called_fix(text, 30), "{text}");
        }
    }

    #[test]
    fn a_comment_that_only_names_the_pr_does_not_count() {
        // The text of NeoTech/Camcraft#7876 in the report of #590.
        let real = "the posted NC change is the intended one of #7372 (#7381, reverted by #7611, back with #7397)";
        for number in [7372, 7381, 7611, 7397] {
            assert!(!is_called_fix(real, number), "{number}");
        }
        for text in [
            "PR #30 opened",
            "Do not merge others before #30",
            "The fix is not #30, #31 is",
            "#30 is not the fix",
            "#30 does not fix it",
            "#30 needs a fix",
            "Broken by #30 (fix: #31)",
            "Broken by #30, the fix is #31",
            "The fix #29 comes after #30",
            "We reverted the fix #30",
            // Review of PR 615: the fix after #30 is the one of #31.
            "#30 blocks the fix #31",
            "#30 and the fix #31",
            "The fix for #30 is #31",
            "The fix for #30 is open",
            // Review of PR 615 at 49871a0f: the fix word belongs to #31.
            "#31 fixes the regression introduced by #30",
            "#31 will fix the bug of #30",
            "The fix is #300",
            "",
        ] {
            assert!(!is_called_fix(text, 30), "{text}");
        }
        assert!(is_called_fix("Broken by #30, the fix is #31", 31));
        assert!(is_called_fix("#30 blocks the fix #31", 31));
        assert!(is_called_fix("The fix for #30 is #31", 31));
        assert!(is_called_fix(
            "#31 fixes the regression introduced by #30",
            31
        ));
    }
}
