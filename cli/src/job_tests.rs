// Unit tests: AGENTS.md permits unwrap, expect and panic in tests.
use std::cell::RefCell;
use std::ffi::OsStr;

use super::*;

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_string).collect()
}

#[test]
fn the_options_and_the_command_are_parsed() {
    let parsed = parse(&words("run --token-file /t/job.cred --home /h -- sh -c x"))
        .unwrap()
        .unwrap();
    assert_eq!(parsed.token_file, PathBuf::from("/t/job.cred"));
    assert_eq!(parsed.home.as_deref(), Some("/h"));
    assert_eq!(parsed.program, words("sh -c x"));
    // Words after `--` belong to the command, also an option of coor.
    let parsed = parse(&words("run --token-file=f -- prog --home x"))
        .unwrap()
        .unwrap();
    assert_eq!(parsed.home, None);
    assert_eq!(parsed.program, words("prog --home x"));
    for help in ["", "--help", "-h", "help", "run --help -- x"] {
        assert_eq!(parse(&words(help)).unwrap(), None, "{help:?}");
    }
    for bad in [
        "start --token-file f -- x",
        "run --token-file f",
        "run --token-file f --",
        "run -- x",
        "run --token-file f --other y -- x",
        "run --token-file f --token-file g -- x",
        "run --token-file f plain -- x",
    ] {
        let err = parse(&words(bad)).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{bad}: {err}");
    }
}

/// A starter folder (agent `me`) and a job token file in a new temp folder.
struct Setup {
    dir: PathBuf,
    home: PathBuf,
    token_file: PathBuf,
}

impl Setup {
    fn new() -> Setup {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "coor-job-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let home = dir.join("starter");
        crate::cursor::create_private_dir(&home).unwrap();
        std::fs::write(
            home.join(CONFIG_FILE),
            "worker_url = \"http://127.0.0.1:9\"\nchannel = \"o/r\"\nagent_id = \"me\"\n",
        )
        .unwrap();
        let token_file = dir.join("job.cred");
        crate::install::secret_file::write_new_private(&token_file, "token = \"coor1.jobtoken\"\n")
            .unwrap();
        Setup {
            dir,
            home,
            token_file,
        }
    }

    fn args(&self) -> Vec<String> {
        vec![
            "run".into(),
            "--token-file".into(),
            self.token_file.display().to_string(),
            "--home".into(),
            self.home.display().to_string(),
            "--".into(),
            "the-command".into(),
            "a1".into(),
        ]
    }

    fn folder(&self) -> PathBuf {
        self.home.join("jobs/job-1")
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn no_env(_: &str) -> Option<String> {
    None
}

fn job_identity(_: &Settings, _: &Token) -> Result<String, CoorError> {
    Ok("job-1".into())
}

/// One run with a fake identity, process and release. Answers the result,
/// the stderr text and the releases.
fn run_fake(
    setup: &Setup,
    identity: &dyn Fn(&Settings, &Token) -> Result<String, CoorError>,
    process: &dyn Fn(&mut Command) -> Result<Option<i32>, CoorError>,
) -> (Result<u8, CoorError>, String, Vec<String>) {
    let released = RefCell::new(Vec::new());
    let release = |s: &Settings, _: &Token, agent: &str, _: &mut dyn Write| {
        assert_eq!(s.agent_id.as_deref(), Some(agent));
        released.borrow_mut().push(agent.to_string());
    };
    let io = Io {
        identity,
        run: process,
        release: &release,
    };
    let (mut out, mut diag) = (Vec::new(), Vec::new());
    let result = run_with(&setup.args(), &no_env, &io, &mut out, &mut diag);
    let diag = String::from_utf8(diag).unwrap();
    (result, diag, released.into_inner())
}

#[test]
fn a_job_runs_with_its_own_folder_and_the_folder_is_removed_at_the_end() {
    let setup = Setup::new();
    let folder = setup.folder();
    let seen = RefCell::new(false);
    let process = |command: &mut Command| {
        assert_eq!(command.get_program(), OsStr::new("the-command"));
        assert_eq!(command.get_args().collect::<Vec<_>>(), [OsStr::new("a1")]);
        let envs: Vec<_> = command.get_envs().collect();
        assert!(envs.contains(&(OsStr::new("COOR_HOME"), Some(folder.as_os_str()))));
        // The settings of the shell do not reach the job.
        assert!(envs.contains(&(OsStr::new("COOR_AGENT_ID"), None)));
        let config = std::fs::read_to_string(folder.join(CONFIG_FILE)).unwrap();
        assert!(config.contains("agent_id = \"job-1\""), "{config}");
        assert!(config.contains("channel = \"o/r\""), "{config}");
        assert!(
            config.contains("worker_url = \"http://127.0.0.1:9\""),
            "{config}"
        );
        let creds = std::fs::read_to_string(folder.join("credentials")).unwrap();
        assert!(creds.contains("coor1.jobtoken"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&folder), 0o700);
            assert_eq!(mode(&folder.join("credentials")), 0o600);
        }
        *seen.borrow_mut() = true;
        Ok(Some(3))
    };
    let (result, diag, released) = run_fake(&setup, &job_identity, &process);
    assert_eq!(result.unwrap(), 3, "{diag}");
    assert!(*seen.borrow());
    assert_eq!(released, ["job-1"]);
    assert!(!folder.exists(), "the job folder stays");
    assert!(!diag.contains("coor1.jobtoken"));
}

#[test]
fn the_token_of_the_starter_is_refused() {
    let setup = Setup::new();
    let me = |_: &Settings, _: &Token| Ok("me".to_string());
    let process = |_: &mut Command| -> Result<Option<i32>, CoorError> { panic!("ran") };
    let (result, _, released) = run_fake(&setup, &me, &process);
    let err = result.unwrap_err().to_string();
    assert!(err.contains("a token of its own job id"), "{err}");
    assert!(released.is_empty());
    assert!(!setup.home.join("jobs").exists());
}

#[test]
fn a_second_job_with_the_same_job_id_is_refused() {
    let setup = Setup::new();
    let jobs = setup.home.join("jobs");
    crate::cursor::create_private_dir(&jobs).unwrap();
    let held = File::create(jobs.join("job-1.lock")).unwrap();
    held.try_lock().unwrap();
    let process = |_: &mut Command| -> Result<Option<i32>, CoorError> { panic!("ran") };
    let (result, _, _) = run_fake(&setup, &job_identity, &process);
    let err = result.unwrap_err();
    assert!(err.to_string().contains("one job at a time"), "{err}");
    assert_eq!(err.exit_code(), 2);
    held.unlock().unwrap();
}

#[test]
fn a_folder_that_an_ended_job_left_is_removed_first() {
    let setup = Setup::new();
    let folder = setup.folder();
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("old"), "x").unwrap();
    let process = |_: &mut Command| {
        assert!(!folder.join("old").exists());
        Ok(Some(0))
    };
    let (result, diag, _) = run_fake(&setup, &job_identity, &process);
    assert_eq!(result.unwrap(), 0);
    assert!(diag.contains("ended without its cleanup"), "{diag}");
    assert!(!folder.exists());
}

#[test]
fn a_command_that_cannot_start_or_ends_by_a_signal_still_removes_the_folder() {
    let setup = Setup::new();
    let fail = |_: &mut Command| {
        Err(CoorError::Io(
            "cannot start the command of the job: x".into(),
        ))
    };
    let (result, _, released) = run_fake(&setup, &job_identity, &fail);
    assert!(result.is_err());
    assert_eq!(released, ["job-1"]);
    assert!(!setup.folder().exists());
    let signal = |_: &mut Command| Ok(None);
    let (result, diag, _) = run_fake(&setup, &job_identity, &signal);
    assert_eq!(result.unwrap(), 1);
    assert!(diag.contains("ended by a signal"), "{diag}");
    assert!(!setup.folder().exists());
}

#[test]
fn a_refused_identity_writes_nothing() {
    let setup = Setup::new();
    let refused = |_: &Settings, _: &Token| -> Result<String, CoorError> {
        Err(CoorError::Config("the broker refused the job token".into()))
    };
    let process = |_: &mut Command| -> Result<Option<i32>, CoorError> { panic!("ran") };
    let (result, _, _) = run_fake(&setup, &refused, &process);
    assert!(result.is_err());
    assert!(!setup.home.join("jobs").exists());
}
