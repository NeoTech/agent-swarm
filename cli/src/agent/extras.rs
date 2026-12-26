//! The session settings of agent.env of NeoTech/agent-swarm#468: MODEL (the check of tool_session.rs), TOOL_ENV_FILE (KEY=value lines in the agent.env format of env_file.rs, for the environment of the tool only; mode 600; values never shown) and FOCUS_FILE (the standing instructions of the owner after the startup prompt).

use std::path::{Path, PathBuf};

use crate::preflight_tool::Tool;
use crate::session_folders::{self, Outside};
use crate::tool_session;

use super::env_file::{self as keys, AgentEnv};
use super::layout::Layout;

/// The heading of the owner's text in the startup prompt.
pub const FOCUS_HEADING: &str = "## Standing instructions of the owner (FOCUS_FILE)";
/// The longest focus text: the prompt goes to the tool as one argument.
pub const MAX_FOCUS_BYTES: u64 = 8 * 1024;
/// The longest TOOL_ENV_FILE (the limit of agent.env).
const MAX_TOOL_ENV_BYTES: u64 = 16 * 1024;

/// The files of one round, read and checked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extras {
    /// The variables of TOOL_ENV_FILE. Never logged: only the keys are shown.
    pub tool_env: Vec<(String, String)>,
    pub tool_env_file: Option<PathBuf>,
    /// The text of FOCUS_FILE, trimmed.
    pub focus: Option<String>,
    pub focus_file: Option<PathBuf>,
}

impl Extras {
    /// The names of the TOOL_ENV_FILE variables, with no value.
    pub fn keys(&self) -> String {
        let names: Vec<&str> = self.tool_env.iter().map(|(k, _)| k.as_str()).collect();
        names.join(", ")
    }

    /// The text for the `session start` line of the loop log. Empty with no file.
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let Some(file) = &self.tool_env_file {
            parts.push(format!(
                ", tool environment from {} ({})",
                file.display(),
                self.keys()
            ));
        }
        if let Some(file) = &self.focus_file {
            parts.push(format!(", focus from {}", file.display()));
        }
        parts.concat()
    }
}

/// A file path of agent.env: a full path, or a path in the agent folder.
pub fn path_of(root: &Path, value: &str) -> PathBuf {
    let path = Path::new(value);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }
}

fn value<'a>(env: &'a AgentEnv, key: &str) -> Option<&'a str> {
    env.get(key).filter(|v| !v.is_empty())
}

/// Read and check both files. The error names the key and the file, never
/// a value. A missing or bad file is an error, not a skip.
pub fn load(env: &AgentEnv, root: &Path, tool: Tool) -> Result<Extras, String> {
    let (tool_env_file, tool_env) = match load_tool_env(env, root, tool)? {
        Some((path, vars)) => (Some(path), vars),
        None => (None, Vec::new()),
    };
    let (focus_file, focus) = match load_focus(env, root)? {
        Some((path, text)) => (Some(path), Some(text)),
        None => (None, None),
    };
    Ok(Extras {
        tool_env,
        tool_env_file,
        focus,
        focus_file,
    })
}

/// [`load`], and for codex the folders of the session: each file and program
/// that the loop uses is outside them, and they exist. `program` is the coor
/// executable of the loop.
pub fn ready(
    env: &AgentEnv,
    layout: &Layout,
    tool: Tool,
    vars: &dyn Fn(&str) -> Option<String>,
    program: Option<&Path>,
) -> Result<Extras, String> {
    let extras = load(env, &layout.root, tool)?;
    if tool != Tool::Codex {
        return Ok(extras);
    }
    let clone = PathBuf::from(value(env, keys::CLONE).unwrap_or(""));
    let login = tool_session::login_folder(&clone, value(env, keys::TOOL_CONFIG_DIR).unwrap_or(""));
    let own = |name: &str| {
        let mut set = extras.tool_env.iter().rev();
        set.find(|(key, _)| key == name).map(|(_, v)| v.clone())
    };
    let variable = if cfg!(windows) { "TEMP" } else { "TMPDIR" };
    let tmpdir = own(variable).or_else(|| vars(variable));
    let outside = Outside {
        login: PathBuf::from(login),
        tool_env: extras.tool_env_file.clone(),
        paths: vars("PATH").into_iter().chain(own("PATH")).collect(),
        program: program.map(Path::to_path_buf),
        temporary: session_folders::temporary(&clone, tmpdir.as_deref()),
    };
    session_folders::check(&clone, &layout.root, &outside, vars).map_err(|err| err.to_string())?;
    session_folders::prepare(&layout.root, vars).map_err(|err| err.to_string())?;
    Ok(extras)
}

type ToolEnv = Option<(PathBuf, Vec<(String, String)>)>;

fn load_tool_env(env: &AgentEnv, root: &Path, tool: Tool) -> Result<ToolEnv, String> {
    let Some(v) = value(env, keys::TOOL_ENV_FILE) else {
        return Ok(None);
    };
    let path = path_of(root, v);
    let vars = read_tool_env(&path, tool)
        .map_err(|why| format!("TOOL_ENV_FILE {}: {why}", path.display()))?;
    Ok(Some((path, vars)))
}

fn load_focus(env: &AgentEnv, root: &Path) -> Result<Option<(PathBuf, String)>, String> {
    let Some(v) = value(env, keys::FOCUS_FILE) else {
        return Ok(None);
    };
    let path = path_of(root, v);
    let text = read_focus(&path).map_err(|why| format!("FOCUS_FILE {}: {why}", path.display()))?;
    Ok(Some((path, text)))
}

/// A regular file (a link to one is followed) of at most `max` bytes.
fn regular(path: &Path, max: u64) -> Result<std::fs::Metadata, String> {
    let meta = std::fs::metadata(path).map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => "the file does not exist".to_string(),
        _ => format!("cannot read the file: {err}"),
    })?;
    if !meta.is_file() {
        return Err("it is not a regular file".into());
    }
    if meta.len() > max {
        return Err(format!("the file is larger than {max} bytes"));
    }
    Ok(meta)
}

/// The variables of a TOOL_ENV_FILE. The file can hold a token, so it must
/// have no group or other permission, and no error shows a value.
pub fn read_tool_env(path: &Path, tool: Tool) -> Result<Vec<(String, String)>, String> {
    let _meta = regular(path, MAX_TOOL_ENV_BYTES)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = _meta.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Err(format!(
                "the file has mode {mode:o}, but it can hold a token: run chmod 600 on it"
            ));
        }
    }
    #[cfg(windows)]
    {
        let file =
            std::fs::File::open(path).map_err(|err| format!("cannot read the file: {err}"))?;
        if crate::secret_permissions::check(path, &file, &_meta).is_err() {
            return Err(
                "the access list of the file can let a different user read it, but it can hold a token: \
                 run icacls <file> /inheritance:r /grant:r \"%USERNAME%:F\""
                    .into(),
            );
        }
    }
    let text =
        std::fs::read_to_string(path).map_err(|err| format!("cannot read the file: {err}"))?;
    // The parser names the line and the key in an error, never the value.
    let parsed = AgentEnv::parse(&text)?;
    let mut vars = Vec::with_capacity(parsed.values.len());
    for (key, value) in parsed.values {
        if let Some(why) = reserved(tool, &key) {
            return Err(format!("{key} {why}"));
        }
        vars.push((key, value));
    }
    Ok(vars)
}

/// Why a variable cannot come from TOOL_ENV_FILE: coor sets or removes it
/// for each session. `None`: the variable is free.
fn reserved(tool: Tool, key: &str) -> Option<&'static str> {
    if key.starts_with("COOR_") {
        return Some("is a coor setting: the loop sets it for each session");
    }
    if tool.config_folder().0 == Some(key) {
        return Some("is the login folder of the tool: set TOOL_CONFIG_DIR in agent.env");
    }
    // The codex sandbox may write only the cargo and sccache folders of the
    // loop environment (`session_folders::writable`).
    if tool == Tool::Codex && matches!(key, "CARGO_HOME" | "SCCACHE_DIR") {
        return Some(
            "sets a folder outside the codex sandbox: set it in the environment of the loop",
        );
    }
    if matches!(tool, Tool::Grok | Tool::Agy) && tool_session::API_KEYS.contains(&key) {
        return Some("is an API key: grok and agy run on the subscription login only");
    }
    let marker = Tool::ALL.iter().any(|t| {
        crate::preflight_tool::builtin(*t)
            .markers
            .iter()
            .any(|m| m == key)
    });
    marker.then_some("marks a running tool session: coor removes it for each session")
}

/// The text of a FOCUS_FILE: UTF-8, not empty, no control character except
/// a line end or a tab, at most [`MAX_FOCUS_BYTES`].
pub fn read_focus(path: &Path) -> Result<String, String> {
    regular(path, MAX_FOCUS_BYTES)?;
    let text =
        std::fs::read_to_string(path).map_err(|err| format!("cannot read the file: {err}"))?;
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err("the file has a control character".into());
    }
    let text = text.trim();
    if text.is_empty() {
        return Err("the file is empty".into());
    }
    Ok(text.to_string())
}

/// The startup prompt with the owner's text after it, under its heading.
/// The startup prompt with the process-version notice after it.
pub fn add_process(prompt: &str, note: &str) -> String {
    format!(
        "{prompt}\n\n## Process version\n\nThe channel process version is newer than the version \
this loop last recorded. Do the steps below before you take a lease.\n\n{note}\n"
    )
}

pub fn add_focus(prompt: &str, focus: &str) -> String {
    format!(
        "{prompt}\n\n{FOCUS_HEADING}\n\nThe owner of this agent wrote these standing instructions. \
Follow them in each round, inside the rules of the startup text above. The last line of your \
answer is still the RESULT line.\n\n{focus}\n"
    )
}

/// The `setting:` lines of `coor agent init` for MODEL, TOOL_ENV_FILE and
/// FOCUS_FILE. The flag is true for a problem.
pub fn report(env: &AgentEnv, root: &Path, tool: Tool) -> Vec<(String, bool)> {
    let name = tool.name();
    let allow = value(env, keys::AGY_ALLOW_CLAUDE_GPT) == Some("1");
    let model = match tool_session::checked_model(tool, value(env, keys::MODEL), allow) {
        Ok(Some(m)) => (
            format!("MODEL {m}: the model of each {name} session"),
            false,
        ),
        Ok(None) => (format!("MODEL not set: the default model of {name}"), false),
        Err(why) => (why, true),
    };
    let tool_env = match load_tool_env(env, root, tool) {
        Ok(Some((path, vars))) => {
            let names: Vec<&str> = vars.iter().map(|(k, _)| k.as_str()).collect();
            (
                format!(
                    "TOOL_ENV_FILE {}: {} for the {name} environment only ({}); the values are not shown",
                    path.display(),
                    super::soak_report::count(vars.len(), "variable"),
                    names.join(", ")
                ),
                false,
            )
        }
        Ok(None) => ("TOOL_ENV_FILE not set".to_string(), false),
        Err(why) => (why, true),
    };
    let focus = match load_focus(env, root) {
        Ok(Some((path, text))) => (
            format!(
                "FOCUS_FILE {}: {} bytes of standing instructions after the startup prompt",
                path.display(),
                text.len()
            ),
            false,
        ),
        Ok(None) => ("FOCUS_FILE not set".to_string(), false),
        Err(why) => (why, true),
    };
    vec![model, tool_env, focus]
}

impl super::run::Loop<'_> {
    /// The first preflight step of a round: read both files again and check
    /// the folders of the session. A missing or bad file is a WAIT with its
    /// reason in the log, not a skip.
    /// `Err(seconds)` to wait, as [`Self::preflight`].
    pub fn files_ready(&mut self) -> Result<Extras, u64> {
        // The path of the start: after an install `current_exe` can name a deleted file.
        let program = self.update.exe.as_deref();
        ready(&self.agent_env, &self.layout, self.tool, self.env, program).map_err(|why| {
            let wait = self.limit(keys::IDLE_SLEEP_S);
            self.log
                .line(&format!("preflight WAIT {why}: next try in {wait} s"));
            wait
        })
    }
}

#[cfg(test)]
#[path = "extras_tests.rs"]
mod tests;
