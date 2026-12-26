//! The headless session of each tool profile of NeoTech/agent-swarm#286, for `coor agent run` (#330): program, flags, sandbox folders, environment and result capture; flags from the public help of each CLI and the fleet loop notes in #330.

use std::path::{Path, PathBuf};

use crate::error::CoorError;
use crate::preflight_tool::Tool;
use crate::session_folders;

/// The deny rules of each claude and grok session: no privilege change, no
/// history rewrite, no merge or close (the review rules decide those), and
/// no coor subcommand outside the round set of `session_guard::ROUND`
/// (NeoTech/agent-swarm#399). A guide, not a security control: an allowed
/// program (`find`, `awk`, `python3`, `node`, `make`, `cargo`) can run any
/// command (docs/decisions/330-agent-run.md). coor itself refuses the coor
/// rules in a session (`session_guard`). docs/agent.md lists each rule.
pub const DENY: [&str; 34] = [
    "Bash(sudo:*)",
    "Bash(su:*)",
    "Bash(git push --force:*)",
    "Bash(git push -f:*)",
    "Bash(git push --force-with-lease:*)",
    "Bash(git reset --hard:*)",
    "Bash(git clean:*)",
    "Bash(gh pr merge:*)",
    "Bash(gh pr close:*)",
    "Bash(gh issue close:*)",
    "Bash(gh repo delete:*)",
    "Bash(coor monitor:*)",
    "Bash(coor install:*)",
    "Bash(coor admin:*)",
    "Bash(coor token:*)",
    "Bash(coor skill install:*)",
    "Bash(coor login:*)",
    "Bash(coor self-update:*)",
    "Bash(coor join:*)",
    "Bash(coor backup:*)",
    "Bash(coor recovery:*)",
    "Bash(coor console:*)",
    "Bash(coor profile:*)",
    "Bash(coor bridge:*)",
    "Bash(coor update-order:*)",
    "Bash(coor agent:*)",
    "Bash(coor churn:*)",
    "Bash(coor metrics:*)",
    "Bash(coor model:*)",
    "Bash(coor job:*)",
    "Bash(coor runner:*)",
    "Bash(coor wrap:*)",
    "Bash(coor channel:*)",
    "Bash(coor repo:*)",
];

/// The tools of a headless claude session (`--permission-mode acceptEdits`).
/// coor: only the subcommands of one round (`session_guard::ROUND`).
pub const CLAUDE_ALLOWED: &str = "Read Edit Write Glob Grep TodoWrite Skill Agent \
Bash(git:*) Bash(gh:*) Bash(coor send:*) Bash(coor who:*) Bash(coor lease:*) \
Bash(coor queue:*) Bash(coor next:*) Bash(coor status:*) Bash(coor inbox:*) \
Bash(coor notes:*) Bash(coor process:*) Bash(coor digest:*) Bash(coor doctor:*) Bash(coor preflight:*) \
Bash(coor council:*) Bash(coor whoami:*) Bash(coor kinds:*) Bash(coor skill show:*) Bash(coor help:*) Bash(coor version) \
Bash(cargo:*) Bash(rustc:*) Bash(rustup:*) Bash(npm:*) \
Bash(npx:*) Bash(node:*) Bash(make:*) Bash(python3:*) Bash(ls:*) Bash(cat:*) Bash(head:*) \
Bash(tail:*) Bash(wc:*) Bash(grep:*) Bash(rg:*) Bash(sed:*) Bash(awk:*) Bash(find:*) Bash(sort:*) \
Bash(uniq:*) Bash(diff:*) Bash(mkdir:*) Bash(cp:*) Bash(mv:*) Bash(rm:*) Bash(touch:*) \
Bash(echo:*) Bash(printf:*) Bash(date:*) Bash(pwd) Bash(test:*) Bash(jq:*) Bash(sleep:*)";

/// API key variables. grok and agy run on the subscription login only.
pub const API_KEYS: [&str; 6] = [
    "XAI_API_KEY",
    "GROK_API_KEY",
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
];

/// The longest number of agy resumes of one session.
pub const AGY_RESUMES: u32 = 8;

/// The text of an agy resume.
pub const AGY_CONTINUE: &str = "Continue this job. A command that you started can be done now: check its output. \
Run each remaining command in the foreground and wait for it. Do all remaining steps, then end with your answer; \
its last line is RESULT: DONE <what> or RESULT: IDLE <why> or RESULT: STOPPED <why>.";

/// Where the answer of the session goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capture {
    /// stdout is the answer (claude, grok).
    Stdout,
    /// The tool writes the answer to the result file itself (codex `-o`).
    ResultFlag,
    /// stdout is one JSON object with `conversation_id` and `response` (agy).
    AgyJson,
}

/// The inputs of one session.
pub struct Input<'a> {
    pub tool: Tool,
    pub prompt: &'a str,
    pub clone: &'a Path,
    pub root: &'a Path,
    pub result: &'a Path,
    pub config_dir: &'a str,
    pub model: Option<&'a str>,
    /// agy: allow a Claude or GPT model (agent.env `AGY_ALLOW_CLAUDE_GPT=1`).
    pub allow_claude_gpt: bool,
    pub timeout_s: u64,
    pub env: &'a dyn Fn(&str) -> Option<String>,
}

/// The command of one session. No shell runs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub program: &'static str,
    pub args: Vec<String>,
    pub set_env: Vec<(String, String)>,
    pub remove_env: Vec<String>,
    pub capture: Capture,
    /// Lines for the loop log (a model that is not used, and why).
    pub notes: Vec<String>,
    /// The model that the session gets (`--model`/`-m`); `None`: the tool default (#468).
    pub model: Option<String>,
}

/// The MODEL of agent.env for `tool`: `Ok(Some(name))` is given to the
/// tool, `Ok(None)` means the tool default, `Err(why)` means the tool
/// default runs because the value is not usable for this tool. One rule for
/// the session and for `coor agent init --check` (#468).
pub fn checked_model(
    tool: Tool,
    model: Option<&str>,
    allow_claude_gpt: bool,
) -> Result<Option<&str>, String> {
    match model.filter(|m| !m.is_empty()) {
        None => Ok(None),
        Some(m) if !valid_model(m) => Err(format!(
            "MODEL {m:?} is not a model name: the tool default runs"
        )),
        Some(m) if tool == Tool::Grok && !m.starts_with("grok-") => Err(format!(
            "MODEL {m} is not a Grok model: the grok default runs"
        )),
        Some(m)
            if tool == Tool::Agy
                && !allow_claude_gpt
                && ["claude", "gpt"].iter().any(|p| m.starts_with(p)) =>
        {
            Err(format!(
                "MODEL {m} needs AGY_ALLOW_CLAUDE_GPT=1 in agent.env: the agy default runs"
            ))
        }
        Some(m) => Ok(Some(m)),
    }
}

/// True for a model name that cannot be a flag or hold a separator.
fn valid_model(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-/".contains(&b))
}

fn text(path: &Path) -> Result<String, CoorError> {
    path.to_str()
        .map(str::to_string)
        .ok_or_else(|| CoorError::Config(format!("{} is not a UTF-8 path", path.display())))
}

/// The session command of a tool.
pub fn plan(input: &Input) -> Result<Plan, CoorError> {
    let mut notes = Vec::new();
    let model =
        checked_model(input.tool, input.model, input.allow_claude_gpt).unwrap_or_else(|note| {
            notes.push(note);
            None
        });
    let prompt = input.prompt.to_string();
    let mut set_env = Vec::new();
    let mut remove_env: Vec<String> = Vec::new();
    let (program, args, capture) = match input.tool {
        Tool::Claude => {
            set_env.push(("CLAUDE_CONFIG_DIR".into(), input.config_dir.into()));
            let mut args = vec!["-p".into(), prompt, "--output-format".into(), "text".into()];
            args.extend(["--permission-mode".into(), "acceptEdits".into()]);
            args.extend(["--allowedTools".into(), CLAUDE_ALLOWED.into()]);
            args.extend([
                "--disallowedTools".into(),
                format!("{} WebFetch WebSearch", DENY.join(" ")),
            ]);
            if let Some(m) = model {
                args.extend(["--model".into(), m.into()]);
            }
            ("claude", args, Capture::Stdout)
        }
        Tool::Codex => {
            set_env.push(("CODEX_HOME".into(), input.config_dir.into()));
            let cargo = session_folders::session_cargo(input.clone, input.env)?;
            set_env.push(("CARGO_HOME".into(), text(&cargo)?));
            notes.extend(session_folders::cargo_note(input.clone, input.env)?);
            let roots: Vec<String> = session_folders::writable(input.clone, input.root, input.env)?
                .iter()
                .map(|p| {
                    text(p)
                        .map(serde_json::Value::String)
                        .map(|v| v.to_string())
                })
                .collect::<Result<_, _>>()?;
            let mut args = vec!["exec".into(), "-C".into(), text(input.clone)?];
            args.extend(["-s".into(), "workspace-write".into()]);
            args.extend(["-c".into(), "approval_policy=\"never\"".into()]);
            args.extend([
                "-c".into(),
                format!(
                    "sandbox_workspace_write.writable_roots=[{}]",
                    roots.join(",")
                ),
            ]);
            args.extend([
                "-c".into(),
                "sandbox_workspace_write.network_access=true".into(),
            ]);
            if let Some(m) = model {
                args.extend(["-m".into(), m.into()]);
            }
            args.extend(["--json".into(), "-o".into(), text(input.result)?, prompt]);
            ("codex", args, Capture::ResultFlag)
        }
        Tool::Grok => {
            remove_env.extend(API_KEYS.iter().map(|k| k.to_string()));
            let mut args = vec!["-p".into(), prompt, "--output-format".into(), "text".into()];
            args.extend(["--always-approve".into(), "--disable-web-search".into()]);
            args.extend(["--max-turns".into(), "400".into()]);
            for rule in DENY {
                args.extend(["--deny".into(), rule.into()]);
            }
            if let Some(m) = model {
                args.extend(["-m".into(), m.into()]);
            }
            ("grok", args, Capture::Stdout)
        }
        Tool::Agy => {
            remove_env.extend(API_KEYS.iter().map(|k| k.to_string()));
            let mut args = vec!["-p".into(), prompt, "--output-format".into(), "json".into()];
            args.extend(["--print-timeout".into(), format!("{}s", input.timeout_s)]);
            if let Some(m) = model {
                args.extend(["--model".into(), m.into()]);
            }
            ("agy", args, Capture::AgyJson)
        }
    };
    Ok(Plan {
        program,
        args,
        set_env,
        remove_env,
        capture,
        notes,
        model: model.map(str::to_string),
    })
}

/// The agy arguments that resume conversation `id`: the same flags with the
/// resume text, and `--conversation <id>`.
pub fn agy_resume(first: &Plan, id: &str) -> Vec<String> {
    let mut args = first.args.clone();
    if let Some(prompt) = args.get_mut(1) {
        *prompt = AGY_CONTINUE.into();
    }
    args.extend(["--conversation".into(), id.into()]);
    args
}

/// The conversation id and the answer of one agy JSON output.
pub fn agy_answer(stdout: &str) -> (Option<String>, String) {
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap_or_default();
    let id = value["conversation_id"]
        .as_str()
        .filter(|id| valid_model(id))
        .map(str::to_string);
    (id, value["response"].as_str().unwrap_or("").to_string())
}

/// The last `RESULT:` line of an answer (also in bold: `**RESULT:`).
pub fn result_line(answer: &str) -> Option<String> {
    answer
        .lines()
        .map(|line| line.trim().trim_start_matches('*'))
        .rfind(|line| line.starts_with("RESULT:"))
        .map(|line| line.trim_end_matches('*').chars().take(200).collect())
}

/// Find a program on PATH. On Windows it is an `.exe` file: that is what the
/// start of a process finds for a bare name.
pub fn find_program(name: &str, path: Option<&str>) -> Option<PathBuf> {
    find_file(&format!("{name}{}", std::env::consts::EXE_SUFFIX), path)
}

fn find_file(name: &str, path: Option<&str>) -> Option<PathBuf> {
    std::env::split_paths(path?)
        .map(|dir| dir.join(name))
        .find(|candidate| is_program(candidate))
}

/// The reason when Windows has the tool only as a batch file of a package
/// manager. A batch file cannot take the prompt, which has more than one line.
fn batch_file_only(name: &str, path: Option<&str>) -> Option<String> {
    let found = [".cmd", ".bat"]
        .iter()
        .find_map(|end| find_file(&format!("{name}{end}"), path))?;
    Some(format!(
        "{} is a batch file, and coor agent cannot give it a prompt: install the {name}.exe of the tool and put its folder on PATH",
        found.display()
    ))
}

fn is_program(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// The login folder that the session sees: it runs in the clone, so a
/// relative TOOL_CONFIG_DIR starts there (#579). An empty value stays empty.
pub fn login_folder(clone: &Path, config_dir: &str) -> String {
    match config_dir {
        "" => String::new(),
        dir => clone.join(dir).display().to_string(),
    }
}

/// Check that the tool is installed and has a login. The answer is the
/// reason of a refusal.
pub fn check_tool(tool: Tool, config_dir: &str, path: Option<&str>) -> Result<(), String> {
    let name = tool.name();
    if find_program(name, path).is_none() {
        if let Some(why) = batch_file_only(name, path).filter(|_| cfg!(windows)) {
            return Err(why);
        }
        return Err(format!(
            "the program {name} is not on PATH: install it, or give the service a PATH that has it"
        ));
    }
    let dir = Path::new(config_dir);
    if config_dir.is_empty() || !dir.is_dir() {
        return Err(format!(
            "the login folder of {name} ({config_dir}) does not exist: log in to {name} with that folder, or set TOOL_CONFIG_DIR in agent.env"
        ));
    }
    if tool == Tool::Codex && !dir.join("auth.json").is_file() {
        return Err(format!(
            "codex has no login in {config_dir} (no auth.json): run `codex login` with CODEX_HOME={config_dir}"
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "tool_session_tests.rs"]
mod tests;
