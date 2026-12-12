//! The trigger check of the workflow files (decision D2, control 2, of docs/decisions/304-runner-enrolment.md): a job that can run on an allowed label has only the events of `label_events`. A line reader for the block form of GitHub workflow syntax, not a YAML parser: a form that it does not know counts as a job for the runner, and an unknown `on` is refused.

/// Labels that each self-hosted runner can have. GitHub-hosted labels have other names (`ubuntu-latest`).
const DEFAULT_LABELS: [&str; 8] = [
    "self-hosted",
    "linux",
    "windows",
    "macos",
    "x64",
    "x86",
    "arm",
    "arm64",
];

/// A line without its comment, and its indent.
struct Line<'a> {
    indent: usize,
    text: &'a str,
}

/// Cut a comment: a `#` at the start or after white space, outside quote marks (YAML 1.2, section 6.6).
fn uncomment(line: &str) -> &str {
    let mut quote = None;
    let mut before = ' ';
    for (at, c) in line.char_indices() {
        match quote {
            Some(mark) if c == mark => quote = None,
            Some(_) => {}
            None if (c == '"' || c == '\'') && !before.is_alphanumeric() => quote = Some(c),
            None if c == '#' && before.is_whitespace() => return line[..at].trim_end(),
            None => {}
        }
        before = c;
    }
    line.trim_end()
}

fn lines(text: &str) -> Vec<Line<'_>> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(uncomment)
        .filter(|line| !line.trim().is_empty())
        .map(|line| Line {
            indent: line.len() - line.trim_start().len(),
            text: line.trim(),
        })
        .collect()
}

/// The value after a key, also for a quoted key. `None`: the line has another key.
fn value_of<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = ["", "\"", "'"].iter().find_map(|mark| {
        line.strip_prefix(mark)?
            .strip_prefix(key)?
            .strip_prefix(mark)
    })?;
    let value = rest.trim_start().strip_prefix(':')?;
    (value.is_empty() || value.starts_with(char::is_whitespace)).then(|| value.trim())
}

fn unquote(text: &str) -> &str {
    let text = text.trim();
    ['"', '\'']
        .iter()
        .find_map(|mark| text.strip_prefix(*mark)?.strip_suffix(*mark))
        .unwrap_or(text)
}

/// The items of a one-line value: `a` or `[a, b]`. `None`: another form.
fn items(value: &str) -> Option<Vec<&str>> {
    if let Some(list) = value.strip_prefix('[') {
        let list = list.strip_suffix(']')?;
        return Some(
            list.split(',')
                .map(unquote)
                .filter(|item| !item.is_empty())
                .collect(),
        );
    }
    (!value.starts_with(['{', '&', '*', '!', '|', '>'])).then(|| vec![unquote(value)])
}

/// The lines below a key: a larger indent, or list items at the same indent.
fn block<'a, 'b>(lines: &'b [Line<'a>], at: usize) -> &'b [Line<'a>] {
    let indent = lines[at].indent;
    let end = lines[at + 1..]
        .iter()
        .position(|line| {
            line.indent < indent || (line.indent == indent && !line.text.starts_with('-'))
        })
        .map_or(lines.len(), |n| at + 1 + n);
    &lines[at + 1..end]
}

/// True when `text` has `word` as a whole name.
fn names(text: &str, word: &str) -> bool {
    let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    text.match_indices(word).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(part)
            && !text[at + word.len()..].chars().next().is_some_and(part)
    })
}

/// The value of a key in a one-line mapping: `{os: [a, b], arch: c}`.
fn flow_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let (_, inner) = text.split_once('{')?;
    inner.match_indices(key).find_map(|(at, _)| {
        let start = inner[..at].trim_end_matches(['"', '\'']).trim_end();
        if !(start.is_empty() || start.ends_with(['{', ','])) {
            return None;
        }
        let rest = inner[at + key.len()..].trim_start_matches(['"', '\'']);
        let value = rest.trim_start().strip_prefix(':')?.trim_start();
        // An expression has braces of its own, so the whole rest is the value.
        if value.starts_with('[') || value.starts_with("${{") {
            return Some(value.find(']').map_or(value, |end| &value[..=end]));
        }
        Some(value.split([',', '}']).next().unwrap_or(value).trim())
    })
}

struct File<'a> {
    /// The text in lower case: GitHub compares labels without case.
    text: &'a str,
    labels: &'a [String],
}

impl File<'_> {
    fn is_ours(&self, label: &str) -> bool {
        DEFAULT_LABELS.contains(&label) || self.labels.iter().any(|own| own == label)
    }

    /// True when a job with this `runs-on` item can come to a runner of the channel.
    fn item_is_ours(&self, item: &str) -> bool {
        if !item.contains("${{") {
            return self.is_ours(item);
        }
        let inner = item
            .strip_prefix("${{")
            .and_then(|rest| rest.strip_suffix("}}"))
            .map(str::trim);
        let plain_matrix = inner
            .and_then(|inner| inner.strip_prefix("matrix."))
            .filter(|name| {
                name.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            });
        // The values of a plain matrix are in the same file, except with fromJSON.
        plain_matrix.is_none_or(|name| {
            self.text.contains("fromjson")
                || names(self.text, "self-hosted")
                || self.labels.iter().any(|label| names(self.text, label))
                || self.matrix_is_ours(name.rsplit('.').next().unwrap_or(name))
        })
    }

    /// True when a value of the matrix key can be a label of ours. An
    /// expression in the matrix and a key that is not found count as ours.
    fn matrix_is_ours(&self, key: &str) -> bool {
        let value_is_ours = |value: &str| value.contains("${{") || self.value_is_ours(value);
        let lines = lines(self.text);
        let mut found = false;
        for (at, line) in lines.iter().enumerate() {
            let text = line.text.trim_start_matches("- ");
            let ours = match value_of(text, key) {
                Some("") => block(&lines, at).iter().any(|line| {
                    line.text
                        .strip_prefix('-')
                        .is_none_or(|item| value_is_ours(item.trim()))
                }),
                Some(value) => value_is_ours(value),
                None => match flow_value(text, key) {
                    Some(value) => value_is_ours(value),
                    None => continue,
                },
            };
            if ours {
                return true;
            }
            found = true;
        }
        !found
    }

    fn value_is_ours(&self, value: &str) -> bool {
        items(value).is_none_or(|items| items.iter().any(|item| self.item_is_ours(item)))
    }

    fn block_is_ours(&self, block: &[Line]) -> bool {
        block.is_empty()
            || block.iter().any(|line| {
                if let Some(item) = line.text.strip_prefix('-') {
                    return self.value_is_ours(item.trim());
                }
                match value_of(line.text, "labels") {
                    // The items of the block form are lines of their own.
                    Some("") => false,
                    Some(value) => self.value_is_ours(value),
                    // `group:` and each unknown form.
                    None => true,
                }
            })
    }

    /// True when a job of the file can run on a runner of the channel.
    fn targets_us(&self, lines: &[Line]) -> bool {
        lines.iter().enumerate().any(|(at, line)| {
            let key = line.text.trim_start_matches("- ");
            if let Some(value) = value_of(key, "runs-on") {
                return match value {
                    "" => self.block_is_ours(block(lines, at)),
                    value => self.value_is_ours(value),
                };
            }
            if let Some(value) = value_of(key, "uses") {
                // A workflow of another repository gets the runners of this one. A local one is a file of this folder.
                let value = unquote(value);
                return value.contains(".github/workflows/") && !value.starts_with("./");
            }
            // `{runs-on: ...}` and other forms.
            names(line.text, "runs-on")
        })
    }
}

/// The events of the file, or `None` for a form that this reader does not know.
fn events<'a>(lines: &[Line<'a>]) -> Option<Vec<&'a str>> {
    let mut keys = lines.iter().enumerate().filter_map(|(at, line)| {
        let value = value_of(line.text, "on").filter(|_| line.indent == 0)?;
        Some((at, value))
    });
    let (at, value) = keys.next()?;
    if keys.next().is_some() {
        return None;
    }
    let found: Vec<&str> = if value.is_empty() {
        let block = block(lines, at);
        let indent = block.first()?.indent;
        block
            .iter()
            .filter(|line| line.indent <= indent)
            .map(|line| match line.text.strip_prefix('-') {
                Some(item) => Some(unquote(item)),
                None => {
                    let (name, _) = line.text.split_once(':')?;
                    Some(unquote(name))
                }
            })
            .collect::<Option<_>>()?
    } else {
        items(value)?
    };
    let good =
        |name: &&str| !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
    (!found.is_empty() && found.iter().all(good)).then_some(found)
}

/// Check one workflow file. `Err` has the reason for the operator.
pub(super) fn check(text: &str, labels: &[String], allowed: &[String]) -> Result<(), String> {
    let lower = text.to_lowercase();
    let lines = lines(&lower);
    let file = File {
        text: &lower,
        labels,
    };
    if !file.targets_us(&lines) {
        return Ok(());
    }
    let events = events(&lines).ok_or("its 'on' has a form that coor does not read")?;
    match events
        .iter()
        .find(|event| !allowed.iter().any(|ok| ok == *event))
    {
        Some(event) => Err(format!(
            "the event {event} is not in label_events, and a job can run on a runner of this channel"
        )),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Result<(), String> {
        check(
            text,
            &["pr-test".into(), "cut".into()],
            &["workflow_dispatch".into(), "push".into()],
        )
    }

    fn file(on: &str, runs_on: &str) -> String {
        format!("name: x\n{on}\njobs:\n  a:\n    {runs_on}\n    steps:\n      - run: echo hi\n")
    }

    #[test]
    fn a_hosted_job_can_have_each_event() {
        for runs_on in [
            "runs-on: ubuntu-latest",
            "runs-on: ubuntu-latest # not self-hosted",
            "runs-on: [ubuntu-latest]",
            "runs-on:\n      - macos-15",
            "strategy:\n      matrix:\n        os: [ubuntu-latest, macos-15]\n        arch: [x64, arm64]\n    runs-on: ${{ matrix.os }}",
            "strategy:\n      matrix:\n        os:\n          - ubuntu-latest\n    runs-on: ${{ matrix.os }}",
            "strategy:\n      matrix:\n        include:\n          - {os: ubuntu-latest, arch: x64}\n          - os: windows-2025\n    runs-on: ${{ matrix.os }}",
            "strategy: {matrix: {os: [ubuntu-latest], arch: [x64]}}\n    runs-on: ${{ matrix.os }}",
            "uses: ./.github/workflows/b.yml",
        ] {
            assert_eq!(run(&file("on: pull_request", runs_on)), Ok(()), "{runs_on}");
        }
    }

    #[test]
    fn a_job_for_our_labels_has_only_the_permitted_events() {
        for runs_on in [
            "runs-on: pr-test",
            "runs-on: 'PR-Test'",
            "\"runs-on\": pr-test",
            "runs-on: [self-hosted, big]",
            "runs-on: [self-hosted,\n      pr-test]",
            "runs-on: [linux, x64]",
            "runs-on:\n      - self-hosted\n      - other",
            "runs-on:\n    - cut",
            "runs-on:\n      group: big",
            "runs-on:\n      labels: [cut]",
            "runs-on:\n      labels:\n        - cut",
            "runs-on: ${{ inputs.runner }}",
            "runs-on: ${{ github.repository == 'a/b' && 'pr-test' || 'ubuntu-latest' }}",
            "runs-on: ${{ matrix.os }}\n    strategy: {matrix: {os: [cut]}}",
            "runs-on: ${{ matrix.os }}\n    strategy: {matrix: ${{ fromJSON(x) }}}",
            // The values of the matrix: an expression, a default label, a key that is not there.
            "runs-on: ${{ matrix.os }}",
            "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        os: ['${{ vars.RUNNER }}']",
            "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        os:\n          - ${{ vars.RUNNER }}",
            "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        os: [linux]",
            "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        include:\n          - os: linux",
            "runs-on: ${{ matrix.os }}\n    strategy: {matrix: {os: [ubuntu-latest, linux]}}",
            "runs-on: ${{ matrix.os }}\n    strategy: {matrix: {os: ${{ vars.RUNNERS }}}}",
            "runs-on: ${{ matrix.cfg.os }}\n    strategy: {matrix: {cfg: [{\"os\": linux}]}}",
            "runs-on: *runner",
            "runs-on: >-\n      pr-test",
            "uses: example/other/.github/workflows/b.yml@v1",
        ] {
            assert!(
                run(&file("on: pull_request", runs_on)).is_err(),
                "{runs_on}"
            );
            assert_eq!(
                run(&file("on: workflow_dispatch", runs_on)),
                Ok(()),
                "{runs_on}"
            );
        }
        assert!(run("on: pull_request\njobs: {a: {runs-on: cut}}\n").is_err());
    }

    #[test]
    fn each_form_of_on_is_read_or_refused() {
        for good in [
            "on: push",
            "on: [push, workflow_dispatch]",
            "\"on\": push",
            "on:\n  push:\n    branches: [main]\n  workflow_dispatch:",
            "on:\n  - push\n  - workflow_dispatch",
            "on:\n- push",
            "on: # events\n  push: {}",
        ] {
            assert_eq!(run(&file(good, "runs-on: cut")), Ok(()), "{good}");
        }
        for bad in [
            "on: pull_request_target",
            "on: [push, pull_request]",
            "on:\n  push:\n  issue_comment:",
            "on:\n  push:\n    branches: [main]\n  pull_request:\n    branches: [main]",
            "on:\n  - push\n  - workflow_run",
            "on: {push: , pull_request: }",
            "on: *events",
            "on: [push,\n  pull_request]",
            "on: push\non: pull_request",
            "on:",
            "name: y",
        ] {
            assert!(run(&file(bad, "runs-on: cut")).is_err(), "{bad}");
        }
    }
}
