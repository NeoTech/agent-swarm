//! The files of a wrapped agent of `coor agent new` (NeoTech/agent-swarm#497): wrap.env (the KEY=value form of agent.env) and start.sh, the start line of `coor wrap`; quoting of POSIX sh (XCU 2.2.2, single quotes).

use std::path::Path;

use crate::error::CoorError;
use crate::preflight_tool::Tool;

use super::env_file::AgentEnv;
use super::init::Report;

/// The settings of a wrapped agent. Its presence marks the mode wrap.
pub const WRAP_ENV: &str = "wrap.env";
/// The start script of a wrapped agent (mode 700).
pub const START_FILE: &str = "start.sh";

pub const AGENT: &str = "AGENT";
pub const TOOL: &str = "TOOL";
pub const COOR_HOME: &str = "COOR_HOME";
pub const WORK_DIR: &str = "WORK_DIR";
pub const REPO: &str = "REPO";
pub const FORK: &str = "FORK";
pub const GIT_BASE: &str = "GIT_BASE";
/// The number of tool words; each word is `TOOL_ARG_<n>`, from 1.
pub const TOOL_ARGS: &str = "TOOL_ARGS";

const ORDER: [&str; 8] = [
    AGENT, TOOL, COOR_HOME, WORK_DIR, REPO, FORK, GIT_BASE, TOOL_ARGS,
];

const HEADER: &str = "# The settings of one wrapped coor agent. `coor agent new --mode wrap` writes this file (NeoTech/agent-swarm#497).\n# A later run reads TOOL, COOR_HOME, WORK_DIR, the clone keys and the tool words from it.\n";

/// The most tool words.
const MAX_ARGS: usize = 64;

/// The tool words of wrap.env.
pub fn tool_args(env: &AgentEnv) -> Vec<String> {
    let count = env
        .get(TOOL_ARGS)
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(0)
        .min(MAX_ARGS);
    (1..=count)
        .filter_map(|n| {
            let key = format!("TOOL_ARG_{n}");
            env.get(&key).map(str::to_string)
        })
        .collect()
}

/// The wrap.env values.
pub fn env_of(set: &[(&str, String)], args: &[String]) -> Result<AgentEnv, CoorError> {
    if args.len() > MAX_ARGS {
        return Err(CoorError::Usage(format!(
            "give at most {MAX_ARGS} tool words after --"
        )));
    }
    let mut env = AgentEnv::default();
    for (key, value) in set {
        env.set(key, value);
    }
    env.set(TOOL_ARGS, &args.len().to_string());
    for (n, word) in args.iter().enumerate() {
        env.set(&format!("TOOL_ARG_{}", n + 1), word);
    }
    Ok(env)
}

/// The text of wrap.env. A tool word with a quote, a backslash or a control
/// character is refused here, before a write.
pub fn render(env: &AgentEnv) -> Result<String, CoorError> {
    env.render_with(HEADER, &ORDER)
        .map_err(|err| CoorError::Usage(format!("{WRAP_ENV}: {err}")))
}

/// A word for sh: as it is when it is safe, else in single quotes.
pub fn sh_quote(word: &str) -> String {
    let safe = !word.is_empty()
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_./:@+-,=".contains(&b));
    if safe {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// The command of the start line: `COOR_HOME=<home> coor wrap --tool <tool> -- <tool> <args>`.
pub fn command(home: &str, tool: Tool, args: &[String]) -> String {
    let mut words = vec![
        format!("COOR_HOME={}", sh_quote(home)),
        "coor".into(),
        "wrap".into(),
        "--tool".into(),
        tool.name().into(),
        "--".into(),
        tool.name().into(),
    ];
    words.extend(args.iter().map(|w| sh_quote(w)));
    words.join(" ")
}

/// The text of start.sh: go to the work folder, then run the command.
pub fn start_text(name: &str, work: &str, home: &str, tool: Tool, args: &[String]) -> String {
    format!(
        "#!/bin/sh\n# Start the wrapped coor agent {name}. `coor agent new` writes this file (NeoTech/agent-swarm#497).\ncd {} || exit 1\nexec env {}\n",
        sh_quote(work),
        command(home, tool, args)
    )
}

/// Make the file `path` hold `text` with `mode`. A file with the same text
/// keeps it; a wrong mode is repaired. The write goes through a new file
/// and a rename.
pub fn ensure_file(
    path: &Path,
    text: &str,
    mode: u32,
    report: &mut Report,
) -> Result<(), CoorError> {
    let io = |what: &str, err: std::io::Error| {
        CoorError::Io(format!("cannot {what} {}: {err}", path.display()))
    };
    let old = match std::fs::symlink_metadata(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(io("read", err)),
        Ok(meta) if !meta.is_file() => {
            return Err(CoorError::Config(format!(
                "{} must be a regular file, not a link or a folder",
                path.display()
            )))
        }
        Ok(meta) => Some((std::fs::read(path).map_err(|e| io("read", e))?, meta)),
    };
    match &old {
        Some((bytes, _)) if bytes == text.as_bytes() => {}
        _ => {
            let what = match old {
                None => format!("write {}", path.display()),
                Some(_) => format!("replace {}", path.display()),
            };
            if report.change(what)? {
                let temp = path.with_extension("coor-new");
                std::fs::write(&temp, text).map_err(|e| io("write", e))?;
                set_mode(&temp, mode)?;
                std::fs::rename(&temp, path).map_err(|e| io("replace", e))?;
            }
            return Ok(());
        }
    }
    #[cfg(unix)]
    if let Some((_, meta)) = old {
        use std::os::unix::fs::PermissionsExt;
        let now = meta.permissions().mode() & 0o777;
        if now != mode
            && report.change(format!(
                "set the mode of {} from {now:o} to {mode:o}",
                path.display()
            ))?
        {
            set_mode(path, mode)?;
        }
    }
    Ok(())
}

fn set_mode(path: &Path, mode: u32) -> Result<(), CoorError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|err| {
            CoorError::Io(format!(
                "cannot change the mode of {}: {err}",
                path.display()
            ))
        })?;
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_start_text_quotes_each_word_for_sh() {
        let args = vec!["--model".to_string(), "it's mine".into()];
        let text = start_text("bot", "/w/my repo", "/a/bot/coor", Tool::Claude, &args);
        assert!(text.starts_with("#!/bin/sh\n"));
        assert!(text.contains("cd '/w/my repo' || exit 1\n"), "{text}");
        assert!(text.contains(
            "exec env COOR_HOME=/a/bot/coor coor wrap --tool claude -- claude --model 'it'\\''s mine'\n"
        ), "{text}");
        assert_eq!(sh_quote(""), "''");
        assert_eq!(sh_quote("$HOME"), "'$HOME'");
    }

    #[test]
    fn the_tool_words_go_through_wrap_env() {
        let args = vec!["--model".to_string(), "opus 4".into()];
        let env = env_of(&[(TOOL, "claude".into())], &args).unwrap();
        let text = render(&env).unwrap();
        let back = AgentEnv::parse(&text).unwrap();
        assert_eq!(tool_args(&back), args);
        assert_eq!(back.get(TOOL), Some("claude"));
        let quote = env_of(&[], &["a\"b".to_string()]).unwrap();
        assert!(render(&quote).is_err());
    }
}
