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

/// The text of a list item, also of a list in a list.
fn undash(mut text: &str) -> &str {
    while let Some(rest) = text
        .strip_prefix('-')
        .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
    {
        text = rest.trim_start();
    }
    text
}

/// Each value of a key in a line, also in a one-line mapping: `{os: [a, b], arch: c}`.
fn flow_values<'a>(text: &'a str, key: &str) -> Vec<&'a str> {
    let value = |(at, _): (usize, &str)| {
        let start = text[..at].trim_end_matches(['"', '\'']).trim_end();
        if !(start.is_empty() || start.ends_with(['{', '[', ','])) {
            return None;
        }
        let rest = text[at + key.len()..].trim_start_matches(['"', '\'']);
        let value = rest.trim_start().strip_prefix(':')?.trim_start();
        if value.starts_with('[') {
            return Some(value.find(']').map_or(value, |end| &value[..=end]));
        }
        Some(value.split([',', '}']).next().unwrap_or(value).trim())
    };
    text.match_indices(key).filter_map(value).collect()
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

    /// True when a value of the key in a matrix of the file can be a label of
    /// ours. A form that this reader does not know and a key that is not found
    /// count as ours.
    fn matrix_is_ours(&self, key: &str) -> bool {
        let lines = lines(self.text);
        let mut found = false;
        for (at, line) in lines.iter().enumerate() {
            let heads = flow_values(undash(line.text), "matrix");
            if heads.is_empty() {
                continue;
            }
            // An expression or an alias in place of the matrix.
            if heads.iter().any(|v| !v.is_empty() && !v.starts_with('{')) {
                return true;
            }
            for at in at..=at + block(&lines, at).len() {
                match self.matrix_line(&lines, at, key) {
                    Some(true) => return true,
                    Some(false) => found = true,
                    None => {}
                }
            }
        }
        !found
    }

    /// `None`: the line of the matrix does not have the key.
    fn matrix_line(&self, lines: &[Line], at: usize, key: &str) -> Option<bool> {
        let ours = |value: &str| {
            value.is_empty()
                || value.contains("${{")
                || items(value).is_none_or(|items| {
                    items.iter().any(|item| {
                        self.is_ours(item) || item.contains(['[', ']', '{', '}', '*', '&'])
                    })
                })
        };
        let text = undash(lines[at].text);
        let hidden = |v: &&str| !v.is_empty() && (!v.starts_with('[') || v.contains('*'));
        if text.starts_with(['*', '&']) || flow_values(text, "include").iter().any(hidden) {
            return Some(true);
        }
        if value_of(text, key) == Some("") {
            let block = block(lines, at);
            let item = |line: &Line| !line.text.starts_with('-') || ours(undash(line.text));
            return Some(block.is_empty() || block.iter().any(item));
        }
        let values = flow_values(text, key);
        (!values.is_empty()).then(|| values.iter().any(|value| ours(value)))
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
