//! The `--interactive` convention of the setup commands (NeoTech/agent-swarm#497): ask on a terminal only for the values that no flag gave, show a summary with no secret, and confirm before a write; line input of std::io.

use std::io::{Read, Write};

use crate::error::CoorError;

/// The most tries for one question.
const TRIES: usize = 3;

/// The longest answer line, in bytes.
const MAX_LINE: usize = 4096;

/// The help text of the convention, for the usage text of each command that has `--interactive`.
pub const INTERACTIVE_HELP: &str =
    "  --interactive       Ask on the terminal for each value that no flag gives,
                      show a summary and ask to confirm before a write.
                      Without it, coor asks nothing: a missing value is an
                      error that names its flag. A token is never asked: use
                      --token-file, --token-stdin or the GitHub sign-in.
";

/// The error for a value that no flag gave, without `--interactive`.
pub fn missing(flag: &str, what: &str) -> CoorError {
    CoorError::Usage(format!(
        "give {flag} ({what}); --interactive asks for it on a terminal"
    ))
}

/// The refusal of `--interactive` with no terminal.
pub fn no_terminal(command: &str) -> CoorError {
    CoorError::Usage(format!(
        "{command} --interactive needs a terminal on stdin and stdout; give the values as flags"
    ))
}

/// True when stdin and stdout are both a terminal.
pub fn on_terminal() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// The questions of one command.
///
/// The input is the stdin reader that `main` gave the command, and each
/// question goes to the output writer of the command. This module never
/// opens `std::io::stdin()` or `std::io::stdout()` itself: `main` holds their
/// locks while a command runs, and a second lock of stdin waits for ever
/// (#497). `on_terminal` only asks `is_terminal`, which takes no lock.
pub struct Prompter<'a> {
    input: &'a mut dyn Read,
}

fn say(output: &mut dyn Write, text: &str) -> Result<(), CoorError> {
    output
        .write_all(text.as_bytes())
        .and_then(|()| output.flush())
        .map_err(|err| CoorError::Io(format!("cannot write the question: {err}")))
}

impl<'a> Prompter<'a> {
    /// A prompter that reads the stdin of the command. The command must not
    /// read that stdin for an other purpose (for example `--token-stdin`).
    pub fn new(input: &'a mut dyn Read) -> Prompter<'a> {
        Prompter { input }
    }

    /// One line of input, with no line end. The end of the input is an error.
    fn line(&mut self) -> Result<String, CoorError> {
        let mut bytes = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            match self.input.read(&mut byte) {
                Ok(0) if bytes.is_empty() => {
                    return Err(CoorError::Usage(
                        "the input ended before an answer; nothing changed".into(),
                    ))
                }
                Ok(0) => break,
                Ok(_) if byte[0] == b'\n' => break,
                Ok(_) if bytes.len() >= MAX_LINE => {
                    return Err(CoorError::Usage("the answer is too long".into()))
                }
                Ok(_) => bytes.push(byte[0]),
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(err) => return Err(CoorError::Io(format!("cannot read the answer: {err}"))),
            }
        }
        let text = String::from_utf8(bytes)
            .map_err(|_| CoorError::Usage("the answer is not UTF-8".into()))?;
        Ok(text.trim().to_string())
    }

    /// Ask until `check` accepts the answer (at most 3 tries). `check` gives
    /// the value or the reason of a refusal.
    pub fn ask<T>(
        &mut self,
        output: &mut dyn Write,
        question: &str,
        check: &dyn Fn(&str) -> Result<T, String>,
    ) -> Result<T, CoorError> {
        for _ in 0..TRIES {
            say(output, &format!("{question}: "))?;
            let answer = self.line()?;
            match check(&answer) {
                Ok(value) => return Ok(value),
                Err(why) => say(output, &format!("  {why}\n"))?,
            }
        }
        Err(CoorError::Usage(format!(
            "no valid answer for '{question}'; nothing changed"
        )))
    }

    /// Ask for one of `choices`.
    pub fn choose(
        &mut self,
        output: &mut dyn Write,
        question: &str,
        choices: &[&str],
    ) -> Result<String, CoorError> {
        let list = choices.join("|");
        self.ask(output, &format!("{question} [{list}]"), &|answer| {
            choices
                .iter()
                .find(|c| **c == answer)
                .map(|c| (*c).to_string())
                .ok_or_else(|| format!("type one of {list}"))
        })
    }

    /// Show the values that the command will write, then ask to confirm.
    /// Only "y" or "yes" is a yes. The caller must put no secret in `rows`.
    pub fn confirm(
        &mut self,
        output: &mut dyn Write,
        title: &str,
        rows: &[(&str, String)],
    ) -> Result<bool, CoorError> {
        self.confirm_as(output, title, rows, "Write these settings?")
    }

    /// As `confirm`, with the question of the change, for example a delete.
    pub fn confirm_as(
        &mut self,
        output: &mut dyn Write,
        title: &str,
        rows: &[(&str, String)],
        question: &str,
    ) -> Result<bool, CoorError> {
        let width = rows.iter().map(|(k, _)| k.len()).max().unwrap_or(0);
        let mut text = format!("{title}\n");
        for (key, value) in rows {
            text.push_str(&format!("  {key:<width$}  {value}\n"));
        }
        say(output, &text)?;
        let answer = self.ask(
            output,
            &format!("{question} [yes|no]"),
            &|answer| match answer.to_ascii_lowercase().as_str() {
                "y" | "yes" => Ok(true),
                "n" | "no" | "" => Ok(false),
                _ => Err("type yes or no".into()),
            },
        )?;
        Ok(answer)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn run<T>(input: &str, act: impl FnOnce(&mut Prompter, &mut Vec<u8>) -> T) -> (T, String) {
        let mut input = input.as_bytes();
        let mut output = Vec::new();
        let value = act(&mut Prompter::new(&mut input), &mut output);
        (value, String::from_utf8(output).unwrap())
    }

    #[test]
    fn a_choice_is_asked_again_after_a_bad_answer() {
        let (value, shown) = run("vim\nwrap\n", |p, o| {
            p.choose(o, "Mode", &["wrap", "headless"])
        });
        assert_eq!(value.unwrap(), "wrap");
        assert!(shown.contains("Mode [wrap|headless]: "));
        assert!(shown.contains("type one of wrap|headless"));
        let (value, _) = run("a\nb\nc\n", |p, o| p.choose(o, "Mode", &["wrap"]));
        assert!(value.unwrap_err().to_string().contains("nothing changed"));
    }

    #[test]
    fn the_end_of_the_input_is_an_error_and_no_yes() {
        let (value, _) = run("", |p, o| p.choose(o, "Mode", &["wrap"]));
        assert!(value.is_err());
        let (value, _) = run("", |p, o| p.confirm(o, "x", &[]));
        assert!(value.is_err());
    }

    #[test]
    fn the_summary_shows_the_rows_and_only_yes_confirms() {
        let rows = [
            ("tool", "claude".to_string()),
            ("token", "GitHub sign-in".into()),
        ];
        let (value, shown) = run("yes\n", |p, o| p.confirm(o, "Agent bot:", &rows));
        assert!(value.unwrap());
        assert!(shown.contains("  tool   claude\n") && shown.contains("Agent bot:"));
        let (value, shown) = run("y\n", |p, o| {
            p.confirm_as(o, "Delete:", &rows, "Delete the Worker?")
        });
        assert!(value.unwrap());
        assert!(shown.contains("Delete the Worker? [yes|no]: ") && !shown.contains("Write these"));
        for no in ["no\n", "\n", "N\n"] {
            let (value, _) = run(no, |p, o| p.confirm(o, "Agent bot:", &rows));
            assert!(!value.unwrap(), "{no:?}");
        }
    }

    #[test]
    fn the_errors_name_the_flag_and_the_terminal() {
        let err = missing("--mode wrap|headless", "the kind of agent").to_string();
        assert!(
            err.contains("--mode") && err.contains("--interactive"),
            "{err}"
        );
        assert_eq!(missing("--tool", "x").exit_code(), 2);
        let err = no_terminal("coor agent new").to_string();
        assert!(err.contains("terminal"), "{err}");
    }
}
