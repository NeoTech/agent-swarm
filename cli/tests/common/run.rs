//! Helpers that run the coor binary in a test, with a clean environment and a time limit.

use std::time::{Duration, Instant};

use serde_json::Value;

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
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_coor"));
    command
        .args(args)
        .env("COOR_HOME", home)
        .env_remove("COOR_WORKER_URL")
        .env_remove("COOR_CHANNEL")
        .env_remove("COOR_AGENT_ID")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    command
}

/// Wait for a started coor process. It is killed after 20 seconds.
pub fn finish(mut child: std::process::Child) -> Run {
    let start = Instant::now();
    loop {
        match child.try_wait().unwrap() {
            Some(_) => break,
            None if start.elapsed() > Duration::from_secs(20) => {
                let _ = child.kill();
                panic!("coor did not exit in 20 seconds");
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

pub fn coor(home: &std::path::Path, args: &[&str]) -> Run {
    finish(coor_command(home, args).spawn().unwrap())
}

/// Write the credentials file of a settings folder with a file mode.
pub fn write_credentials(home: &std::path::Path, text: &str, mode: u32) {
    write_secret_fixture(&home.join("credentials"), text, mode);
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

/// Wait until `done` is true. Panics after 10 seconds.
pub fn wait_for(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "timeout: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
