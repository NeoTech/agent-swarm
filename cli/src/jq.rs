//! The `--jq <expression>` filter of the commands that print JSON (#393): the jq language of the public jq manual, run by the jaq library (MIT); the output rules of `gh --jq` (a string prints raw, other values print as one compact JSON line).

use jaq_core::data::JustLut;
use jaq_core::load::{Arena, File, Loader};
use jaq_core::{unwrap_valr, Compiler, Ctx, Vars};
use jaq_json::Val;
use serde_json::Value;

use crate::args::Words;
use crate::error::CoorError;

/// The help lines of the flag. Each command with the flag adds them to its usage text.
pub const JQ_USAGE: &str = "  --jq <expression>  filter the JSON output with a jq expression, as 'gh --jq' does:\n                     a string prints without quotes (quoted and escaped when it\n                     has a control or text direction character), other values\n                     print as one line of JSON. No jq program is necessary. A bad expression stops the\n                     command before it sends a request (exit 2); a filter that\n                     fails on the answer exits 1\n";

/// A raw string result is data from a channel member: when it holds a new line, a tab or a
/// character that `shown` escapes (a control or text direction character) it prints as a quoted
/// string with escapes, so one result is always one line and cannot move the cursor or fake a
/// message line.
fn safe_string(text: &str) -> String {
    let odd = |c: char| c == '\n' || c == '\t' || crate::shown::is_hidden(c);
    if !text.chars().any(odd) {
        return text.to_owned();
    }
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if odd(c) => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A compiled jq expression.
pub struct Jq {
    filter: jaq_core::Filter<JustLut<Val>>,
}

impl std::fmt::Debug for Jq {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Jq")
    }
}

/// The help lines of `coor monitor --jq`.
pub const MONITOR_JQ_USAGE: &str = "  --jq <expression>
                  apply a jq expression to the JSON of each message and print
                  each result on its own line, as 'gh --jq' does: a string
                  prints without quotes (quoted and escaped when it has a
                  control or text direction character), other values print as
                  one line of JSON. A message with no result prints nothing, and the
                  position still moves, and --once waits for the first
                  printed result. No jq program is necessary. A bad
                  expression stops the command before it opens a stream (exit
                  2). An expression that fails on a message (for example
                  '.a | keys' when 'a' is not an object) stops the monitor
                  (exit 1) with the position before that message, and
                  the error names its seq: add '?' (for example '.a[]?'), or
                  skip it on purpose with --from <seq>
";

/// The writer of a command that prints one answer: `plain` prints the answer as it is.
type Plain = fn(&mut dyn std::io::Write, &Value) -> Result<(), CoorError>;

/// Write the results of `jq` on `answer` to `out`, one line for each result; without a filter
/// write the answer with `plain`.
pub fn print_or(
    out: &mut dyn std::io::Write,
    jq: Option<&Jq>,
    answer: &Value,
    plain: Plain,
) -> Result<(), CoorError> {
    let Some(jq) = jq else {
        return plain(out, answer);
    };
    out.write_all(jq.render(answer)?.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))
}

/// The value of `--jq`: not empty, one time at most, and an expression that compiles. A bad
/// expression stops the command before it reads a file, sends a request or opens a stream.
pub(crate) fn option(
    slot: &mut Option<String>,
    words: &mut Words<'_>,
    inline: Option<String>,
) -> Result<(), CoorError> {
    let text = words.value("jq", inline)?;
    if text.trim().is_empty() {
        return Err(CoorError::Usage(
            "the option --jq needs a jq expression".into(),
        ));
    }
    Jq::compile(&text)?;
    if slot.replace(text).is_some() {
        return Err(CoorError::Usage(
            "the option --jq is given two times".into(),
        ));
    }
    Ok(())
}

impl Jq {
    /// Compile an expression. An expression that does not parse or compile is a usage error.
    pub fn compile(expression: &str) -> Result<Jq, CoorError> {
        let bad = |why: String| CoorError::Usage(format!("bad --jq expression: {why}"));
        let defs = jaq_core::defs()
            .chain(jaq_std::defs())
            .chain(jaq_json::defs());
        let funs = jaq_core::funs()
            .chain(jaq_std::funs())
            .chain(jaq_json::funs());
        let arena = Arena::default();
        let program = File {
            code: expression,
            path: (),
        };
        let modules = Loader::new(defs)
            .load(&arena, program)
            .map_err(|errors| bad(format!("{errors:?}")))?;
        let filter = Compiler::default()
            .with_funs(funs)
            .compile(modules)
            .map_err(|errors| bad(format!("{errors:?}")))?;
        Ok(Jq { filter })
    }

    /// Run the expression on one value. Each output is one text, in the `gh` form.
    pub fn apply(&self, input: &Value) -> Result<Vec<String>, CoorError> {
        let text = serde_json::to_string(input)
            .map_err(|_| CoorError::Protocol("cannot read the JSON for --jq".into()))?;
        let input = jaq_json::read::parse_single(text.as_bytes())
            .map_err(|_| CoorError::Protocol("cannot read the JSON for --jq".into()))?;
        let ctx = Ctx::<JustLut<Val>>::new(&self.filter.lut, Vars::new([]));
        self.filter
            .id
            .run((ctx, input))
            .map(unwrap_valr)
            .map(|result| match result {
                Ok(Val::TStr(bytes)) => Ok(safe_string(&String::from_utf8_lossy(bytes.as_ref()))),
                Ok(value) => Ok(escape_breaks(&value.to_string())),
                Err(error) => Err(CoorError::Io(format!("--jq failed: {error}"))),
            })
            .collect()
    }

    /// Run the expression on one value. The text has a new line after each output.
    pub fn render(&self, input: &Value) -> Result<String, CoorError> {
        let mut text = String::new();
        for line in self.apply(input)? {
            text.push_str(&line);
            text.push('\n');
        }
        Ok(text)
    }

    /// Run the expression on each line of a JSON lines text (the `--json` output of a command:
    /// one JSON value on each line). All lines are filtered before the caller prints, so a filter
    /// error prints nothing.
    pub fn render_lines(&self, json_lines: &str) -> Result<String, CoorError> {
        let mut text = String::new();
        for line in json_lines.lines().filter(|line| !line.trim().is_empty()) {
            let value: Value = serde_json::from_str(line)
                .map_err(|_| CoorError::Protocol("cannot read the JSON for --jq".into()))?;
            text.push_str(&self.render(&value)?);
        }
        Ok(text)
    }
}

/// Compile the text of `--jq` when the command line has it.
pub fn compile_option(text: Option<&str>) -> Result<Option<Jq>, CoorError> {
    text.map(Jq::compile).transpose()
}

/// Filter the `--json` output of a command with `jq`; without a filter the text stays.
pub fn filter_text(jq: Option<&str>, json_lines: String) -> Result<String, CoorError> {
    match compile_option(jq)? {
        Some(jq) => jq.render_lines(&json_lines),
        None => Ok(json_lines),
    }
}

/// The usage error of a command that changes a state, or that prints no JSON (#393): only the
/// named read-only form takes `--jq`. A filter error after a change would leave a changed state
/// and a failed command.
pub fn only_for(form: &str) -> CoorError {
    CoorError::Usage(format!("--jq is for '{form}' only"))
}

/// A compact JSON result escapes the control characters that JSON itself does not escape: DEL, C1 (for
/// example NEL and the 8-bit CSI), U+2028 and U+2029. These characters occur only inside JSON
/// strings, where `\uXXXX` is the same value. One result stays one line for each line reader.
fn escape_breaks(json: &str) -> String {
    let odd = |c: char| ('\u{7f}'..='\u{9f}').contains(&c) || c == '\u{2028}' || c == '\u{2029}';
    if !json.chars().any(odd) {
        return json.to_owned();
    }
    json.chars()
        .map(|c| {
            if odd(c) {
                format!("\\u{:04x}", c as u32)
            } else {
                c.to_string()
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "jq_tests.rs"]
mod tests;
