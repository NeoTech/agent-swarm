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
/// keeps it; a wrong mode is repaired. A link or a folder at `path` is
/// refused, and no step follows a link: the file is opened with
/// `O_NOFOLLOW`, and a new text goes to a new file of a random name
/// (`create_new`, with the final mode at creation), then a rename.
pub fn ensure_file(
    path: &Path,
    text: &str,
    mode: u32,
    report: &mut Report,
) -> Result<(), CoorError> {
    let io = |what: &str, err: std::io::Error| {
        CoorError::Io(format!("cannot {what} {}: {err}", path.display()))
    };
    let not_file = || {
        CoorError::Config(format!(
            "{} must be a regular file, not a link or a folder",
            path.display()
        ))
    };
    match std::fs::symlink_metadata(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(io("read", err)),
        Ok(meta) if !meta.is_file() => return Err(not_file()),
        Ok(_) => {}
    }
    let old = match open_no_link(path) {
        Ok(file) => Some(file),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err(not_file()),
    };
    let Some(mut file) = old else {
        if report.change(format!("write {}", path.display()))? {
            write_new(path, text, mode)?;
        }
        return Ok(());
    };
    let meta = file.metadata().map_err(|e| io("read", e))?;
    if !meta.is_file() {
        return Err(not_file());
    }
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut file, &mut bytes).map_err(|e| io("read", e))?;
    if bytes != text.as_bytes() {
        if report.change(format!("replace {}", path.display()))? {
            write_new(path, text, mode)?;
        }
        return Ok(());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let now = meta.permissions().mode() & 0o777;
        if now != mode
            && report.change(format!(
                "set the mode of {} from {now:o} to {mode:o}",
                path.display()
            ))?
        {
            // The open file, not the path: a link put there now is not followed.
            file.set_permissions(std::fs::Permissions::from_mode(mode))
                .map_err(|e| io("change the mode of", e))?;
        }
    }
    #[cfg(not(unix))]
    let _ = (meta, mode);
    Ok(())
}

/// Open an existing file for reading; a link at `path` is an error.
fn open_no_link(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    options.open(path)
}

/// Write `text` to a new file of a random name in the folder of `path`, with
/// `mode` from its creation, then rename it to `path`. The rename replaces
/// the entry `path` itself; it never writes through a link.
fn write_new(path: &Path, text: &str, mode: u32) -> Result<(), CoorError> {
    use std::io::Write;
    let failed = |what: &str, err: std::io::Error| {
        CoorError::Io(format!("cannot {what} {}: {err}", path.display()))
    };
    let mut random = [0u8; 8];
    getrandom::fill(&mut random)
        .map_err(|err| CoorError::Io(format!("no random source for a file name: {err}")))?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let suffix: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let temp = path.with_file_name(format!(".{name}.coor-new-{}-{suffix}", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode);
    }
    let mut file = options.open(&temp).map_err(|e| failed("write", e))?;
    let written = (|| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // The umask can take bits away at creation: set the exact mode.
            file.set_permissions(std::fs::Permissions::from_mode(mode))?;
        }
        #[cfg(not(unix))]
        let _ = mode;
        file.write_all(text.as_bytes())?;
        file.sync_all()
    })();
    // Windows does not rename an open file.
    drop(file);
    let written = written.and_then(|()| std::fs::rename(&temp, path));
    if let Err(err) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(failed("write", err));
    }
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

    #[cfg(unix)]
    mod files {
        use super::super::*;
        use std::os::unix::fs::PermissionsExt;

        struct Dir(std::path::PathBuf);
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        fn dir(name: &str) -> Dir {
            let dir =
                std::env::temp_dir().join(format!("coor-wrap-files-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }
        fn mode(path: &Path) -> u32 {
            std::fs::symlink_metadata(path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        }
        fn ensure(path: &Path, text: &str, mode: u32) -> Result<(), CoorError> {
            let mut out = Vec::new();
            ensure_file(path, text, mode, &mut Report::new(false, &mut out))
        }

        #[test]
        fn a_new_file_has_its_mode_and_a_planted_temp_link_is_not_followed() {
            let d = dir("temp");
            let victim = d.0.join("victim");
            std::fs::write(&victim, "keep\n").unwrap();
            std::fs::set_permissions(&victim, std::fs::Permissions::from_mode(0o644)).unwrap();
            // The old fixed temporary names.
            for name in ["start.coor-new", ".start.sh.coor-new"] {
                std::os::unix::fs::symlink(&victim, d.0.join(name)).unwrap();
            }
            let start = d.0.join("start.sh");
            ensure(&start, "#!/bin/sh\n", 0o700).unwrap();
            assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep\n");
            assert_eq!(mode(&victim), 0o644);
            assert!(std::fs::symlink_metadata(&start).unwrap().is_file());
            assert_eq!(mode(&start), 0o700);
            ensure(&d.0.join("wrap.env"), "A=1\n", 0o600).unwrap();
            assert_eq!(mode(&d.0.join("wrap.env")), 0o600);
            // A new text replaces the file; no temporary file stays.
            ensure(&start, "#!/bin/sh\nexit 0\n", 0o700).unwrap();
            assert_eq!(
                std::fs::read_to_string(&start).unwrap(),
                "#!/bin/sh\nexit 0\n"
            );
            let left: Vec<_> = std::fs::read_dir(&d.0)
                .unwrap()
                .filter_map(|e| e.ok()?.file_name().into_string().ok())
                .filter(|n| n.contains("coor-new-"))
                .collect();
            assert!(left.is_empty(), "{left:?}");
            // A wrong mode is repaired.
            std::fs::set_permissions(&start, std::fs::Permissions::from_mode(0o755)).unwrap();
            ensure(&start, "#!/bin/sh\nexit 0\n", 0o700).unwrap();
            assert_eq!(mode(&start), 0o700);
        }

        #[test]
        fn a_link_at_the_file_is_refused_and_its_target_stays() {
            let d = dir("link");
            let victim = d.0.join("victim");
            std::fs::write(&victim, "keep\n").unwrap();
            std::fs::set_permissions(&victim, std::fs::Permissions::from_mode(0o644)).unwrap();
            for (name, file_mode) in [("start.sh", 0o700), ("wrap.env", 0o600)] {
                let path = d.0.join(name);
                std::os::unix::fs::symlink(&victim, &path).unwrap();
                for text in ["keep\n", "new\n"] {
                    let err = ensure(&path, text, file_mode).unwrap_err().to_string();
                    assert!(err.contains("not a link"), "{err}");
                }
                assert!(std::fs::symlink_metadata(&path)
                    .unwrap()
                    .file_type()
                    .is_symlink());
            }
            assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep\n");
            assert_eq!(mode(&victim), 0o644);
            std::fs::create_dir(d.0.join("folder")).unwrap();
            assert!(ensure(&d.0.join("folder"), "x", 0o600).is_err());
        }
    }
}
