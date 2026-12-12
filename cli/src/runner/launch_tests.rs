//! Tests of the runner start on Unix with a shell script in place of actions/runner (NeoTech/agent-swarm#304): the hook, the environment, the modes and the clean-up.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use std::os::unix::fs::PermissionsExt;

/// No text in the form of a real config.
const FAKE: &str = "RkFLRS1jb25maWc=";

fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("coor-launch-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A template with a runner that runs `script`.
fn template(root: &Path, script: &str) -> PathBuf {
    let dir = root.join("template");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::create_dir_all(dir.join("_work")).unwrap();
    std::fs::write(dir.join("bin").join("tool"), "x").unwrap();
    std::os::unix::fs::symlink("bin/tool", dir.join("link")).unwrap();
    let run = dir.join("run.sh");
    std::fs::write(&run, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

fn channel() -> Channel {
    Channel::parse("Example/Repo.One").unwrap()
}

fn env(key: &str) -> Option<String> {
    match key {
        "PATH" => std::env::var("PATH").ok(),
        "COOR_HOME" | "GH_TOKEN" | "GITHUB_TOKEN" => Some("FAKE-token".into()),
        _ => None,
    }
}

#[test]
fn the_runner_gets_the_config_in_its_environment_and_leaves_no_file() {
    let root = folder("run");
    let out = root.join("out");
    let script = format!(
        "env > '{0}'; echo args:$# >> '{0}'; ls -a >> '{0}'; cat link >> '{0}'; echo secret > .credentials; exit 3",
        out.display()
    );
    let dir = template(&root, &script);
    check_template(&dir).unwrap();
    let runs = root.join("runs");
    // A crashed run left its directory.
    std::fs::create_dir_all(runs.join("coor-old").join("app")).unwrap();
    let mut diag = Vec::new();
    let run_dir = RunDir::make(&runs, "coor-new", &dir, &mut diag).unwrap();
    assert!(!runs.join("coor-old").exists());
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&runs.join("coor-new")), 0o700);
    assert!(!run_dir.app().join("_work").exists());
    let hook = write_hook(&run_dir, &channel(), &["push".into()]).unwrap();
    assert_eq!(mode(&hook), 0o500);
    assert!(!hook.starts_with(run_dir.app()));
    let mut command = command(&run_dir, &hook, FAKE, &env);
    assert_eq!(run(&mut command, &mut || false).unwrap(), Some(3));
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(
        text.contains(&format!("{ENV_CONFIG}={FAKE}")),
        "the runner got it"
    );
    assert!(text.contains(&format!("{ENV_HOOK}={}", hook.display())));
    assert!(text.contains("args:0"), "not in an argument");
    assert!(!text.contains("FAKE-token"), "no token of coor or GitHub");
    drop(run_dir);
    assert_eq!(std::fs::read_dir(&runs).unwrap().count(), 0);
    assert!(!String::from_utf8(diag).unwrap().contains(FAKE));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_relative_settings_folder_works() {
    let root = folder("relative");
    let dir = template(&root, "exit 4");
    let here = std::env::current_dir().unwrap();
    let up = "../".repeat(here.components().count());
    let runs = Path::new(&up)
        .join(root.strip_prefix("/").unwrap())
        .join("runs");
    assert!(runs.is_relative());
    let run_dir = RunDir::make(&runs, "coor-a", &dir, &mut Vec::new()).unwrap();
    let hook = write_hook(&run_dir, &channel(), &["push".into()]).unwrap();
    assert!(hook.is_absolute());
    let mut command = command(&run_dir, &hook, FAKE, &env);
    assert_eq!(run(&mut command, &mut || false).unwrap(), Some(4));
    drop(run_dir);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_stop_ends_the_runner_and_its_job() {
    let root = folder("stop");
    let pid = root.join("pid");
    let script = format!("sleep 60 & echo $! > '{}'; wait", pid.display());
    let dir = template(&root, &script);
    let run_dir = RunDir::make(&root.join("runs"), "coor-a", &dir, &mut Vec::new()).unwrap();
    let mut command = command(&run_dir, Path::new("/none"), FAKE, &env);
    let mut stop = || std::fs::read_to_string(&pid).is_ok_and(|text| text.ends_with('\n'));
    assert_eq!(run(&mut command, &mut stop).unwrap(), None);
    let job = std::fs::read_to_string(&pid).unwrap();
    let alive = || {
        Command::new("kill")
            .args(["-0", job.trim()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    for _ in 0..50 {
        if !alive() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(!alive(), "the job of the runner still runs");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_hook_takes_only_the_events_and_the_repository_of_the_channel() {
    let root = folder("hook");
    let path = root.join("hook.sh");
    let events = ["workflow_dispatch".to_string(), "push".to_string()];
    std::fs::write(&path, hook_text(&channel(), &events)).unwrap();
    let passes = |event: Option<&str>, repo: Option<&str>| {
        let mut command = Command::new("/bin/sh");
        command.arg(&path).env_clear();
        command.stderr(std::process::Stdio::null());
        if let Some(event) = event {
            command.env("GITHUB_EVENT_NAME", event);
        }
        if let Some(repo) = repo {
            command.env("GITHUB_REPOSITORY", repo);
        }
        command.status().unwrap().success()
    };
    let repo = Some("Example/Repo.One");
    assert!(passes(Some("push"), repo));
    assert!(passes(Some("workflow_dispatch"), Some("example/repo.one")));
    for event in ["pull_request", "pull_request_target", "pushx", "", "*"] {
        assert!(!passes(Some(event), repo), "{event}");
    }
    assert!(!passes(None, repo));
    for other in [
        "Example/RepoxOne",
        "Example/Repo.One2",
        "other/Repo.One",
        "",
    ] {
        assert!(!passes(Some("push"), Some(other)), "{other}");
    }
    assert!(!passes(Some("push"), None));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_template_that_can_go_round_the_hook_is_refused() {
    let root = folder("template");
    assert!(check_template(&root).is_err(), "no run.sh");
    let dir = template(&root, "exit 0");
    check_template(&dir).unwrap();
    for name in CONFIGURED {
        std::fs::write(dir.join(name), "{}").unwrap();
        assert!(check_template(&dir).is_err(), "{name}");
        std::fs::remove_file(dir.join(name)).unwrap();
    }
    std::fs::write(dir.join(".env"), "JAVA_HOME=/x\n").unwrap();
    check_template(&dir).unwrap();
    std::fs::write(dir.join(".env"), format!("A=b\n{ENV_HOOK}=/none\n")).unwrap();
    assert!(check_template(&dir).is_err());
    std::fs::remove_dir_all(root).unwrap();
}
