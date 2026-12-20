//! The text readers of `coor digest --riders` (NeoTech/agent-swarm#535): the quick gate record and the `pr-test.yml` run of NeoTech/Camcraft docs/process/review.md ("A review runs each test one time"), the audit marker ("Audit marker"), the "stacked on #M" line of docs/process/issues.md and the set key of the riders (SHA-256, FIPS 180-4).

use crate::digest_eval::is_sha;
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
}

/// The head of a `<!-- <name>: <sha> -->` marker. It counts only as the
/// first line that is not empty.
pub fn marker_head(text: &str, name: &str) -> Option<String> {
    let first = text.lines().find(|line| !line.trim().is_empty())?.trim();
    let rest = first.strip_prefix("<!--")?.trim_start();
    let rest = rest.strip_prefix(name)?.strip_prefix(':')?;
    let sha = rest.strip_suffix("-->")?.trim();
    is_sha(sha).then(|| sha.to_ascii_lowercase())
}

/// The PR numbers after each stacked marker (`stacked on #M`) of a PR body,
/// in any case.
pub fn stacked_parents(body: &str, marker: &str) -> Vec<u64> {
    let (body, marker) = (body.to_ascii_lowercase(), marker.to_ascii_lowercase());
    let mut found = Vec::new();
    if marker.is_empty() {
        return found;
    }
    for (at, _) in body.match_indices(&marker) {
        let rest = body.get(at + marker.len()..).unwrap_or("");
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(number) = digits.parse::<u64>() {
            if !found.contains(&number) {
                found.push(number);
            }
        }
    }
    found
}

/// The lines of a text that are not in a fenced code block and not in a `>`
/// quote: a quoted record is not a record.
fn own_lines(text: &str) -> Vec<&str> {
    let mut fenced = false;
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
        } else if !fenced && !line.starts_with('>') {
            out.push(line);
        }
    }
    out
}

fn tokens(line: &str) -> Vec<String> {
    line.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

/// True when one line is a green quick gate result: it names the gate
/// command of the rules, it has a green word of the rules (or a red word
/// with the count 0, as in `0 failed`), it has no red word of the rules
/// with a different count or with no count, and it names no commit other
/// than `head`.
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
    let words = tokens(line);
    if words.iter().any(|word| is_sha(word) && word != head) {
        return false;
    }
    let listed = |list: &[String], word: &String| list.iter().any(|w| w.eq_ignore_ascii_case(word));
    let mut green = false;
    for (at, word) in words.iter().enumerate() {
        if listed(&rules.gate_red_words, word) {
            let zero = at > 0 && words.get(at - 1).is_some_and(|before| before == "0");
            if !zero {
                return false;
            }
            green = true;
        } else if listed(&rules.gate_green_words, word) {
            green = true;
        }
    }
    green
}

/// True when a PR body or a comment holds a quick gate record for this
/// head that reads as green: one own line is a green gate line
/// ([`gate_line_green`]), and that line names the full head, or the full
/// head is the only full commit id of the text.
pub fn has_gate_record(text: &str, head: &str, rules: &RiderRules) -> bool {
    if !is_sha(head) {
        return false;
    }
    let all = tokens(text);
    let named = all.iter().any(|word| word == head);
    let only = named && all.iter().all(|word| !is_sha(word) || word == head);
    own_lines(text).iter().any(|line| {
        gate_line_green(line, head, rules) && (only || tokens(line).iter().any(|w| w == head))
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

/// True when a run is a green run of the gate workflow of the rules for
/// this PR and this head: the workflow file, a title that names `#<PR>` and
/// the full head, completed, with the conclusion `success`.
pub fn run_green(run: &GateRun, pr: u64, head: &str, rules: &RiderRules) -> bool {
    let Some(workflow) = rules.gate_workflow.as_deref() else {
        return false;
    };
    let title = tokens(&run.title);
    is_sha(head)
        && run.path == workflow
        && title.contains(&pr.to_string())
        && title.iter().any(|word| word == head)
        && run.status.eq_ignore_ascii_case("completed")
        && run.conclusion.eq_ignore_ascii_case("success")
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
