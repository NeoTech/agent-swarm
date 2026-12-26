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

    fn outside(&self) -> Outside {
        Outside {
            login: self.home.join(".codex"),
            tool_env: None,
            paths: Vec::new(),
            program: None,
            temporary: vec![self.home.join("tmp")],
        }
    }

    fn check(&self, change: impl Fn(&mut Outside)) -> Result<(), String> {
        let mut outside = self.outside();
        change(&mut outside);
        check(&self.clone, &self.root, &outside, &self.env()).map_err(|err| err.to_string())
    }

    /// The check with one more variable in the environment of the loop.
    fn check_with(&self, key: &str, value: &Path) -> Result<(), String> {
        let (home, value) = (self.env(), value.display().to_string());
        let env = |name: &str| {
            if name == key {
                Some(value.clone())
            } else {
                home(name)
            }
        };
        check(&self.clone, &self.root, &self.outside(), &env).map_err(|err| err.to_string())
    }
}

#[test]
fn a_session_writes_only_the_folders_that_it_needs() {
    let host = Host::new();
    let folders = host.folders();
    let coor = host.root.join("coor");
    for needed in [
        host.home.join(".cargo/coor-sessions/registry/cache"),
        host.home.join(".cargo/coor-sessions/git/db"),
        host.home.join(".cargo/coor-sessions/.package-cache"),
        host.home.join(".cargo/coor-sessions/.package-cache-mutate"),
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
        host.home.join(".cargo/credentials.toml"),
        host.home.join(".cargo/registry/src"),
        host.home.join(".cargo/.package-cache"),
    ] {
        assert!(!folders.iter().any(|d| kept.starts_with(d)), "{kept:?}");
    }
}

/// Issue #682: with a file in the list, codex starts no command. Each entry is
/// a folder, also when the lock files of cargo exist, and a file is refused
/// before a session.
#[test]
fn a_file_is_never_a_session_folder() {
    let host = Host::new();
    let cargo = host.home.join(".cargo");
    for name in [".package-cache", ".package-cache-mutate"] {
        std::fs::write(cargo.join(name), "").unwrap();
    }
    prepare(&host.root, &host.env()).unwrap();
    for entry in host.folders() {
        assert!(entry.is_dir() || !entry.exists(), "{entry:?}");
    }
    assert_eq!(host.check(|_| {}), Ok(()));

    let places = [
        cargo.join("coor-sessions"),
        host.clone.join(".git"),
        host.root.join("coor/state"),
    ];
    for place in places {
        std::fs::remove_dir(&place).unwrap();
        std::fs::write(&place, "").unwrap();
        let err = writable(&host.clone, &host.root, &host.env()).unwrap_err();
        let shown = place.display().to_string();
        assert!(err.to_string().contains(&shown), "{err}");
        let why = host.check(|_| {}).unwrap_err();
        assert!(why.contains("is not a folder"), "{why}");
        std::fs::remove_file(&place).unwrap();
        std::fs::create_dir(&place).unwrap();
    }
}

/// Cargo finds the settings of the user above the clone. A clone at a different
/// place gives one log line, until the cargo home of the sessions has a file.
#[test]
fn a_clone_outside_the_home_folder_gets_a_note_on_the_cargo_settings() {
    let host = Host::new();
    let far = TempDir::new().unwrap();
    let note = |clone: &Path| cargo_note(clone, &host.env()).unwrap();
    assert_eq!(note(&far.path), None);
    std::fs::write(host.home.join(".cargo/config.toml"), "").unwrap();
    assert_eq!(note(&host.clone), None);
    let text = note(&far.path).unwrap();
    assert!(text.contains("config.toml") && text.contains("coor-sessions"));
    let own = host.home.join(".cargo/coor-sessions");
    std::fs::create_dir(&own).unwrap();
    std::fs::write(own.join("config.toml"), "").unwrap();
    assert_eq!(note(&far.path), None);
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
    assert!(host.home.join(".cargo/coor-sessions").is_dir());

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

#[test]
fn the_temporary_folders_of_a_session_are_tmp_and_its_tmpdir() {
    let clone = Path::new("/a/clone");
    let tmp = PathBuf::from("/tmp");
    assert_eq!(temporary(clone, None), std::slice::from_ref(&tmp));
    assert_eq!(temporary(clone, Some("")), std::slice::from_ref(&tmp));
    assert_eq!(temporary(clone, Some("/t")), [tmp.clone(), "/t".into()]);
    assert_eq!(temporary(clone, Some("t")), [tmp, "/a/clone/t".into()]);
}

#[test]
fn the_places_of_the_loop_are_outside_the_temporary_folder() {
    let host = Host::new();
    let inside = host.home.join("tmp/x");
    std::fs::create_dir_all(&inside).unwrap();
    let path = inside.display().to_string();
    let login = host.check(|o| o.login = inside.clone());
    let tool_env = host.check(|o| o.tool_env = Some(inside.clone()));
    let program = host.check(|o| o.program = Some(inside.clone()));
    let folder = host.check(|o| o.paths = vec![path.clone()]);
    // The clone is in the agent folder, and both are in the home folder.
    let clone = host.check(|o| o.temporary = vec![host.home.clone()]);
    for (what, result) in [
        ("the login folder", login),
        ("TOOL_ENV_FILE", tool_env),
        ("the coor program", program),
        ("the PATH folder", folder),
        ("the clone", clone),
        ("the cargo folder", host.check_with("CARGO_HOME", &inside)),
        (
            "the sccache folder",
            host.check_with("SCCACHE_DIR", &inside),
        ),
    ] {
        let why = result.unwrap_err();
        assert!(why.contains(what), "{what}: {why}");
    }
}

/// A place in a folder of the session counts also when it is a link to a
/// folder outside.
#[test]
fn a_cache_folder_is_outside_the_other_folders_of_the_session() {
    let host = Host::new();
    let far = host.home.join("far");
    std::fs::create_dir_all(&far).unwrap();
    let (link, hop) = (host.clone.join("link"), host.home.join("hop"));
    for key in ["CARGO_HOME", "SCCACHE_DIR"] {
        assert_eq!(host.check_with(key, &far), Ok(()));
        symlink(&far, &link).unwrap();
        // A link outside the clone that goes through the clone.
        symlink(&link, &hop).unwrap();
        for place in [
            Path::new("cache"),
            &host.clone.join("cache"),
            &link,
            &link.join("deep/cache"),
            &hop,
        ] {
            assert!(host.check_with(key, place).is_err(), "{key} {place:?}");
        }
        std::fs::remove_file(&hop).unwrap();
        std::fs::remove_file(&link).unwrap();
        // A link outside to a folder outside is a normal setup.
        symlink(&far, &hop).unwrap();
        assert_eq!(host.check_with(key, &hop), Ok(()));
        std::fs::remove_file(&hop).unwrap();
    }
    let cargo = host.home.join(".cargo/coor-sessions/x");
    assert!(host.check_with("SCCACHE_DIR", &cargo).is_err());
    // A circle of links has an end.
    symlink(&hop, &hop).unwrap();
    assert_eq!(host.check(|o| o.login = hop.clone()), Ok(()));
}

/// With only the places of the session open for a write, cargo waits while a
/// different process holds the lock of the package cache.
#[test]
fn cargo_waits_for_the_package_cache_lock_in_a_session() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let host = Host::new();
    prepare(&host.root, &host.env()).unwrap();
    let user = host.home.join(".cargo");
    let cargo = session_cargo(&host.clone, &host.env()).unwrap();
    assert_eq!(cargo, user.join("coor-sessions"));
    let manifest =
        "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n";
    std::fs::write(host.clone.join("Cargo.toml"), manifest).unwrap();
    std::fs::create_dir(host.clone.join("src")).unwrap();
    std::fs::write(host.clone.join("src/lib.rs"), "").unwrap();
    // A different session made the lock file and holds the lock.
    let held = std::fs::File::create(cargo.join(".package-cache")).unwrap();
    held.lock().unwrap();
    let mode = |bits| {
        std::fs::set_permissions(&user, std::fs::Permissions::from_mode(bits)).unwrap();
    };
    mode(0o500);
    let mut child = Command::new(env!("CARGO"))
        .args(["fetch", "--offline"])
        .current_dir(&host.clone)
        .env("CARGO_HOME", &cargo)
        .env_remove("CARGO_TERM_QUIET")
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The line of the wait, or the end of the output when cargo does not wait.
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let waited = lines.any(|line| {
        line.unwrap()
            .contains("waiting for file lock on package cache")
    });
    held.unlock().unwrap();
    let rest: Vec<String> = lines.map(|line| line.unwrap()).collect();
    let status = child.wait().unwrap();
    mode(0o700);
    assert!(waited, "cargo used no lock: {rest:?}");
    assert!(status.success(), "{rest:?}");
}
