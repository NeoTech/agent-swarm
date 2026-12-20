//! Tests of the deny policy of `coor wrap` (NeoTech/agent-swarm#522): the table, the baseline, the version and the rules of each tool, with a fake `codex`; no network.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;

fn table(text: &str) -> Result<DenyConfig, String> {
    parse(&toml::Value::Table(toml::from_str(text).unwrap()))
}

fn none(_: &str) -> Option<String> {
    None
}

#[test]
fn the_default_policy_has_each_command_of_the_baseline() {
    let policy = DenyConfig::default().policy();
    let prefixes: Vec<String> = policy.prefixes.iter().map(|p| p.join(" ")).collect();
    for command in [
        "git push --force",
        "git push origin main",
        "git push upstream",
        "gh pr merge",
        "gh pr close",
        "gh issue close",
        "gh repo delete",
        "git reset --hard",
        "sudo",
        "su",
        "doas",
        "curl",
        "wget",
        // Remote shell and file transfer: a comment of #522 asks for these.
        "ssh",
        "scp",
        "sftp",
        "rsync",
        "ftp",
        "lftp",
        "telnet",
        "nc",
        "ncat",
        "socat",
    ] {
        assert!(prefixes.iter().any(|p| p == command), "{command}");
        // Each entry has a name that `allow` takes.
        if !command.contains(' ') {
            assert!(baseline::entry(command).is_some(), "{command}");
        }
    }
    // Each word is safe in each rule format, as a word of the file is.
    assert!(policy.prefixes.iter().flatten().all(|word| is_word(word)));
    assert!(!policy.wildcards.iter().any(|w| w.contains(['(', ')', ','])));
}

#[test]
fn the_table_changes_the_policy_only_by_name() {
    let config = table("allow = [\"curl\"]\ncommands = [\"npm  publish\", \"sudo\"]\n").unwrap();
    let prefixes = config.policy().prefixes;
    assert!(!prefixes.contains(&words("curl")));
    assert!(prefixes.contains(&words("wget")));
    assert!(prefixes.contains(&words("npm publish")));
    // A command that the baseline has already is there one time.
    assert_eq!(prefixes.iter().filter(|p| **p == words("sudo")).count(), 1);

    let own = table("baseline = false\ncommands = [\"npm publish\"]\n").unwrap();
    assert_eq!(own.policy().prefixes, [words("npm publish")]);
    assert!(own.policy().wildcards.is_empty());
    assert!(table("baseline = false\n").unwrap().policy().is_empty());
}

#[test]
fn a_bad_table_is_an_error() {
    for (text, part) in [
        ("basline = false\n", "unknown key 'deny.basline'"),
        ("baseline = \"no\"\n", "true or false"),
        ("allow = [\"crul\"]\n", "'crul' in deny.allow"),
        ("commands = [\"\"]\n", "command prefix"),
        ("commands = \"rm\"\n", "list of strings"),
        // No text can leave its rule.
        ("commands = ['rm\")']\n", "command prefix"),
        ("commands = [\"rm:*),Edit(\"]\n", "command prefix"),
        ("commands = [\"git *\"]\n", "command prefix"),
        ("unguarded = [1]\n", "list of strings"),
    ] {
        let err = table(text).unwrap_err();
        assert!(err.contains(part), "{text}: {err}");
    }
    assert!(parse(&toml::Value::Boolean(false)).is_err());
}

#[test]
fn the_version_follows_the_rules_and_not_their_order() {
    let version = |text: &str| table(text).unwrap().policy().version();
    let base = DenyConfig::default().policy().version();
    assert_eq!(base.len(), 8);
    assert!(crate::client_kind::is_deny_version(&base), "{base}");
    assert_eq!(version(""), base);
    assert_ne!(version("allow = [\"curl\"]\n"), base);
    assert_eq!(
        version("commands = [\"a b\", \"c\"]\n"),
        version("commands = [\"c\", \"a b\"]\n")
    );
}

#[test]
fn claude_gets_the_rules_as_options() {
    let config = table("baseline = false\ncommands = [\"npm publish\"]\n").unwrap();
    let guard = prepare(&config, "claude", &words("claude"), Path::new("/h"), &none).unwrap();
    assert_eq!(guard.args, ["--disallowedTools", "Bash(npm publish:*)"]);
    let version = guard.version.unwrap();
    assert!(guard.line.contains(&version), "{}", guard.line);
    // After a bare `--`, claude would read the rules as text: no start.
    let words = words("claude -- hello");
    let err = prepare(&config, "claude", &words, Path::new("/h"), &none).unwrap_err();
    assert_eq!(err.exit_code(), 2, "{err}");
    let full = DenyConfig::default().policy().claude_args();
    assert!(full.contains(&"Bash(git push --force:*)".to_string()));
    assert!(full.contains(&"Bash(git push * --force*)".to_string()));
}

#[test]
fn a_tool_with_no_rule_format_does_not_start_unless_it_is_named() {
    let home = Path::new("/h");
    let err = prepare(&DenyConfig::default(), "grok", &words("grok"), home, &none).unwrap_err();
    assert_eq!(err.exit_code(), 2);
    let text = err.to_string();
    assert!(text.contains("unguarded = [\"grok\"]"), "{text}");
    for config in ["unguarded = [\"grok\"]\n", "baseline = false\n"] {
        let guard = prepare(&table(config).unwrap(), "grok", &words("grok"), home, &none).unwrap();
        assert_eq!((guard.version, guard.args), (None, Vec::new()), "{config}");
        assert!(guard.line.contains("deny policy none"), "{}", guard.line);
    }
}

#[test]
fn only_the_codex_binary_name_runs_the_rule_check() {
    for program in ["codex", "/usr/local/bin/codex"] {
        assert_eq!(codex::check_program(program, false), program);
        assert_eq!(codex::check_program(program, true), program);
    }
    for script in ["./codex.sh", "codex.sh", "codex.py", "my-codex", ""] {
        assert_eq!(codex::check_program(script, false), "codex", "{script}");
        assert_eq!(codex::check_program(script, true), "codex", "{script}");
    }
    assert_eq!(codex::check_program("codex.exe", false), "codex");
    assert_eq!(codex::check_program("codex.exe", true), "codex.exe");
    assert_eq!(codex::check_program("CODEX.EXE", true), "CODEX.EXE");
}

#[cfg(unix)]
mod codex_rules {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    /// A folder with a fake `codex`: it keeps its arguments and the rule file
    /// that it got, and prints `answer` with the exit code `code`.
    fn setup(name: &str, answer: &str, code: u8) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("coor-deny-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let codex = dir.join("codex");
        let script = format!(
            "#!/bin/sh\n# Fake codex of the deny tests (#522).\nprintf '%s\\n' \"$@\" > '{0}/args'\ncp \"$4\" '{0}/seen'\nprintf '%s' '{answer}'\nexit {code}\n",
            dir.display()
        );
        std::fs::write(&codex, script).unwrap();
        std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o755)).unwrap();
        dir
    }

    /// The deny step of a start that holds the monitor: prepare, then commit.
    fn start(dir: &Path, config: &DenyConfig, home: &str) -> Result<Guard, CoorError> {
        let mut guard = prepare_only(dir, config, home)?;
        std::mem::take(&mut guard.change).commit()?;
        Ok(guard)
    }

    /// The deny step of a start before its monitor check.
    fn prepare_only(dir: &Path, config: &DenyConfig, home: &str) -> Result<Guard, CoorError> {
        let folder = dir.join("ch").display().to_string();
        let env = move |key: &str| (key == "CODEX_HOME").then(|| folder.clone());
        let program = dir.join("codex").display().to_string();
        prepare(config, "codex", &[program], Path::new(home), &env)
    }

    #[test]
    fn a_refused_second_start_keeps_the_rules_of_the_first() {
        let dir = setup("second", FORBIDDEN, 0);
        let config = table("baseline = false\ncommands = [\"npm publish\"]\n").unwrap();
        start(&dir, &config, "/h/a").unwrap();
        let first = files(&dir);
        assert_eq!(first.len(), 1, "{first:?}");
        let text = std::fs::read_to_string(&first[0]).unwrap();
        // A second start with the policy off, or with other rules, that does not get the
        // monitor (the drop of its guard), changes no rule file and leaves no draft.
        let off = table("baseline = false\n").unwrap();
        let other = table("baseline = false\ncommands = [\"npm test\"]\n").unwrap();
        for config in [&off, &other] {
            drop(prepare_only(&dir, config, "/h/a").unwrap());
            assert_eq!(files(&dir), first);
            assert_eq!(std::fs::read_to_string(&first[0]).unwrap(), text);
        }
        // The same start that gets the monitor removes the rules at its commit.
        start(&dir, &off, "/h/a").unwrap();
        assert!(files(&dir).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn files(dir: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(dir.join("ch/rules"))
            .map(|list| list.map(|f| f.unwrap().path()).collect())
            .unwrap_or_default()
    }

    const FORBIDDEN: &str = r#"{"matchedRules":[],"decision":"forbidden"}"#;

    #[test]
    fn codex_gets_a_checked_rule_file_for_each_folder() {
        let dir = setup("ok", FORBIDDEN, 0);
        let config = table("baseline = false\ncommands = [\"npm publish\"]\n").unwrap();
        let guard = start(&dir, &config, "/h/a").unwrap();
        assert!(guard.args.is_empty());
        let found = files(&dir);
        assert_eq!(found.len(), 1, "{found:?}");
        let text = std::fs::read_to_string(&found[0]).unwrap();
        assert!(
            text.contains(
                "prefix_rule(pattern = [\"npm\", \"publish\"], decision = \"forbidden\")\n"
            ),
            "{text}"
        );
        assert!(text.contains(&guard.version.unwrap()), "{text}");
        // Codex checked the same text, and the first command, before the file was in place.
        assert_eq!(std::fs::read_to_string(dir.join("seen")).unwrap(), text);
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert!(
            args.starts_with("execpolicy\ncheck\n--rules\n")
                && args.ends_with("--\nnpm\npublish\n"),
            "{args}"
        );
        // A second start replaces the file; a second agent has its own.
        start(&dir, &config, "/h/a").unwrap();
        assert_eq!(files(&dir).len(), 1);
        start(&dir, &config, "/h/b").unwrap();
        assert_eq!(files(&dir).len(), 2);
        // The policy of one folder goes off: only its file goes.
        let off = table("unguarded = [\"codex\"]\n").unwrap();
        assert_eq!(start(&dir, &off, "/h/a").unwrap().version, None);
        assert_eq!(files(&dir).len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A folder at the name of the rule file stops the start before the monitor,
    /// with the policy on or off, and not at the commit after it (#522).
    #[test]
    fn a_folder_at_the_rule_file_stops_the_start_before_the_monitor() {
        let dir = setup("folder", FORBIDDEN, 0);
        let config = table("baseline = false\ncommands = [\"npm publish\"]\n").unwrap();
        start(&dir, &config, "/h/a").unwrap();
        let file = files(&dir).remove(0);
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        let off = table("baseline = false\n").unwrap();
        for config in [&config, &off] {
            let err = prepare_only(&dir, config, "/h/a").unwrap_err();
            assert_eq!(err.exit_code(), 2, "{err}");
            assert!(err.to_string().contains("is a folder"), "{err}");
        }
        assert_eq!(files(&dir), vec![file]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A symlink to the settings folder finds the rule file of the real folder (#522).
    #[test]
    fn a_symlink_to_the_settings_folder_finds_the_same_rule_file() {
        let dir = setup("link", FORBIDDEN, 0);
        let real = dir.join("home");
        std::fs::create_dir(&real).unwrap();
        let link = dir.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let config = table("baseline = false\ncommands = [\"npm publish\"]\n").unwrap();
        start(&dir, &config, &real.display().to_string()).unwrap();
        assert_eq!(files(&dir).len(), 1);
        let off = table("baseline = false\n").unwrap();
        start(&dir, &off, &link.display().to_string()).unwrap();
        assert!(files(&dir).is_empty(), "{:?}", files(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rules_that_codex_does_not_accept_stop_the_start() {
        for (name, answer, code) in [
            ("parse", "", 1),
            ("text", "no json", 0),
            ("allowed", r#"{"matchedRules":[]}"#, 0),
        ] {
            let dir = setup(name, answer, code);
            let err = start(&dir, &DenyConfig::default(), "/h/a").unwrap_err();
            assert_eq!(err.exit_code(), 2, "{name}: {err}");
            assert!(err.to_string().contains("codex does not start"), "{err}");
            // No rule file and no draft stays.
            assert!(files(&dir).is_empty(), "{name}");
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn a_missing_codex_or_folder_stops_the_start() {
        let dir = setup("missing", FORBIDDEN, 0);
        std::fs::remove_file(dir.join("codex")).unwrap();
        assert_eq!(
            start(&dir, &DenyConfig::default(), "/h/a")
                .unwrap_err()
                .exit_code(),
            2
        );
        let home = Path::new("/h/a");
        let err = prepare(
            &DenyConfig::default(),
            "codex",
            &words("codex"),
            home,
            &none,
        )
        .unwrap_err();
        assert!(err.to_string().contains("CODEX_HOME"), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A start script named `codex.sh` (or `codex.py`) has stem `codex` but is
    /// not the `codex` binary: it must never run for the rule check (#547).
    #[test]
    fn a_start_script_named_codex_sh_is_not_run_for_the_rule_check() {
        let dir = setup("script", FORBIDDEN, 0);
        let script = dir.join("codex.sh");
        let ran = dir.join("script-ran");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\ntouch '{}'\nprintf '%s' '{FORBIDDEN}'\n",
                ran.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let folder = dir.join("ch").display().to_string();
        let env = move |key: &str| (key == "CODEX_HOME").then(|| folder.clone());
        let config = table("baseline = false\ncommands = [\"npm publish\"]\n").unwrap();
        let program = script.display().to_string();
        let _ = prepare(&config, "codex", &[program], Path::new("/h/a"), &env);
        assert!(
            !ran.exists(),
            "the start script codex.sh must not run for execpolicy check"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
