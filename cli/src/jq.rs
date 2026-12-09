//! The `--jq <expression>` filter of the commands that print JSON (#393): the jq language of the public jq manual, run by the jaq library (MIT); the output rules of `gh --jq` (a string prints raw, other values print as one compact JSON line).

use jaq_core::data::JustLut;
use jaq_core::load::{Arena, File, Loader};
use jaq_core::{unwrap_valr, Compiler, Ctx, Vars};
use jaq_json::Val;
use serde_json::Value;

use crate::args::Words;
use crate::error::CoorError;

/// The help lines of the flag. Each command with the flag adds them to its usage text.
pub const JQ_USAGE: &str = "  --jq <expression>  filter the JSON output with a jq expression, as 'gh --jq' does:\n                     a string prints without quotes, other values print as\n                     one line of JSON. No jq program is necessary. A bad\n                     expression stops the command before it sends a request\n";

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
pub const MONITOR_JQ_USAGE: &str =
    "  --jq <expression>  apply a jq expression to the JSON of each message and print
                  each result on its own line, as 'gh --jq' does: a string
                  prints without quotes, other values print as one line of
                  JSON. A message with no result prints nothing, and the
                  position still moves, and --once waits for the first
                  printed result. No jq program is necessary. A bad
                  expression stops the command before it opens a stream. An
                  expression that fails on a message (for example '.a | keys'
                  when 'a' is not an object) stops the monitor with the
                  position before that message: add '?' (for example '.a[]?')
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
                Ok(Val::TStr(bytes)) => Ok(String::from_utf8_lossy(bytes.as_ref()).into_owned()),
                Ok(value) => Ok(value.to_string()),
                Err(error) => Err(CoorError::Usage(format!("--jq failed: {error}"))),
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
}

#[cfg(test)]
#[path = "jq_tests.rs"]
mod tests;
