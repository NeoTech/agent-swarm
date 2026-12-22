//! The deny policy as Codex rules (NeoTech/agent-swarm#522): one file in `$CODEX_HOME/rules` with a `prefix_rule(pattern, decision = "forbidden")` for each command, checked with `codex execpolicy check` before the start; forms from the public Codex docs (Rules).

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::CoorError;
use crate::issue_source;

use super::Policy;

pub const TOOL: &str = "codex";

/// The limit of the rule check.
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);

/// The rule file of this settings folder. Codex reads each `*.rules` file of
/// the folder, and the strictest decision wins. So agents that share one
/// `CODEX_HOME` each have their own file, and none removes a rule of another.
fn rules_file(home: &Path, env: &dyn Fn(&str) -> Option<String>) -> Result<PathBuf, CoorError> {
    let set = |key: &str| env(key).filter(|value| !value.trim().is_empty());
    let folder = match set("CODEX_HOME") {
        Some(folder) => PathBuf::from(folder),
        None => set("HOME")
            .or_else(|| set("USERPROFILE"))
            .map(|user| Path::new(&user).join(".codex"))
            .ok_or_else(|| {
                CoorError::Config(
                    "cannot find the Codex folder for the deny rules: set CODEX_HOME".into(),
                )
            })?,
    };
    // The real path: a symlink to the same settings folder gives the same file.
    let home = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    let id = super::hex(&home.to_string_lossy(), 16);
    Ok(folder.join("rules").join(format!("coor-deny-{id}.rules")))
}

/// The commit after the monitor start can replace or remove the rule file:
/// no folder has its name. Checked before the monitor start, so a start that
/// cannot change the rules moves no cursor.
fn check_target(file: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(file) {
        Ok(meta) if meta.is_dir() => Err(format!(
            "{} is a folder, not a rule file: remove it",
            file.display()
        )),
        _ => Ok(()),
    }
}

/// The text of the rule file. The words have only safe characters
/// (`is_word`), so no word can end its string.
pub(super) fn rules_text(policy: &Policy, version: &str) -> String {
    let mut text = format!(
        "# Written by coor wrap at each start: deny policy {version}. Do not edit.\n# Change [wrap.deny] in the config.toml of the agent (docs/wrap.md).\n"
    );
    for prefix in &policy.prefixes {
        let words: Vec<String> = prefix.iter().map(|word| format!("\"{word}\"")).collect();
        text.push_str(&format!(
            "prefix_rule(pattern = [{}], decision = \"forbidden\")\n",
            words.join(", ")
        ));
    }
    text
}

/// A change of the rule folder that waits until the start checks of `coor wrap` pass. A
/// second start of the same agent that is refused must not touch the rules of the first.
/// A drop with no `commit` removes the checked draft and changes nothing else.
#[derive(Debug, Default)]
pub struct Change {
    /// The checked draft that replaces `file` at the commit.
    draft: Option<PathBuf>,
    /// The rule file: replaced by `draft`, or removed when there is no draft.
    file: Option<PathBuf>,
}

impl Change {
    /// Put the checked rules in place, or remove the rules of an earlier start.
    pub fn commit(mut self) -> Result<(), CoorError> {
        let (draft, file) = (self.draft.take(), self.file.take());
        match (draft, file) {
            (Some(draft), Some(file)) => std::fs::rename(&draft, &file).map_err(|err| {
                let _ = std::fs::remove_file(&draft);
                CoorError::Config(format!(
                    "the deny policy cannot be applied, so codex does not start: cannot write {}: {err}",
                    file.display()
                ))
            }),
            (None, Some(file)) => match std::fs::remove_file(&file) {
                Ok(()) => Ok(()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(err) => Err(CoorError::Io(format!(
                    "cannot remove the old deny rules {}: {err}",
                    file.display()
                ))),
            },
            (draft, None) => {
                if let Some(draft) = draft {
                    let _ = std::fs::remove_file(draft);
                }
                Ok(())
            }
        }
    }
}

impl Drop for Change {
    fn drop(&mut self) {
        if let Some(draft) = self.draft.take() {
            let _ = std::fs::remove_file(draft);
        }
    }
}

/// Write the rules and let Codex check them. The commit of the change puts them in place.
pub(super) fn apply(
    policy: &Policy,
    version: &str,
    program: &str,
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<(PathBuf, Change), CoorError> {
    let file = rules_file(home, env)?;
    let refuse = |why: String| {
        CoorError::Config(format!(
            "the deny policy cannot be applied, so codex does not start: {why}"
        ))
    };
    check_target(&file).map_err(refuse)?;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)
            .map_err(|err| refuse(format!("cannot make {}: {err}", folder.display())))?;
    }
    // The name does not end with `.rules`: Codex never loads the unchecked file.
    let draft = file.with_extension(format!("rules.{}.tmp", std::process::id()));
    let change = Change {
        draft: Some(draft.clone()),
        file: Some(file.clone()),
    };
    std::fs::write(&draft, rules_text(policy, version))
        .map_err(|err| format!("cannot write {}: {err}", draft.display()))
        .and_then(|()| check(policy, program, &draft))
        .map_err(refuse)?;
    Ok((file, change))
}

/// A start script is not `codex` itself: only a program whose file name is
/// `codex` (or `codex.exe` on Windows) runs `execpolicy check`; each other
/// program uses `codex` from `PATH` (#547).
pub(super) fn check_program(program: &str, windows: bool) -> &str {
    let is_codex = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == TOOL || (windows && name.eq_ignore_ascii_case("codex.exe")));
    if is_codex {
        program
    } else {
        TOOL
    }
}

/// Codex must read the file and refuse the first command of the policy.
fn check(policy: &Policy, program: &str, file: &Path) -> Result<(), String> {
    let program = check_program(program, cfg!(windows));
    let sample = policy.prefixes.first().ok_or("the policy has no command")?;
    let mut args: Vec<String> = ["execpolicy", "check", "--rules"].map(String::from).into();
    args.push(file.display().to_string());
    args.push("--".into());
    args.extend(sample.iter().cloned());
    let answer = issue_source::run_with_hint(
        program,
        &args,
        CHECK_TIMEOUT,
        "coor needs codex to check the rules",
    )
    .map_err(|err| err.to_string())?;
    let value: serde_json::Value = serde_json::from_str(&answer)
        .map_err(|_| "'codex execpolicy check' gave no JSON answer".to_string())?;
    if value["decision"] == "forbidden" {
        Ok(())
    } else {
        Err(format!(
            "'codex execpolicy check' does not refuse '{}' with the written rules",
            sample.join(" ")
        ))
    }
}

/// The removal of the file of an earlier start: the policy of this folder is off now.
/// A folder at the name of the file stops the start before the monitor.
pub(super) fn remove(
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Change, CoorError> {
    let file = rules_file(home, env).ok();
    if let Some(file) = &file {
        check_target(file).map_err(|why| {
            CoorError::Config(format!(
                "the old deny rules cannot be removed, so codex does not start: {why}"
            ))
        })?;
    }
    Ok(Change { draft: None, file })
}
