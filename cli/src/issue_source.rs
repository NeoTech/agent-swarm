//! Where `coor next` gets the open issues: a JSON file, stdin, or the GitHub CLI as a child process (`gh issue list`, GitHub CLI manual). The child holds the GitHub login: coor and the broker never read a GitHub token.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::error::{one_line, CoorError};

/// The largest issue list that coor reads.
pub const MAX_LIST_BYTES: u64 = 64 * 1024 * 1024;
/// The limit of `gh issue list`. A list of this size can be cut.
pub const GH_LIMIT: usize = 1000;
/// Environment variable for the program that gives the issue list.
pub const ENV_GH: &str = "COOR_GH";

/// The source of the issue list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    File(PathBuf),
    Stdin,
    /// Run `<program> issue list --repo <repo> ...`.
    Gh {
        program: String,
        repo: String,
        timeout: Duration,
    },
}

impl Source {
    /// The source for `--issues <file>` (`-` is stdin), or the GitHub CLI.
    pub fn select(issues: Option<&Path>, program: Option<String>, repo: &str) -> Source {
        match issues {
            Some(path) if path == Path::new("-") => Source::Stdin,
            Some(path) => Source::File(path.to_path_buf()),
            None => Source::Gh {
                program: program
                    .filter(|p| !p.trim().is_empty())
                    .unwrap_or_else(|| "gh".into()),
                repo: repo.to_string(),
                timeout: Duration::from_secs(120),
            },
        }
    }
}

fn read_bounded(mut input: impl Read, what: &str) -> Result<String, CoorError> {
    let mut bytes = Vec::new();
    input
        .by_ref()
        .take(MAX_LIST_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| CoorError::Io(format!("cannot read {what}: {err}")))?;
    if bytes.len() as u64 > MAX_LIST_BYTES {
        return Err(CoorError::Io(format!(
            "{what} is larger than {MAX_LIST_BYTES} bytes"
        )));
    }
    String::from_utf8(bytes).map_err(|_| CoorError::Io(format!("{what} is not valid UTF-8")))
}

/// The arguments of the GitHub CLI. The repository is the channel name.
pub fn gh_args(repo: &str) -> Vec<String> {
    let limit = GH_LIMIT.to_string();
    [
        "issue",
        "list",
        "--repo",
        repo,
        "--state",
        "open",
        "--limit",
        limit.as_str(),
        "--json",
        "number,labels,createdAt,comments",
    ]
    .iter()
    .map(|word| word.to_string())
    .collect()
}

/// Run the GitHub CLI (or the program of `COOR_GH`) with these arguments and
/// give its stdout. The child gets no stdin, and coor adds nothing to its
/// environment.
pub fn run_program(program: &str, args: &[String], timeout: Duration) -> Result<String, CoorError> {
    let hint = "install the GitHub CLI or use --issues <file>";
    run_with_hint(program, args, timeout, hint)
}

/// [`run_program`] for a different program: `hint` tells the user what to do
/// when the program cannot start.
pub fn run_with_hint(
    program: &str,
    args: &[String],
    timeout: Duration,
    hint: &str,
) -> Result<String, CoorError> {
    let reply = run_reply(program, args, timeout, hint)?;
    match reply.failed {
        Some(err) => Err(err),
        None => Ok(reply.text),
    }
}

/// What a program wrote on stdout, also when it failed: `gh api --include`
/// writes the status and the headers of an HTTP error there (#634).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub text: String,
    pub failed: Option<CoorError>,
}

/// [`run_with_hint`], with the stdout of a program that ended with an error.
/// `Err`: the program did not start or did not end.
pub fn run_reply(
    program: &str,
    args: &[String],
    timeout: Duration,
    hint: &str,
) -> Result<Reply, CoorError> {
    let failed = |text: String| {
        CoorError::Transport(format!(
            "the call of '{}' failed: {text}",
            one_line(program)
        ))
    };
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| failed(format!("cannot start it ({err}); {hint}")))?;
    // Read the two pipes on threads, so that a full pipe cannot stop the child.
    let stdout = child
        .stdout
        .take()
        .map(|pipe| read_apart(move || read_bounded(pipe, "the list from GitHub")));
    let stderr = child
        .stderr
        .take()
        .map(|pipe| read_apart(move || read_bounded(pipe.take(4096), "the error text")));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(failed(format!(
                    "no result in {} seconds",
                    timeout.as_secs()
                )));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(err) => return Err(failed(format!("cannot wait for it ({err})"))),
        }
    };
    // A process that the child started can hold the pipes open after the child
    // ended: the two reads share the rest of the time limit (#623).
    let end = (start + timeout).max(Instant::now() + PIPE_GRACE);
    let joined = |answer: Option<Receiver<Result<String, CoorError>>>| {
        let left = end.saturating_duration_since(Instant::now());
        match answer.map(|answer| answer.recv_timeout(left)) {
            Some(Ok(result)) => result,
            Some(Err(RecvTimeoutError::Timeout)) => Err(failed(format!(
                "its output did not end in {} seconds",
                timeout.as_secs()
            ))),
            _ => Err(CoorError::Io(
                "cannot read the output of the child process".into(),
            )),
        }
    };
    let text = joined(stdout);
    if !status.success() {
        let cause = joined(stderr).unwrap_or_default();
        let first = cause
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("no error text");
        return Ok(Reply {
            text: text.unwrap_or_default(),
            failed: Some(failed(format!("{status}: {first}"))),
        });
    }
    Ok(Reply {
        text: text?,
        failed: None,
    })
}

/// The least time for the read of the pipes after the child ended.
const PIPE_GRACE: Duration = Duration::from_millis(500);

/// Read on a thread; the answer comes on the channel.
fn read_apart(
    read: impl FnOnce() -> Result<String, CoorError> + Send + 'static,
) -> Receiver<Result<String, CoorError>> {
    let (send, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // The receiver is gone after the time limit: then nobody waits.
        let _ = send.send(read());
    });
    answer
}

/// Read the issue list as JSON text.
pub fn read(source: &Source) -> Result<String, CoorError> {
    match source {
        Source::Stdin => read_bounded(std::io::stdin().lock(), "the issue list on stdin"),
        Source::File(path) => {
            let file = std::fs::File::open(path).map_err(|err| {
                CoorError::Io(format!(
                    "cannot open the issue list {}: {err}",
                    path.display()
                ))
            })?;
            read_bounded(file, "the issue list")
        }
        Source::Gh {
            program,
            repo,
            timeout,
        } => run_program(program, &gh_args(repo), *timeout),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #623: the time limit holds also when a process of the child keeps the
    /// pipe open.
    #[cfg(unix)]
    #[test]
    fn a_pipe_that_stays_open_does_not_pass_the_time_limit() {
        let args = ["-c".to_string(), "sleep 8 & echo text".to_string()];
        let start = Instant::now();
        let result = run_program("sh", &args, Duration::from_secs(1));
        assert!(result.is_err(), "{result:?}");
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn the_source_of_each_option() {
        assert_eq!(
            Source::select(Some(Path::new("-")), None, "a/b"),
            Source::Stdin
        );
        assert_eq!(
            Source::select(Some(Path::new("x.json")), None, "a/b"),
            Source::File("x.json".into())
        );
        let gh = Source::select(None, None, "NeoTech/Camcraft");
        assert!(
            matches!(gh, Source::Gh { ref program, ref repo, .. } if program == "gh" && repo == "NeoTech/Camcraft")
        );
        let other = Source::select(None, Some("my-mirror".into()), "a/b");
        assert!(matches!(other, Source::Gh { ref program, .. } if program == "my-mirror"));
        assert!(
            matches!(Source::select(None, Some(" ".into()), "a/b"), Source::Gh { ref program, .. } if program == "gh")
        );
    }

    #[test]
    fn the_gh_call_reads_open_issues_and_has_no_token() {
        let args = gh_args("NeoTech/Camcraft");
        assert_eq!(args[..4], ["issue", "list", "--repo", "NeoTech/Camcraft"]);
        assert!(args.contains(&"open".to_string()) && args.contains(&"1000".to_string()));
        assert!(!args
            .iter()
            .any(|word| word.to_lowercase().contains("token")));
    }

    #[test]
    fn a_missing_file_and_a_missing_program_are_clean_errors() {
        let err = read(&Source::File("/nonexistent/coor/issues.json".into())).unwrap_err();
        assert_eq!(err.exit_code(), 1);
        let gh = Source::Gh {
            program: "coor-test-no-such-program".into(),
            repo: "a/b".into(),
            timeout: Duration::from_secs(5),
        };
        let err = read(&gh).unwrap_err();
        assert!(err.is_transient(), "{err}");
        assert!(err.to_string().contains("--issues"), "{err}");
    }

    #[test]
    fn bad_utf8_is_refused() {
        assert!(read_bounded(&[0xff, 0xfe][..], "the issue list").is_err());
        assert_eq!(read_bounded(&b"[]"[..], "the issue list").unwrap(), "[]");
    }
}
