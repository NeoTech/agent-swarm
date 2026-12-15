//! The helpers of the `coor agent new` tests (NeoTech/agent-swarm#497 and #500): run `coor agent`, write a token file, make the first wrap agent.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use super::agent::Fixture;
use super::run;

/// Run `coor agent <words>` as the fixture runs `agent init`. The tool
/// is codex in each test: its preflight starts no program.
pub fn agent(f: &Fixture, words: &[&str]) -> run::Run {
    let mut command = run::coor_command(&f.source, &["agent"]);
    command
        .args(words)
        .env("HOME", &f.link)
        .env("HOSTNAME", "Test-Host")
        .env_remove("CODEX_HOME")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("CODEX_SANDBOX")
        .env_remove("CODEX_THREAD_ID")
        .env_remove("CLAUDECODE")
        .env_remove("XDG_CONFIG_HOME");
    run::finish(command.spawn().unwrap())
}

pub fn token_file(f: &Fixture) -> PathBuf {
    let path = f.tmp.join("issued");
    std::fs::write(&path, format!("token = \"{}\"\n", f.broker.token())).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    path
}

/// `coor agent new bot --mode wrap` on the channel of the test broker.
pub fn wrap_first(f: &Fixture) -> run::Run {
    let file = token_file(f);
    agent(
        f,
        &[
            "new",
            "bot",
            "--mode",
            "wrap",
            "--tool",
            "codex",
            "--token-file",
            file.to_str().unwrap(),
            "--git-base",
            &f.git_base,
            "--direct-from",
            "boss",
            "--",
            "--model",
            "gpt x",
        ],
    )
}
