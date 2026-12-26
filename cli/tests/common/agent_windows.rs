//! The fixture of the `coor agent` tests on Windows (NeoTech/agent-swarm#676): a home folder with a local bare git repository, and one fake program, built with `rustc`, that is the tool `claude` or a new build of coor by its file name.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use coor::agent::env_file::AgentEnv;

use super::{run, unique, Broker};

/// The fake program. Its files are in the folder `fake` next to it, because a
/// task of the Task Scheduler gets no variable of the test. A pid file appears
/// complete or not at all.
const FAKE: &str = r#"
use std::{env, fs, io::Read, process, thread::sleep, time::Duration};
fn main() {
    let exe = env::current_exe().unwrap();
    let dir = exe.parent().unwrap().join("fake");
    let put = |name: &str, text: String| {
        let temp = dir.join(format!("{name}.{}.tmp", process::id()));
        fs::write(&temp, text).unwrap();
        fs::rename(&temp, dir.join(name)).unwrap();
    };
    let args: Vec<String> = env::args().skip(1).collect();
    if exe.file_stem().unwrap() == "coor" {
        match args.first().map(String::as_str) {
            Some("--version") => println!("coor 99.0.0 (protocol 1)"),
            Some("agent") => put("restarted", args.join(" ")),
            _ => {}
        }
        return;
    }
    if args.first().map(String::as_str) == Some("sleeper") {
        sleep(Duration::from_secs(300));
        return;
    }
    let mut stdin = Vec::new();
    std::io::stdin().read_to_end(&mut stdin).unwrap();
    let cwd = env::current_dir().unwrap();
    let home = env::var("COOR_HOME").unwrap_or_default();
    put(
        &format!("call.{}", process::id()),
        format!("cwd={}\nhome={home}\nstdin={}\n{}", cwd.display(), stdin.len(), args.join("\n")),
    );
    if dir.join("hang").exists() {
        let child = process::Command::new(&exe).arg("sleeper").spawn().unwrap();
        put("grandchild", child.id().to_string());
        put("child", process::id().to_string());
        sleep(Duration::from_secs(300));
    }
    println!("work\nRESULT: DONE fake claude");
}
"#;

/// The fake program, built one time for each test process.
fn fake_program() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("fake-{}", unique()));
        std::fs::create_dir_all(&dir).unwrap();
        let (source, exe) = (dir.join("fake.rs"), dir.join("fake.exe"));
        std::fs::write(&source, FAKE).unwrap();
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let built = Command::new(rustc)
            .args(["--edition", "2021", "-o"])
            .args([&exe, &source])
            .status()
            .unwrap();
        assert!(built.success(), "the fake program does not build");
        exe
    })
}

pub struct Agent {
    pub broker: Broker,
    pub tmp: PathBuf,
    pub home: PathBuf,
    /// The settings of the user (coor join).
    pub source: PathBuf,
    /// coor.exe and claude.exe.
    pub bin: PathBuf,
    pub fake: PathBuf,
    pub git_base: String,
    pub name: String,
}

impl Agent {
    /// The folders and the programs, with no agent.
    pub fn bare() -> Agent {
        let broker = Broker::start();
        let tmp = std::env::temp_dir().join(format!("coor-agent-{}", unique()));
        let (home, bin) = (tmp.join("home"), tmp.join("bin"));
        let fake = bin.join("fake");
        for dir in [&home.join(".claude"), &fake] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let repo = tmp.join("git").join("NeoTech").join("Camcraft.git");
        std::fs::create_dir_all(&repo).unwrap();
        let made = Command::new("git")
            .args(["init", "--quiet", "--bare"])
            .arg(&repo)
            .status()
            .unwrap();
        assert!(made.success());
        std::fs::copy(env!("CARGO_BIN_EXE_coor"), bin.join("coor.exe")).unwrap();
        std::fs::copy(fake_program(), bin.join("claude.exe")).unwrap();
        let base = tmp.join("git").display().to_string().replace('\\', "/");
        let source = broker.home("me");
        // The name is also the name of a task of this user, so it is new.
        let name = format!("t{}", unique().replace('-', ""));
        Agent {
            broker,
            home,
            source,
            bin,
            fake,
            git_base: format!("file:///{base}"),
            name: name.chars().take(40).collect(),
            tmp,
        }
    }

    /// An agent of `coor agent init`, with short sleeps and no preflight.
    pub fn new() -> Agent {
        let agent = Agent::bare();
        let made = agent.make("init", &[]);
        assert_eq!(made.code, Some(0), "{}\n{}", made.stdout, made.stderr);
        agent.set_env(&[
            ("PREFLIGHT", "off"),
            ("SLEEP_S", "1"),
            ("IDLE_SLEEP_S", "1"),
        ]);
        agent
    }

    /// `coor agent <verb> <name> <args>`: `init` or `new` of a claude agent.
    pub fn make(&self, verb: &str, args: &[&str]) -> run::Run {
        let mut command = self.command(&[verb, &self.name]);
        command
            .args(args)
            .args(["--tool", "claude", "--token-stdin"])
            .args(["--git-base", &self.git_base])
            .stdin(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let token = format!("{}\n", self.broker.token());
        run::feed_stdin(&mut child, token.as_bytes());
        run::finish(child)
    }

    /// `coor agent <args>` with the program in `bin`, which a test can replace.
    pub fn command(&self, args: &[&str]) -> Command {
        let base = run::coor_command(&self.source, &["agent"]);
        let mut command = Command::new(self.bin.join("coor.exe"));
        command.args(base.get_args()).args(args);
        for (key, value) in base.get_envs() {
            match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            };
        }
        let path = std::env::var("PATH").unwrap();
        command
            .env("HOME", &self.home)
            .env("PATH", format!("{};{path}", self.bin.display()))
            .env("COOR_GH", self.bin.join("no-gh.exe"))
            .env_remove("CLAUDE_CONFIG_DIR")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    pub fn run(&self, args: &[&str]) -> run::Run {
        run::finish(self.command(args).spawn().unwrap())
    }

    /// The loop, with no pipe that a full buffer can block.
    pub fn loop_command(&self) -> Command {
        let mut command = self.command(&["run", &self.name]);
        command.stdout(Stdio::null()).stderr(Stdio::null());
        command
    }

    pub fn root(&self) -> PathBuf {
        self.home.join("agents").join(&self.name)
    }

    pub fn set_env(&self, set: &[(&str, &str)]) {
        let path = self.root().join("agent.env");
        let mut env = AgentEnv::read(&path).unwrap().unwrap();
        for (key, value) in set {
            env.set(key, value);
        }
        std::fs::write(&path, env.render().unwrap()).unwrap();
    }

    /// Each session from now on starts a child process and does not end.
    pub fn hang(&self) {
        std::fs::write(self.fake.join("hang"), "").unwrap();
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(self.root().join("loop.log")).unwrap_or_default()
    }

    /// Wait up to `seconds`; a failure shows the logs of the loop.
    pub fn wait(&self, what: &str, seconds: u64, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(seconds);
        while !done() {
            let service = std::fs::read_to_string(self.root().join("service.log"));
            assert!(
                Instant::now() < end,
                "timeout: {what}\n{}\nservice.log:\n{}",
                self.log(),
                service.unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The pids of a session that hangs: the tool and the process that it
    /// started.
    pub fn session_pids(&self) -> [String; 2] {
        let read = |name: &str| std::fs::read_to_string(self.fake.join(name)).unwrap_or_default();
        self.wait("the session", 60, || !read("child").is_empty());
        let pids = [read("child"), read("grandchild")];
        assert!(pids.iter().all(|pid| alive(pid)), "{pids:?}");
        pids
    }

    /// The record of each call of the fake tool.
    pub fn calls(&self) -> Vec<String> {
        std::fs::read_dir(&self.fake)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.file_stem().is_some_and(|name| name == "call"))
            .map(|path| std::fs::read_to_string(path).unwrap())
            .collect()
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.tmp);
        let _ = std::fs::remove_dir_all(&self.source);
    }
}

/// True while a process with this id runs.
pub fn alive(pid: &str) -> bool {
    let out = Command::new("tasklist")
        .args(["/NH", "/FO", "CSV", "/FI", &format!("PID eq {pid}")])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
}
