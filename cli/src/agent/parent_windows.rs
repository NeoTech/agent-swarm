//! The parent process of `coor agent run` on Windows (NeoTech/agent-swarm#676). Windows has no `exec`, so this small process starts the loop as its child, and starts it again when the loop found a new build of coor. It also gives the loop of a Task Scheduler entry its log file and its PATH, which a task cannot set (public documentation of the Task Scheduler schema).

use std::fs::File;
use std::path::Path;
use std::process::{Command, ExitStatus};

use crate::error::CoorError;

use super::run_args::{RunArgs, INNER};
use super::signals::{self, Group};

/// The exit code of a loop that found a new build. An older parent runs a
/// newer loop after an update, so this number must not change.
pub const EXIT_NEW_BUILD: u8 = 75;

/// A service log above this size starts empty at the next start of the
/// parent. The loop keeps its own log in `loop.log`.
const MAX_LOG_BYTES: u64 = 1024 * 1024;

/// `CREATE_NO_WINDOW` of the public process creation flags.
const NO_WINDOW: u32 = 0x0800_0000;

fn open_log(path: &Path) -> Result<File, CoorError> {
    let failed =
        |err: std::io::Error| CoorError::Io(format!("cannot open {}: {err}", path.display()));
    if std::fs::metadata(path).is_ok_and(|meta| meta.len() > MAX_LOG_BYTES) {
        File::create(path).map_err(failed)?;
    }
    File::options()
        .create(true)
        .append(true)
        .open(path)
        .map_err(failed)
}

/// The PATH of the loop: the folders of the service entry, then the PATH that
/// Windows gives the user.
fn loop_path(first: &str, env: &dyn Fn(&str) -> Option<String>) -> String {
    match env("PATH").filter(|path| !path.is_empty()) {
        Some(path) => format!("{first};{path}"),
        None => first.to_string(),
    }
}

/// Run the loop as a child until it ends for a different reason than a new
/// build. The answer is its exit code.
pub fn run(args: &RunArgs, env: &dyn Fn(&str) -> Option<String>) -> Result<u8, CoorError> {
    // The loop gets the same Ctrl-C and ends its session. This process waits.
    signals::install();
    let exe = std::env::current_exe()
        .map_err(|err| CoorError::Io(format!("cannot find the coor program: {err}")))?;
    if args.service_log.is_some() {
        signals::leave_console();
    }
    loop {
        let mut command = Command::new(&exe);
        command
            .args(std::env::args_os().skip(1))
            .arg(format!("--{INNER}"));
        if let Some(first) = &args.service_path {
            command.env("PATH", loop_path(first, env));
        }
        let mut flags = 0;
        if let Some(path) = &args.service_log {
            let log = open_log(Path::new(path))?;
            let copy = log
                .try_clone()
                .map_err(|err| CoorError::Io(format!("cannot open {path}: {err}")))?;
            command
                .stdin(std::process::Stdio::null())
                .stdout(log)
                .stderr(copy);
            flags = NO_WINDOW;
        }
        let status = one_run(&mut command, flags)?;
        let code = status.code().and_then(|code| u8::try_from(code).ok());
        if code != Some(EXIT_NEW_BUILD) {
            return Ok(code.unwrap_or(crate::error::EXIT_FAILURE));
        }
    }
}

/// One loop in its own job: it ends when this process ends in any way.
fn one_run(command: &mut Command, flags: u32) -> Result<ExitStatus, CoorError> {
    let group = Group::start()?;
    let mut child = group
        .spawn_with(command, flags)
        .map_err(|err| CoorError::Io(format!("cannot start the loop: {err}")))?;
    let status = child
        .wait()
        .map_err(|err| CoorError::Io(format!("cannot wait for the loop: {err}")))?;
    group.end_rest();
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_of_the_entry_come_before_the_path_of_the_user() {
        let env = |key: &str| (key == "PATH").then(|| r"C:\Git\cmd".to_string());
        assert_eq!(loop_path(r"C:\t", &env), r"C:\t;C:\Git\cmd");
        assert_eq!(loop_path(r"C:\t", &|_| None), r"C:\t");
    }

    #[test]
    fn a_large_service_log_starts_empty_and_a_small_one_grows() {
        let path = std::env::temp_dir().join(format!("coor-service-log-{}", std::process::id()));
        std::fs::write(&path, "old\n").unwrap();
        drop(open_log(&path).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"old\n");
        let large = usize::try_from(MAX_LOG_BYTES).unwrap() + 1;
        std::fs::write(&path, vec![b'x'; large]).unwrap();
        drop(open_log(&path).unwrap());
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        std::fs::remove_file(&path).unwrap();
    }
}
