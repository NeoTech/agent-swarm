// Unit tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used)]
use std::os::unix::fs::{symlink, PermissionsExt};

use super::*;
use crate::release::TempDir;

/// A home folder with a cargo home, and the agent folder `bot` with a clone.
struct Host {
    _tmp: TempDir,
    home: PathBuf,
    root: PathBuf,
    clone: PathBuf,
}

impl Host {
    fn new() -> Host {
        let tmp = TempDir::new().unwrap();
        let home = std::fs::canonicalize(&tmp.path).unwrap();
        let root = home.join("agents/bot");
        let clone = root.join("repo");
        for dir in [
            home.join(".cargo/bin"),
            home.join(".codex"),
            clone.join(".git"),
            root.join("coor"),
            root.join("runs"),
            root.join("inbox.d"),
        ] {
            std::fs::create_dir_all(dir).unwrap();
        }
        Host {
            _tmp: tmp,
            home,
            root,
            clone,
        }
    }

    fn env(&self) -> impl Fn(&str) -> Option<String> {
        let home = self.home.display().to_string();
        move |key: &str| (key == "HOME").then(|| home.clone())
    }

    fn folders(&self) -> Vec<PathBuf> {
        writable(&self.clone, &self.root, &self.env()).unwrap()
    }

    fn check(&self, change: impl Fn(&mut Outside)) -> Result<(), String> {
        let mut outside = Outside {
            login: self.home.join(".codex"),
            tool_env: None,
            paths: Vec::new(),
            program: None,
        };
        change(&mut outside);
        check(&self.clone, &self.root, &outside, &self.env()).map_err(|err| err.to_string())
    }
}

#[test]
fn a_session_writes_only_the_folders_that_it_needs() {
    let host = Host::new();
    let folders = host.folders();
    let coor = host.root.join("coor");
    for needed in [
        host.home.join(".cargo/registry/cache"),
        host.home.join(".cargo/git/db"),
        host.clone.join(".git/index.lock"),
        coor.join("outbox/1.json"),
        coor.join("state/digest-mine.json"),
    ] {
        assert!(folders.iter().any(|d| needed.starts_with(d)), "{needed:?}");
    }
    for kept in [
        host.root.join("agent.env"),
        host.root.join("tool.env"),
        host.root.join("focus.md"),
        host.root.join("STOP"),
        host.root.join("holds.json"),
        host.root.join("runs/preflight.out"),
        host.root.join("inbox.d/new.jsonl"),
        coor.join("config.toml"),
        coor.join("credentials"),
        host.home.join(".cargo/bin/git"),
        host.home.join(".cargo/config.toml"),
        host.home.join(".cargo/env"),
    ] {
        assert!(!folders.iter().any(|d| kept.starts_with(d)), "{kept:?}");
    }
}

#[test]
fn prepare_makes_the_folders_and_moves_the_state_files_once() {
    let host = Host::new();
    let coor = host.root.join("coor");
    std::fs::write(coor.join("digest-mine.json"), "old").unwrap();
    std::fs::write(coor.join("watch-o.r-bot.txt"), "/log\n").unwrap();
    std::fs::write(coor.join("config.toml"), "").unwrap();
    assert_eq!(state_file(&coor, "x"), coor.join("x"));
    prepare(&host.root, &host.env()).unwrap();
    let state = coor.join("state");
    assert_eq!(state_file(&coor, "x"), state.join("x"));
    for dir in [&state, &coor.join("outbox")] {
        let mode = std::fs::metadata(dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
    assert_eq!(read(state.join("digest-mine.json")), "old");
    assert_eq!(read(state.join("watch-o.r-bot.txt")), "/log\n");
    assert!(coor.join("config.toml").is_file() && !coor.join("digest-mine.json").exists());
    assert!(host.home.join(".cargo/registry").is_dir() && host.home.join(".cargo/git").is_dir());

    // An older coor wrote its file again: the file in `state/` stays.
    std::fs::write(coor.join("digest-mine.json"), "older").unwrap();
    prepare(&host.root, &host.env()).unwrap();
    assert_eq!(read(state.join("digest-mine.json")), "old");
}

#[test]
fn a_link_in_place_of_a_session_folder_is_refused() {
    for name in ["repo/.git", "coor/outbox", "coor/state"] {
        let host = Host::new();
        prepare(&host.root, &host.env()).unwrap();
        let folder = host.root.join(name);
        std::fs::remove_dir(&folder).unwrap();
        symlink(&host.home, &folder).unwrap();
        let err = writable(&host.clone, &host.root, &host.env()).unwrap_err();
        assert!(err.to_string().contains("is a link"), "{name}: {err}");
    }
}

#[test]
fn the_files_and_programs_of_the_loop_are_outside_the_session_folders() {
    let host = Host::new();
    assert_eq!(host.check(|_| {}), Ok(()));
    let system = |o: &mut Outside| o.paths = vec!["/usr/bin:/bin".into()];
    assert_eq!(host.check(system), Ok(()));
    // An entry that cannot be resolved finds no program.
    let odd = |o: &mut Outside| o.paths = vec!["/usr/bin:/dev/null/bin:/no/../x".into()];
    assert_eq!(host.check(odd), Ok(()));

    let inside = host.clone.join("x");
    let why = host.check(|o| o.login = inside.clone()).unwrap_err();
    assert!(why.contains("the login folder"), "{why}");
    let why = host
        .check(|o| o.tool_env = Some(inside.clone()))
        .unwrap_err();
    assert!(why.contains("TOOL_ENV_FILE"), "{why}");
    let why = host
        .check(|o| o.program = Some(host.clone.join("target/coor")))
        .unwrap_err();
    assert!(why.contains("the coor program"), "{why}");
    // A relative folder and an empty entry start in the clone.
    for path in ["/usr/bin:tools", "/usr/bin:"] {
        let why = host.check(|o| o.paths = vec![path.into()]).unwrap_err();
        assert!(why.contains("the PATH folder"), "{why}");
    }
    // A link counts at its own place and at the place that it names.
    let out = host.root.join("tool.env");
    std::fs::write(&inside, "").unwrap();
    symlink(&inside, &out).unwrap();
    assert!(host.check(|o| o.tool_env = Some(out.clone())).is_err());
    std::fs::remove_file(&inside).unwrap();
    symlink(host.home.join(".codex"), &inside).unwrap();
    assert!(host.check(|o| o.login = inside.clone()).is_err());
}
