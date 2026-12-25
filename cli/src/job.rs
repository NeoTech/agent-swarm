//! `coor job run` (NeoTech/agent-swarm#399): one command with its own short-lived settings folder, made from a job token and removed at the end; the token file rules of `coor agent init --token-file` (#378), the identity and lease routes of docs/protocol.md, and the advisory lock of the monitor cursor.

use std::fs::{File, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::args::{Word, Words};
use crate::credentials::{self, Token};
use crate::error::CoorError;
use crate::settings::{self, Overrides, Settings, CONFIG_FILE};

#[path = "job_broker.rs"]
mod job_broker;

/// The folder of the job locks in `<home>/jobs/`. An agent id cannot start
/// with `.`, so no job folder has this name.
const LOCKS: &str = ".locks";

/// The usage text of `coor job`.
pub const USAGE: &str = "\
Usage: coor job run --token-file <file> [--home <dir>] [--revoke] -- <program> [args...]

Run one command with its own coor identity. An admin issues the job token
first (coor token issue <job id> --role worker --ttl-days 7 --out <file>).

  run                make <home>/jobs/<job id>/ (mode 700) with config.toml
                     and credentials, run <program> with COOR_HOME set to it,
                     release each lease of the job id, and remove the folder
  --token-file <f>   the credentials file of the job token (mode 600); its
                     role must be reader, sender or worker
  --home <dir>       the settings folder of the starter (default: COOR_HOME,
                     then ~/.coor): the broker and channel come from it
  --revoke           end the job token at the end (a token for one job)

The exit code is the exit code of <program> (1 after a signal). Before the
start, an error of coor gives the exit code of coor (2 for a refusal). One
job at a time for each job id. On Unix, SIGTERM, SIGINT or SIGHUP to coor
ends the program, and the end of coor ends each process of the job. A
headless session of coor agent run cannot run coor job.

Also: coor job start|end|list marks a job as stalled (coor job start --help).
";

/// The roles that a job token can have: no role that manages tokens or the
/// leases of other agents.
pub const JOB_ROLES: [&str; 3] = ["reader", "sender", "worker"];

/// The options of `coor job run`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobArgs {
    pub token_file: PathBuf,
    pub home: Option<String>,
    pub revoke: bool,
    pub program: Vec<String>,
}

/// Parse the words after `coor job`. `Ok(None)` asks for the help text.
pub fn parse(words: &[String]) -> Result<Option<JobArgs>, CoorError> {
    let usage = || CoorError::Usage(USAGE.lines().next().unwrap_or_default().into());
    match words.first().map(String::as_str) {
        None | Some("--help" | "-h" | "help") => return Ok(None),
        Some("run") => {}
        Some(_) => return Err(usage()),
    }
    let split = words.iter().position(|w| w == "--").ok_or_else(usage)?;
    let program = words[split + 1..].to_vec();
    if program.is_empty() {
        return Err(usage());
    }
    let (mut token_file, mut home, mut revoke) = (None, None, false);
    let mut options = Words::new(&words[1..split]);
    while let Some(word) = options.next() {
        let Word::Option(name, inline) = word else {
            return Err(usage());
        };
        let slot = match name.as_str() {
            "token-file" => &mut token_file,
            "home" => &mut home,
            "revoke" => {
                crate::args::no_value(&name, &inline)?;
                revoke = true;
                continue;
            }
            "help" => return Ok(None),
            _ => return Err(crate::args::unknown("job", &name)),
        };
        if slot.is_some() {
            return Err(CoorError::Usage(format!("--{name} was given twice")));
        }
        *slot = Some(options.value(&name, inline)?);
    }
    Ok(Some(JobArgs {
        token_file: PathBuf::from(token_file.ok_or_else(usage)?),
        home,
        revoke,
        program,
    }))
}

/// The agent id and the role of a token (the identity route).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub agent: String,
    pub role: String,
}

/// The outside parts of a job, so that a test can give its own.
pub struct Io<'a> {
    /// The identity of a token.
    pub identity: &'a dyn Fn(&Settings, &Token) -> Result<Identity, CoorError>,
    /// Run the command to its end: its exit code, `None` after a signal.
    pub run: &'a dyn Fn(&mut Command) -> Result<Option<i32>, CoorError>,
    /// Release each lease of the job id, and end the token when the bool is true.
    pub release: &'a Release<'a>,
}

/// The release step of [`Io`]: settings, token, job id, revoke, stderr.
pub type Release<'a> = dyn Fn(&Settings, &Token, &str, bool, &mut dyn Write) + 'a;

fn start_error(err: std::io::Error) -> CoorError {
    CoorError::Io(format!("cannot start the command of the job: {err}"))
}

/// Run the command in its own process group, led by the watchdog of the
/// agent loop: a signal to coor ends the group, and the end of coor in any
/// way (also SIGKILL) ends it too. A process that the job left in the
/// background ends with the job.
#[cfg(unix)]
fn run_child(command: &mut Command) -> Result<Option<i32>, CoorError> {
    use crate::agent::signals;
    use std::os::unix::process::CommandExt;
    signals::install();
    let group = signals::Group::start()?;
    let pgid = i32::try_from(group.id())
        .map_err(|_| CoorError::Io("the job process group id is out of range".into()))?;
    let mut child = command.process_group(pgid).spawn().map_err(start_error)?;
    loop {
        let status = child
            .try_wait()
            .map_err(|err| CoorError::Io(format!("cannot wait for the job: {err}")))?;
        if let Some(status) = status {
            group.end_rest();
            return Ok(status.code());
        }
        if signals::requested() {
            group.end(&mut child, std::time::Duration::from_secs(10));
            return Ok(None);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[cfg(not(unix))]
fn run_child(command: &mut Command) -> Result<Option<i32>, CoorError> {
    command
        .status()
        .map(|status| status.code())
        .map_err(start_error)
}

/// Run `coor job` with the broker and real processes.
pub fn run(words: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<u8, CoorError> {
    // Issue #420: `start`, `end` and `list` register a job for the stall rule; they run no command.
    if words
        .first()
        .is_some_and(|word| crate::job_stall::is_verb(word))
    {
        let text = crate::job_stall::run(words, env)?;
        write!(crate::shown::stdout(), "{text}")
            .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))?;
        return Ok(0);
    }
    let io = Io {
        identity: &job_broker::identity,
        run: &run_child,
        release: &job_broker::release,
    };
    run_with(
        words,
        env,
        &io,
        &mut crate::shown::stdout(),
        &mut crate::shown::stderr(),
    )
}

/// The folder of a job and its lock. A drop removes the folder, also after
/// an error, so that no copy of the token stays.
struct JobFolder {
    path: PathBuf,
    _lock: crate::cursor::Lock,
}

impl JobFolder {
    /// Take the lock of the job id, remove a folder that an ended job left,
    /// and make the folder again (mode 700).
    fn make(jobs: &Path, agent: &str, diag: &mut dyn Write) -> Result<JobFolder, CoorError> {
        crate::cursor::create_private_dir(&jobs.join(LOCKS))?;
        let lock_path = jobs.join(LOCKS).join(format!("{agent}.lock"));
        let file = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|err| io_error("open", &lock_path, &err))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(CoorError::Config(format!(
                    "a different coor job run uses the job id {agent} now: one job at a time for each job token"
                )))
            }
            Err(TryLockError::Error(err)) => return Err(io_error("lock", &lock_path, &err)),
        }
        let lock = crate::cursor::Lock { file };
        let path = jobs.join(agent);
        if std::fs::symlink_metadata(&path).is_ok() {
            remove(&path)?;
            let _ = writeln!(
                diag,
                "coor job: removed {}, the folder of a job that ended without its cleanup",
                path.display()
            );
        }
        crate::cursor::create_private_dir(&path)?;
        Ok(JobFolder { path, _lock: lock })
    }

    /// Remove the folder now and report a failure.
    fn finish(self, diag: &mut dyn Write) {
        if let Err(err) = remove(&self.path) {
            let _ = writeln!(
                diag,
                "coor job: {err}; remove the folder by hand, it holds the job token"
            );
        }
    }
}

impl Drop for JobFolder {
    fn drop(&mut self) {
        let _ = remove(&self.path);
    }
}

fn io_error(what: &str, path: &Path, err: &std::io::Error) -> CoorError {
    CoorError::Io(format!("cannot {what} {}: {err}", path.display()))
}

fn remove(path: &Path) -> Result<(), CoorError> {
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(io_error("remove", path, &err)),
    }
}

/// The worker URL of the starter, as `settings::load` chose it.
fn worker_url(home: &Path, env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    env(settings::ENV_WORKER_URL)
        .filter(|w| !w.is_empty())
        .map(Ok)
        .unwrap_or_else(|| {
            settings::read_config(&home.join(CONFIG_FILE))?
                .worker_url
                .ok_or_else(|| {
                    CoorError::Config("no worker_url in the coor settings of the starter".into())
                })
        })
}

/// [`run`] with its outside parts given.
pub fn run_with(
    words: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    io: &Io,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    let Some(args) = parse(words)? else {
        out.write_all(USAGE.as_bytes())
            .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))?;
        return Ok(0);
    };
    let overrides = Overrides {
        home: args.home.clone(),
        ..Overrides::default()
    };
    let starter = settings::load(&overrides, env)?;
    let worker = worker_url(&starter.home, env)?;
    let token = crate::agent::token_file::read(&args.token_file, &starter)?;
    let Identity { agent, role } = (io.identity)(&starter, &token)?;
    if starter.agent_id.as_deref() == Some(agent.as_str()) {
        return Err(CoorError::Config(format!(
            "the job token is a token of {agent}, the agent of {}: give the job a token of its own job id",
            starter.home.display()
        )));
    }
    if !JOB_ROLES.contains(&role.as_str()) {
        return Err(CoorError::Config(format!(
            "the job token of {agent} has the role {role}: a job token has the role {}",
            JOB_ROLES.join(", ")
        )));
    }
    let folder = JobFolder::make(&starter.home.join("jobs"), &agent, diag)?;
    let quote = |text: &str| serde_json::json!(text).to_string();
    crate::install::secret_file::write_new_private(
        &folder.path.join(CONFIG_FILE),
        &format!(
            "worker_url = {}\nchannel = {}\nagent_id = {}\n",
            quote(&worker),
            quote(starter.channel.as_str()),
            quote(&agent)
        ),
    )?;
    credentials::store_channel(&folder.path, &starter.channel, &starter.endpoint, &token)?;
    let mut command = Command::new(&args.program[0]);
    command
        .args(&args.program[1..])
        .env(settings::ENV_HOME, &folder.path);
    for key in [
        settings::ENV_WORKER_URL,
        settings::ENV_CHANNEL,
        settings::ENV_AGENT_ID,
        crate::session_guard::ENV_SESSION_HOME,
    ] {
        command.env_remove(key);
    }
    let ended = (io.run)(&mut command);
    let job = Settings {
        home: folder.path.clone(),
        agent_id: Some(agent.clone()),
        groups: Vec::new(),
        ..starter
    };
    (io.release)(&job, &token, &agent, args.revoke, diag);
    folder.finish(diag);
    match ended? {
        Some(code) => Ok(u8::try_from(code).unwrap_or(1)),
        None => {
            let _ = writeln!(diag, "coor job: the command of {agent} ended by a signal");
            Ok(1)
        }
    }
}

#[cfg(test)]
#[path = "job_tests.rs"]
mod tests;
