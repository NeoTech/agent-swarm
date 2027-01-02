//! Helpers that run the coor binary in a test, with a clean environment and a time limit.

use std::net::{SocketAddr, TcpListener};
use std::time::{Duration, Instant};

use serde_json::Value;

/// An address on 127.0.0.1 with no listener.
pub fn free_addr() -> SocketAddr {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
}

/// The result of one run of the coor binary.
pub struct Run {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Run {
    pub fn seqs(&self) -> Vec<u64> {
        seqs_of(&self.stdout)
    }
}

/// The `seq` of each stdout line. Each line must be one JSON object.
pub fn seqs_of(stdout: &str) -> Vec<u64> {
    stdout
        .lines()
        .map(|line| {
            serde_json::from_str::<Value>(line).expect("one JSON object for each line")["seq"]
                .as_u64()
                .unwrap()
        })
        .collect()
}

/// A coor command with a clean environment: only COOR_HOME is set.
pub fn coor_command(home: &std::path::Path, args: &[&str]) -> std::process::Command {
    coor_command_at(env!("CARGO_BIN_EXE_coor").as_ref(), home, args)
}

/// [`coor_command`] with a copy of the coor binary.
pub fn coor_command_at(
    exe: &std::path::Path,
    home: &std::path::Path,
    args: &[&str],
) -> std::process::Command {
    let mut command = std::process::Command::new(exe);
    command
        .args(args)
        .env("COOR_HOME", home)
        // Not the cache of the user who runs the tests (#634).
        .env("COOR_CACHE_DIR", home.join("cache"))
        .env_remove("COOR_WORKER_URL")
        .env_remove("COOR_CHANNEL")
        .env_remove("COOR_AGENT_ID")
        // The markers of the tool that runs the tests: preflight reads them.
        .env_remove("CLAUDECODE")
        .env_remove("CODEX_SANDBOX")
        .env_remove("CODEX_THREAD_ID")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    super::tied::tie(&mut command);
    command
}

/// Wait for a started coor process. It is killed after 90 seconds: this only ends a hang (ten rounds of `agent run` take over 20 seconds on a busy macOS runner).
pub fn finish(child: impl Into<super::tied::Started>) -> Run {
    let mut child = child.into();
    let start = Instant::now();
    loop {
        match child.try_wait().unwrap() {
            Some(_) => break,
            None if start.elapsed() > Duration::from_secs(90) => {
                let _ = child.kill();
                panic!("coor did not exit in 90 seconds");
            }
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    let out = child.wait_with_output().unwrap();
    Run {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

/// Write `text` to the stdin of a started child and close it. A child that
/// refuses its input can exit before it reads stdin. The write then gets
/// `BrokenPipe` (#471). That is not an error of the test: the test checks the
/// exit code and the output of the child. Each other error panics.
pub fn feed_stdin(child: &mut std::process::Child, text: &[u8]) {
    use std::io::Write;
    let Some(mut stdin) = child.stdin.take() else {
        panic!("the child has no piped stdin");
    };
    match stdin.write_all(text) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => {}
        Err(error) => panic!("write to the stdin of the child: {error}"),
    }
}

pub fn coor(home: &std::path::Path, args: &[&str]) -> Run {
    finish(coor_command(home, args).spawn().unwrap())
}

/// Write the credentials file of a settings folder with a file mode.
pub fn write_credentials(home: &std::path::Path, text: &str, mode: u32) {
    write_secret_fixture(&home.join("credentials"), text, mode);
}

/// Name `url` as the broker of the token and the admin secret of the folder
/// (#649). A test that sends `--worker-url` to another mock needs it.
#[allow(dead_code)]
pub fn credentials_for(home: &std::path::Path, url: &str) {
    let text = std::fs::read_to_string(home.join("credentials")).unwrap();
    let own = text.split("[brokers]").next().unwrap().trim_end();
    let text = format!("{own}\n[brokers]\ntoken = \"{url}\"\nadmin_secret = \"{url}\"\n");
    std::fs::write(home.join("credentials"), text).unwrap();
}

pub fn write_secret_fixture(path: &std::path::Path, text: &str, _mode: u32) {
    #[cfg(windows)]
    if !path.exists() {
        ::coor::install::secret_file::write_new_private(path, text).unwrap();
        return;
    }
    std::fs::write(path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(_mode)).unwrap();
    }
}

/// An advisory lock that the test holds on a file, as a different command
/// holds it. A process that another test thread starts holds a copy of each
/// open descriptor until its exec, and a plain close leaves the lock with
/// that copy (#171, #193, #223). `release` unlocks explicitly, so the lock
/// ends at a known point. The product `cursor::Lock` does the same.
pub struct HeldLock {
    file: std::fs::File,
}

/// Take the lock of `path` (the file is made if it is missing). Panics if a
/// different holder has the lock.
pub fn hold_lock(path: &std::path::Path) -> HeldLock {
    let file = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .unwrap();
    file.try_lock().unwrap();
    HeldLock { file }
}

impl HeldLock {
    /// End the lock now, also while a copy of the descriptor is open.
    pub fn release(self) {
        self.file.unlock().unwrap();
    }

    /// A second descriptor of the same open file, as a process that another
    /// thread starts gets one. Only for the test of `release`.
    pub fn copy(&self) -> std::fs::File {
        self.file.try_clone().unwrap()
    }
}

impl Drop for HeldLock {
    fn drop(&mut self) {
        // A failed test must not leave the lock to a copy either.
        let _ = self.file.unlock();
    }
}

/// Wait until `done` is true. Panics after 10 seconds.
pub fn wait_for(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "timeout: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
