//! `coor skill install|show`: copies the agent skill file of NeoTech/agent-swarm#5 into a repository; atomic write by temporary file and rename.

use std::borrow::Cow;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::CoorError;
use crate::skill_guard::check_folder_links;

/// The skill file as the build read it. A Windows checkout can give it CRLF
/// line ends, so use [`skill_text`] for each read.
/// `cargo package` cannot follow this path out of the crate folder: the
/// release work must copy the file into `cli/` first (decision 5.2).
const RAW_SKILL_TEXT: &str = include_str!("../../skill/coor/SKILL.md");

fn lf(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// The skill file, built into the binary so each `coor` installs its own
/// text. The line ends are always LF, on each platform.
pub fn skill_text() -> Cow<'static, str> {
    lf(RAW_SKILL_TEXT)
}

/// The folder that `coor skill install` writes to, relative to the current folder.
pub const DEFAULT_FOLDER: &str = ".claude/skills/coor";

/// The file name of the skill.
pub const FILE_NAME: &str = "SKILL.md";

/// The usage text of `coor skill`.
pub const SKILL_USAGE: &str = "\
Usage: coor skill install [--path <folder>] [--force]
       coor skill show

  install          write the agent skill file to <folder>/SKILL.md
                   (default folder: .claude/skills/coor in the current folder)
  show             print the skill file to stdout
  --path <folder>  the skill folder to write to
  --force          replace a SKILL.md that differs from the text of this coor

The section 'Add to your agent file' of the skill gives the lines for the
agent file of Claude Code and of Codex.
";

/// What `coor skill` must do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillAction {
    Install { folder: PathBuf, force: bool },
    Show,
    Help,
}

/// The result of an install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Installed {
    /// The file was not there and is written now.
    Written(PathBuf),
    /// A different file was replaced (`--force`).
    Replaced(PathBuf),
    /// The file has the same text already.
    Unchanged(PathBuf),
}

/// Parse the words after `coor skill`.
pub fn parse(words: &[String]) -> Result<SkillAction, CoorError> {
    let mut iter = words.iter();
    let verb = match iter.next() {
        None => return Ok(SkillAction::Help),
        Some(word) => word.as_str(),
    };
    let mut folder: Option<PathBuf> = None;
    let mut force = false;
    while let Some(word) = iter.next() {
        match word.as_str() {
            "--help" | "-h" => return Ok(SkillAction::Help),
            "--force" if verb == "install" => force = true,
            "--path" if verb == "install" => {
                let value = iter
                    .next()
                    .ok_or_else(|| CoorError::Usage("the option --path needs a value".into()))?;
                folder = Some(PathBuf::from(value));
            }
            other => match other.strip_prefix("--path=") {
                Some(value) if verb == "install" => folder = Some(PathBuf::from(value)),
                _ => {
                    return Err(CoorError::Usage(format!(
                        "unknown word '{other}' for 'coor skill {verb}'; run 'coor skill --help'"
                    )))
                }
            },
        }
    }
    match verb {
        "--help" | "-h" | "help" => Ok(SkillAction::Help),
        "show" => Ok(SkillAction::Show),
        "install" => {
            let folder = folder.unwrap_or_else(|| PathBuf::from(DEFAULT_FOLDER));
            if folder.as_os_str().is_empty() {
                return Err(CoorError::Usage("the option --path needs a folder".into()));
            }
            Ok(SkillAction::Install { folder, force })
        }
        other => Err(CoorError::Usage(format!(
            "unknown action '{other}'; use 'coor skill install' or 'coor skill show'"
        ))),
    }
}

fn io_error(what: &str, path: &Path, err: std::io::Error) -> CoorError {
    CoorError::Io(format!("cannot {what} {}: {err}", path.display()))
}

/// Write the skill file into `folder`, from the current folder.
pub fn install(folder: &Path, force: bool) -> Result<Installed, CoorError> {
    let base = std::env::current_dir()
        .map_err(|e| CoorError::Io(format!("cannot read the current folder: {e}")))?;
    install_in(&base, folder, force)
}

/// Write the skill file into `folder`. A relative `folder` starts at `base`.
/// A file with the same text is left as it is (CRLF line ends count as the
/// same text). A different file is replaced only with `force`. A symbolic
/// link is never written through: not at the file, and not at a folder of the
/// path when the link leaves the folder (`skill_guard`).
pub fn install_in(base: &Path, folder: &Path, force: bool) -> Result<Installed, CoorError> {
    check_folder_links(base, folder)?;
    let text = skill_text();
    // `shown` is the path as the caller gave it; `target` is where it is.
    let shown = folder.join(FILE_NAME);
    let folder = base.join(folder);
    let target = folder.join(FILE_NAME);
    let existed = match std::fs::symlink_metadata(&target) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(CoorError::Usage(format!(
                "{} is a symbolic link; coor does not write through it",
                shown.display()
            )))
        }
        Ok(meta) if !meta.is_file() => {
            return Err(CoorError::Usage(format!(
                "{} is not a file",
                shown.display()
            )))
        }
        Ok(_) => {
            let old = std::fs::read(&target).map_err(|e| io_error("read", &shown, e))?;
            if std::str::from_utf8(&old).is_ok_and(|old| lf(old) == text) {
                return Ok(Installed::Unchanged(shown));
            }
            if !force {
                return Err(CoorError::Usage(format!(
                    "{} differs from the skill of this coor; check the changes, then run again with --force",
                    shown.display()
                )));
            }
            true
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(err) => return Err(io_error("read", &shown, err)),
    };
    std::fs::create_dir_all(&folder).map_err(|e| io_error("make the folder", &folder, e))?;
    let temp = folder.join(format!(".{FILE_NAME}.tmp-{}", std::process::id()));
    // `create_new` refuses a file or a link that is already at the temporary
    // name, so the write never follows a link. That entry is not ours: it stays.
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|e| io_error("make the temporary file", &temp, e))?;
    let written = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .and_then(|()| {
            drop(file);
            std::fs::rename(&temp, &target)
        });
    if let Err(err) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(io_error("write", &shown, err));
    }
    Ok(if existed {
        Installed::Replaced(shown)
    } else {
        Installed::Written(shown)
    })
}

#[cfg(test)]
mod tests;
