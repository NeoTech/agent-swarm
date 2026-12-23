//! The text readers of `coor digest --riders` (NeoTech/agent-swarm#535): the quick gate record and the `pr-test.yml` run of NeoTech/Camcraft docs/process/review.md ("A review runs each test one time"), the audit marker ("Audit marker"), the "stacked on #M" line of docs/process/issues.md and the set key of the riders (SHA-256, FIPS 180-4).

use crate::digest_eval::{findings, is_sha};
use crate::digest_fence::{after_list_marks, after_marks, blocks, first_sentence, indented_code};
use crate::digest_rules::RiderRules;

/// One workflow run that a PR names, as GitHub gives it ("Get a workflow
/// run", GitHub REST API docs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateRun {
    /// The path of the workflow file.
    pub path: String,
    /// The display title of the run.
    pub title: String,
    pub status: String,
    pub conclusion: String,
    /// The branch whose workflow file the run used (`head_branch`).
    pub branch: String,
    /// The event that started the run.
    pub event: String,
}

/// The one event that starts the gate workflow (NeoTech/Camcraft
/// `.github/workflows/pr-test.yml`: `workflow_dispatch` only).
const GATE_EVENT: &str = "workflow_dispatch";

/// The head of a `<!-- <name>: <sha> -->` marker. It counts only as the
/// first line that is not empty.
pub fn marker_head(text: &str, name: &str) -> Option<String> {
    let first = text.lines().find(|line| !line.trim().is_empty())?.trim();
    let rest = first.strip_prefix("<!--")?.trim_start();
    let rest = rest.strip_prefix(name)?.strip_prefix(':')?;
    let sha = rest.strip_suffix("-->")?.trim();
    is_sha(sha).then(|| sha.to_ascii_lowercase())
}

/// The words that start a verdict line of an audit, and the words that
/// make that verdict a fail (NeoTech/Camcraft docs/process/review.md,
/// "Review audit": a review that fails its audit is a pre-check).
const VERDICT_LABELS: [&str; 5] = ["verdict", "result", "status", "conclusion", "outcome"];
const VERDICT_FAILS: [&str; 3] = ["fail", "pre-check", "precheck"];

/// True for an own line of an audit (outside a quote and a code block)
/// that starts with a verdict label, after list, number, heading and
/// emphasis marks (also nested: `+ 1. `), and has `fail` or `pre-check` in
/// it, in any case (`Verdict: FAIL`, `1. **Result:** the review is a
/// pre-check`, `Status: failed`).
fn verdict_fails(line: &str) -> bool {
    const MARKS: [char; 7] = ['-', '*', '_', '#', '`', ' ', '\t'];
    let line = after_marks(line, &MARKS).to_ascii_lowercase();
    VERDICT_LABELS.iter().any(|label| line.starts_with(label))
        && VERDICT_FAILS.iter().any(|word| line.contains(word))
}

/// Why an audit text is not read as a pass; `None` for a pass. A pass has
/// exactly one findings line with no blocker and no should-fix finding
/// (the reader of the reviews, crate::digest_text `findings`), and no
/// verdict line that says fail or pre-check ([`verdict_fails`]).
pub fn audit_not_passed(text: &str) -> Option<String> {
    let found = findings(text);
    if found.any() {
        return Some(found.describe());
    }
    let fails = own_lines(text).iter().any(|line| verdict_fails(line));
    fails.then(|| "verdict fail or pre-check".to_string())
}

/// The parents of a stacked PR: for each stacked word of a PR body (in any
/// case), each `#<number>` after it in the same sentence of the same line
/// ([`first_sentence`]: `stacked on #12`, `stacked on PR #12`, `Stacked on
/// top of #12`, `Stacked on [#12](../pull/12) and #13`). The flag is true
/// when a line has the word and no such number after it: the parent is not
/// read.
pub fn stacked_parents(body: &str, word: &str) -> (Vec<u64>, bool) {
    let word = word.to_ascii_lowercase();
    let (mut found, mut unread) = (Vec::new(), false);
    if word.is_empty() {
        return (found, unread);
    }
    for line in body.lines() {
        let line = line.to_ascii_lowercase();
        for (at, _) in line.match_indices(&word) {
            let rest = line.get(at + word.len()..).unwrap_or("");
            let sentence = first_sentence(rest);
            let parents: Vec<u64> = sentence
                .split('#')
                .skip(1)
                .filter_map(|after| {
                    let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
                    digits.parse::<u64>().ok()
                })
                .collect();
            if parents.is_empty() {
                unread = true;
            }
            for number in parents {
                if !found.contains(&number) {
                    found.push(number);
                }
            }
        }
    }
    (found, unread)
}

/// The lines of a text that are not in a fenced code block ([`blocks`]: each
/// line of a text whose blocks are not clear) and not in a `>` quote, also
/// a quote in a list item (`- > text`): a quoted record is not a record.
fn own_lines(text: &str) -> Vec<&str> {
    marked_lines(text)
        .1
        .into_iter()
        .map(|(line, _)| line)
        .collect()
}

/// [`own_lines`], each trimmed and with a flag that is true when the line
/// can be an indented code block ([`indented_code`], also in a list item).
/// In doubt, such a line is an example. The first value is true for a text
/// whose blocks are clear.
fn marked_lines(text: &str) -> (bool, Vec<(&str, bool)>) {
    let read = blocks(text);
    let lines = read
        .lines
        .into_iter()
        .map(|raw| (raw.trim(), indented_code(raw)))
        .filter(|(line, _)| !after_list_marks(line).0.starts_with('>'))
        .collect();
    (read.sure, lines)
}

fn tokens(line: &str) -> Vec<String> {
    line.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

/// The words of a line in lower case, each with its place in the line.
fn spans(line: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut start = None;
    for (at, c) in line.char_indices().chain([(line.len(), ' ')]) {
        match (c.is_ascii_alphanumeric(), start) {
            (true, None) => start = Some(at),
            (false, Some(from)) => {
                let word = line.get(from..at).unwrap_or("").to_ascii_lowercase();
                out.push((from, at, word));
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// The counts next to the word `at`: the number before it with only spaces
/// between (`3 failed`), and the number after it with only spaces, `:` and
/// `=` between (`failed 3`, `failed: 3`). `None` is a number that is too
/// long to read. A number after a comma or a bar is the count of a
/// different word.
fn counts(line: &str, words: &[(usize, usize, String)], at: usize) -> Vec<Option<u64>> {
    let number = |word: &str| word.bytes().all(|b| b.is_ascii_digit());
    let gap = |from: usize, to: usize, allowed: &[char]| {
        let between = line.get(from..to).unwrap_or("x");
        !between.is_empty() && between.chars().all(|c| allowed.contains(&c))
    };
    let mut out = Vec::new();
    let Some((start, end, _)) = words.get(at) else {
        return out;
    };
    if let Some((_, before_end, before)) = at.checked_sub(1).and_then(|i| words.get(i)) {
        if number(before) && gap(*before_end, *start, &[' ']) {
            out.push(before.parse().ok());
        }
    }
    if let Some((after_start, _, after)) = words.get(at + 1) {
        if number(after) && gap(*end, *after_start, &[' ', ':', '=']) {
            out.push(after.parse().ok());
        }
    }
    out
}

/// What the words of one line say about a result.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Marks {
    /// A green word whose count is not 0.
    green: bool,
    /// A red word with no count, or with a count that is not 0.
    red: bool,
    intent: bool,
}

fn marks(line: &str, rules: &RiderRules) -> Marks {
    let listed = |list: &[String], word: &str| list.iter().any(|w| w.eq_ignore_ascii_case(word));
    let words = spans(line);
    let mut out = Marks::default();
    for (at, (_, _, word)) in words.iter().enumerate() {
        let near = counts(line, &words, at);
        let zero = !near.is_empty() && near.iter().all(|count| *count == Some(0));
        if listed(&rules.gate_red_words, word) {
            out.red |= !zero;
        } else if listed(&rules.gate_green_words, word) {
            out.green |= !zero;
        } else if listed(&rules.gate_intent_words, word) {
            out.intent = true;
        }
    }
    out
}

/// True when one line is a green quick gate result: it names the gate
/// command of the rules, it has a green word whose count is not 0, each red
/// word of the line has a count and that count is 0 (`0 failed`, `failed:
/// 0`), it has no intent word (`will`, `until`), and it names no commit
/// other than `head`.
pub fn gate_line_green(line: &str, head: &str, rules: &RiderRules) -> bool {
    let Some(command) = rules.gate_command.as_deref() else {
        return false;
    };
    if !line
        .to_ascii_lowercase()
        .contains(&command.to_ascii_lowercase())
    {
        return false;
    }
    if tokens(line).iter().any(|word| is_sha(word) && word != head) {
        return false;
    }
    let found = marks(line, rules);
    found.green && !found.red && !found.intent
}

/// The lines of the record of the line `at`: the rows of its table, or the
/// lines of its paragraph (up to an empty line).
fn record_of<'a>(lines: &[&'a str], at: usize) -> Vec<&'a str> {
    let row = lines.get(at).is_some_and(|line| line.starts_with('|'));
    let part = |line: &&str| !line.is_empty() && line.starts_with('|') == row;
    let from = (0..at)
        .rev()
        .take_while(|i| lines.get(*i).is_some_and(part))
        .last()
        .unwrap_or(at);
    lines
        .iter()
        .skip(from)
        .take_while(|line| part(line))
        .copied()
        .collect()
}

/// The words before a number that make it a commit id (`on 1234567`).
const COMMIT_WORDS: [&str; 5] = ["on", "at", "head", "commit", "sha"];

/// True when a line names a commit other than `head` by a short id: 7 to 39
/// hex digits that are not the start of `head` (git shortens an id to 7
/// digits or more). An id of decimal digits only can be the number of a run
/// or a date: it is a commit id only after a word of [`COMMIT_WORDS`].
fn names_other_short(line: &str, head: &str) -> bool {
    let words = tokens(line);
    words.iter().enumerate().any(|(at, word)| {
        let short = (7..40).contains(&word.len()) && word.bytes().all(|b| b.is_ascii_hexdigit());
        let before = at.checked_sub(1).and_then(|i| words.get(i));
        short
            && !head.starts_with(word.as_str())
            && (word.bytes().any(|b| b.is_ascii_alphabetic())
                || before.is_some_and(|w| COMMIT_WORDS.contains(&w.as_str())))
    })
}

/// True when a PR body or a comment holds a quick gate record for this
/// head that reads as green: one own line that is not indented 4 columns or
/// more (an indented code block) is a green gate line ([`gate_line_green`]);
/// that line names the full head, or an own line that is not indented names
/// it, it is the only
/// full commit id of the text and the gate line names no different commit
/// by a short id ([`names_other_short`]); and no line of the same table or
/// paragraph, indented or not, has a red word with no count or with a count
/// that is not 0.
pub fn has_gate_record(text: &str, head: &str, rules: &RiderRules) -> bool {
    if !is_sha(head) {
        return false;
    }
    // A text whose blocks are not clear is no green record (#616).
    let (sure, marked) = marked_lines(text);
    if !sure {
        return false;
    }
    let lines: Vec<&str> = marked.iter().map(|(line, _)| *line).collect();
    let names_head = |line: &str| tokens(line).iter().any(|word| word == head);
    // The head of a quote or of a code block (fenced or indented) is not the
    // head of the record. A different full id makes the head unsure, also in
    // a quote.
    let only = marked
        .iter()
        .any(|(line, indented)| !indented && names_head(line))
        && tokens(text)
            .iter()
            .all(|word| !is_sha(word) || word == head);
    lines.iter().enumerate().any(|(at, line)| {
        marked.get(at).is_some_and(|(_, indented)| !indented)
            && gate_line_green(line, head, rules)
            && (names_head(line) || (only && !names_other_short(line, head)))
            && record_of(&lines, at)
                .iter()
                .all(|other| !marks(other, rules).red)
    })
}

/// The ids of the workflow runs of this repository that a text names
/// (`https://github.com/<repo>/actions/runs/<id>`), in the order of the text.
pub fn run_ids(text: &str, repo: &str) -> Vec<u64> {
    let key = format!("github.com/{}/actions/runs/", repo.to_ascii_lowercase());
    let text = text.to_ascii_lowercase();
    let mut found = Vec::new();
    for (at, _) in text.match_indices(&key) {
        let rest = text.get(at + key.len()..).unwrap_or("");
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(id) = digits.parse::<u64>() {
            if !found.contains(&id) {
                found.push(id);
            }
        }
    }
    found
}

/// True when a run is a run of the gate workflow of the rules for this PR
/// and this head: the workflow file, and a title that names `#<PR>` and the
/// full head.
fn run_names(run: &GateRun, pr: u64, head: &str, rules: &RiderRules) -> bool {
    let Some(workflow) = rules.gate_workflow.as_deref() else {
        return false;
    };
    let title = tokens(&run.title);
    is_sha(head)
        && run.path == workflow
        && title.contains(&pr.to_string())
        && title.iter().any(|word| word == head)
}

/// True when a run is a green run of the gate workflow for this PR and this
/// head ([`run_names`]): it used the workflow file of the base branch of the
/// rules (`head_branch`), the event `workflow_dispatch` started it, and it
/// is completed with the conclusion `success`. A run that was started from
/// a different branch can use a changed workflow file: it is not a record.
pub fn run_green(run: &GateRun, pr: u64, head: &str, rules: &RiderRules) -> bool {
    run_names(run, pr, head, rules)
        && run.branch == rules.base
        && run.event == GATE_EVENT
        && run.status.eq_ignore_ascii_case("completed")
        && run.conclusion.eq_ignore_ascii_case("success")
}

/// True when a run of the gate workflow for this PR and this head
/// ([`run_names`]) is completed with a conclusion other than `success`, from
/// each branch and each event: in doubt, a red run is red.
pub fn run_red(run: &GateRun, pr: u64, head: &str, rules: &RiderRules) -> bool {
    run_names(run, pr, head, rules)
        && run.status.eq_ignore_ascii_case("completed")
        && !run.conclusion.eq_ignore_ascii_case("success")
}

/// The set key of the riders: `riders-` and the first 16 hex digits of the
/// SHA-256 of the lines `<PR>:<full head>\n`, in the order of the PR
/// number. `None` for no rider. The key has the form of a `coor send
/// --nonce` key.
pub fn set_key(riders: &[(u64, String)]) -> Option<String> {
    if riders.is_empty() {
        return None;
    }
    let mut sorted: Vec<(u64, String)> = riders
        .iter()
        .map(|(number, head)| (*number, head.to_ascii_lowercase()))
        .collect();
    sorted.sort();
    sorted.dedup();
    let text: String = sorted
        .iter()
        .map(|(number, head)| format!("{number}:{head}\n"))
        .collect();
    let digest = ring::digest::digest(&ring::digest::SHA256, text.as_bytes());
    let hex: String = digest
        .as_ref()
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Some(format!("riders-{hex}"))
}

#[cfg(test)]
#[path = "digest_riders_text_tests.rs"]
mod tests;
