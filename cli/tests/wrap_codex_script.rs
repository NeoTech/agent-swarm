//! Regression test for NeoTech/agent-swarm#547: `coor wrap --tool codex -- ./codex.sh`
//! must run `codex` from `PATH` for `execpolicy check`, never `./codex.sh`.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![cfg(all(unix, feature = "wrap"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::run::{coor_command, finish, write_credentials};

fn make_executable(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn codex_sh_is_never_run_for_execpolicy_check() {
    let root = std::env::temp_dir().join(format!("coor-547-{}", common::unique()));
    let home = root.join("home");
    let bin = root.join("bin");
    let codex_home = root.join("codex-home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&codex_home).unwrap();

    std::fs::write(
        home.join("config.toml"),
        "worker_url = \"https://127.0.0.1:1\"\nchannel = \"NeoTech/Camcraft\"\nagent_id = \"w547\"\n",
    )
    .unwrap();
    write_credentials(&home, "token = \"tok-547\"\n", 0o600);

    let codex_args = root.join("codex-args");
    make_executable(
        &bin.join("codex"),
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nexit 1\n",
            codex_args.display()
        ),
    );

    let script = root.join("codex.sh");
    let script_ran = root.join("script-ran");
    make_executable(
        &script,
        &format!(
            "#!/bin/sh\n: > '{}'\nprintf '%s' '{{\"matchedRules\":[],\"decision\":\"forbidden\"}}'\n",
            script_ran.display()
        ),
    );

    let mut command = coor_command(&home, &["wrap", "--tool", "codex", "--", "./codex.sh"]);
    command
        .current_dir(&root)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("CODEX_HOME", &codex_home);
    let ran = finish(command.spawn().unwrap());

    assert_eq!(ran.code, Some(2), "stderr: {}", ran.stderr);
    assert!(
        !script_ran.exists(),
        "codex.sh must not run when execpolicy check refuses"
    );
    let seen = std::fs::read_to_string(&codex_args).unwrap_or_else(|err| {
        panic!(
            "codex from PATH must have run ({err}); stderr: {}",
            ran.stderr
        )
    });
    assert!(
        seen.starts_with("execpolicy\ncheck\n--rules\n"),
        "unexpected args passed to codex: {seen}"
    );
    assert!(
        ran.stderr.contains("the deny policy cannot be applied"),
        "stderr: {}",
        ran.stderr
    );

    std::fs::remove_dir_all(&root).unwrap();
}
