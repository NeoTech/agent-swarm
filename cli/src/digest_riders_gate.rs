//! The forms of a quick gate record that `coor digest --riders` reads beside the command line with a green word (NeoTech/agent-swarm#594, row 5), from the records of the open PRs of NeoTech/Camcraft on 2026-12-22: the gate by its name, the counts of the steps, the head by a short id, the base commit.

use crate::digest_eval::is_sha;
use crate::digest_riders_text::COMMIT_WORDS;
use crate::digest_rules::RiderRules;

/// True when a line names the quick gate: the command of the rules, or one
/// of the names of `gate_names` (`quick gate`), in any case.
pub(crate) fn names_gate(line: &str, rules: &RiderRules) -> bool {
    let line = line.to_ascii_lowercase();
    let names = rules.gate_command.iter().chain(&rules.gate_names);
    names
        .map(|name| name.trim().to_ascii_lowercase())
        .any(|name| !name.is_empty() && line.contains(&name))
}

/// The line in lower case, without the phrases of `gate_ignore_phrases`:
/// a phrase with a red word that says nothing about the result (`no file
/// changed`).
pub(crate) fn cut_phrases(line: &str, rules: &RiderRules) -> String {
    let mut line = line.to_ascii_lowercase();
    for phrase in &rules.gate_ignore_phrases {
        let phrase = phrase.trim().to_ascii_lowercase();
        if !phrase.is_empty() {
            line = line.replace(&phrase, " ");
        }
    }
    line
}

/// True for the counts of a run with no failed step, from the words of a
/// line: a number of steps that is not 0 (`14 steps`, `5 step(s)`) and
/// `0 failed` (`19 steps, 0 failed`). The gate writes this line with no
/// green word. A count of failed steps that is not 0 is a red word of the
/// rules and is read there.
pub(crate) fn steps_without_fail(words: &[String]) -> bool {
    const STEPS: [&str; 2] = ["step", "steps"];
    const FAILED: [&str; 4] = ["failed", "fail", "failure", "failures"];
    let pair = |count: fn(u64) -> bool, names: &[&str]| {
        words.windows(2).any(|two| match two {
            [number, name] => {
                names.contains(&name.as_str())
                    && number.bytes().all(|b| b.is_ascii_digit())
                    && number.parse::<u64>().is_ok_and(count)
            }
            _ => false,
        })
    };
    pair(|n| n > 0, &STEPS) && pair(|n| n == 0, &FAILED)
}

/// True when the words of a line name a full commit id that is not `head`
/// and does not come after the word `base`: the base of the gate
/// (`merge base <id>`) is not a different head.
pub(crate) fn names_other_full(words: &[String], head: &str) -> bool {
    words.iter().enumerate().any(|(at, word)| {
        let after_base = at
            .checked_sub(1)
            .and_then(|before| words.get(before))
            .is_some_and(|before| before == "base");
        is_sha(word) && word != head && !after_base
    })
}

/// True when a line names `head` by a short id: 7 to 39 hex digits that
/// are the start of `head`. An id of decimal digits only can be a number:
/// it is a commit id only after a word of [`COMMIT_WORDS`].
pub(crate) fn names_short_head(line: &str, head: &str) -> bool {
    let words = crate::digest_riders_text::tokens(line);
    words.iter().enumerate().any(|(at, word)| {
        let short = (7..40).contains(&word.len()) && word.bytes().all(|b| b.is_ascii_hexdigit());
        let before = at.checked_sub(1).and_then(|i| words.get(i));
        short
            && head.starts_with(word.as_str())
            && (word.bytes().any(|b| b.is_ascii_alphabetic())
                || before.is_some_and(|w| COMMIT_WORDS.contains(&w.as_str())))
    })
}

#[cfg(test)]
#[path = "digest_riders_gate_tests.rs"]
mod tests;
