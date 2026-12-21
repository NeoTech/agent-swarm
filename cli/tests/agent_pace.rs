//! `--pace-margin` and `--pace-action` of `coor agent init` and `coor agent new` (NeoTech/agent-swarm#531) against the local test broker and a fake `claude`.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    use super::common::agent::Fixture;
    use super::common::agent_new::{agent, wrap_first};
    use super::common::run;

    /// A PATH with a fake `claude` that gives 40% of the week used. 8 to 24%
    /// of the week is gone: its reset is 5.4 to 6.4 days away.
    fn path_with_claude(dir: &Path) -> String {
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let reset = jiff::Timestamp::now()
            .checked_add(jiff::SignedDuration::from_hours(6 * 24))
            .unwrap()
            .strftime("%b %-d, 9am (UTC)")
            .to_string();
        let script = bin.join("claude");
        std::fs::write(
            &script,
            format!("#!/bin/sh\necho 'Current week (all models): 40% used · resets {reset}'\n"),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        )
    }

    fn config(f: &Fixture, name: &str) -> PathBuf {
        f.root().with_file_name(name).join("coor/config.toml")
    }

    /// One agent of its own login, made with one command.
    fn make(f: &Fixture, path: &str, name: &str, pace: &[&str]) -> run::Run {
        let login = f.tmp.join(format!("login-{name}"));
        std::fs::create_dir_all(&login).unwrap();
        let mut args = vec![
            name,
            "--tool",
            "claude",
            "--tool-config-dir",
            login.to_str().unwrap(),
            "--token-stdin",
            "--git-base",
            &f.git_base,
        ];
        args.extend(pace);
        let token = format!("{}\n", f.broker.token());
        f.init_env(&args, Some(token.as_bytes()), &[("PATH", path.as_ref())])
    }

    /// `coor preflight` in the folder of the agent, with loose host limits.
    fn preflight(f: &Fixture, path: &str, name: &str) -> run::Run {
        let file = config(f, name);
        let mut text = std::fs::read_to_string(&file).unwrap();
        if !text.contains("min_disk_gb") {
            text.push_str("\n[preflight]\nmin_disk_gb = 0.0\nmin_memory_mb = 0\nmax_swap_percent = 100.0\nmax_load = 1000000.0\n");
            std::fs::write(&file, text).unwrap();
        }
        let mut command =
            run::coor_command(file.parent().unwrap(), &["preflight", "--tool", "claude"]);
        // The markers of the tool that runs the test must not reach preflight.
        command
            .env("PATH", path)
            .env_remove("CLAUDECODE")
            .env_remove("CODEX_SANDBOX")
            .env_remove("CODEX_THREAD_ID");
        run::finish(command.spawn().unwrap())
    }

    #[test]
    fn two_agents_of_one_tool_get_their_own_pace_and_preflight_applies_it() {
        let f = Fixture::new();
        let path = path_with_claude(&f.tmp);
        let strict = make(
            &f,
            &path,
            "strict",
            &["--pace-margin", "10", "--pace-action", "wait"],
        );
        assert_eq!(strict.code, Some(0), "{}\n{}", strict.stdout, strict.stderr);
        assert!(
            strict
                .stdout
                .contains("init: set the pace keys of [preflight.usage.claude]"),
            "{}",
            strict.stdout
        );
        let loose = make(&f, &path, "loose", &["--pace-margin=60"]);
        assert_eq!(loose.code, Some(0), "{}\n{}", loose.stdout, loose.stderr);

        let waits = preflight(&f, &path, "strict");
        assert!(
            waits.stdout.contains("WAIT pace: claude"),
            "{}\n{}",
            waits.stdout,
            waits.stderr
        );
        let ready = preflight(&f, &path, "loose");
        assert!(
            ready.stdout.contains("READY full"),
            "{}\n{}",
            ready.stdout,
            ready.stderr
        );

        // Other values update the file; a run without the flags keeps them.
        let env = [("PATH", path.as_ref())];
        let changed = f.init_env(&["strict", "--pace-action", "review-only"], None, &env);
        assert_eq!(changed.code, Some(0), "{}", changed.stderr);
        let text = std::fs::read_to_string(config(&f, "strict")).unwrap();
        assert!(text.contains("pace_margin = 10\n"), "{text}");
        assert!(text.contains("pace_action = \"review-only\"\n"), "{text}");
        let review = preflight(&f, &path, "strict");
        assert!(
            review.stdout.contains("READY review-only"),
            "{}",
            review.stdout
        );
        let again = f.init_env(&["strict"], None, &env);
        assert!(
            again.stdout.contains("nothing to change"),
            "{}",
            again.stdout
        );
        assert_eq!(std::fs::read_to_string(config(&f, "strict")).unwrap(), text);

        // --check reports a different value and writes nothing.
        let check = f.init_env(&["strict", "--check", "--pace-margin", "20"], None, &env);
        assert_eq!(check.code, Some(1), "{}", check.stdout);
        assert!(
            check.stdout.contains("drift: set the pace keys"),
            "{}",
            check.stdout
        );
        assert_eq!(std::fs::read_to_string(config(&f, "strict")).unwrap(), text);
    }

    #[test]
    fn an_action_without_a_margin_is_refused_before_a_write() {
        let f = Fixture::new();
        let path = path_with_claude(&f.tmp);
        let result = make(&f, &path, "bot", &["--pace-action", "wait"]);
        assert_eq!(result.code, Some(2), "{}", result.stderr);
        assert!(
            result.stderr.contains("needs --pace-margin"),
            "{}",
            result.stderr
        );
        assert!(!f.root().exists());
    }

    #[test]
    fn matching_flags_check_the_profile_before_a_write() {
        let f = Fixture::new();
        let path = path_with_claude(&f.tmp);
        let made = make(&f, &path, "bot", &["--pace-margin", "10"]);
        assert_eq!(made.code, Some(0), "{}\n{}", made.stdout, made.stderr);
        // A hand edit that preflight refuses.
        let file = config(&f, "bot");
        let text = std::fs::read_to_string(&file).unwrap().replace(
            "pace_margin = 10\n",
            "pace_margin = 101\npace_action = \"wait\"\n",
        );
        std::fs::write(&file, &text).unwrap();
        let env_file = f.root().join("agent.env");
        let env_before = std::fs::read_to_string(&env_file).unwrap();
        let env = [("PATH", path.as_ref())];

        let check = f.init_env(&["bot", "--check", "--pace-action", "wait"], None, &env);
        assert_ne!(check.code, Some(0), "{}\n{}", check.stdout, check.stderr);
        assert!(
            check.stderr.contains("[preflight.usage]"),
            "{}",
            check.stderr
        );

        // A changed login folder: init refuses before agent.env changes.
        let other = f.tmp.join("login-other");
        std::fs::create_dir_all(&other).unwrap();
        let args = [
            "bot",
            "--pace-action",
            "wait",
            "--tool-config-dir",
            other.to_str().unwrap(),
        ];
        let write = f.init_env(&args, None, &env);
        assert_ne!(write.code, Some(0), "{}\n{}", write.stdout, write.stderr);
        assert_eq!(std::fs::read_to_string(&env_file).unwrap(), env_before);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    }

    #[test]
    fn new_sets_the_pace_of_a_wrapped_agent() {
        let f = Fixture::new();
        assert_eq!(wrap_first(&f).code, Some(0));
        let set = agent(&f, &["new", "bot", "--pace-margin", "5"]);
        assert_eq!(set.code, Some(0), "{}\n{}", set.stdout, set.stderr);
        let text = std::fs::read_to_string(config(&f, "bot")).unwrap();
        assert!(
            text.contains("[preflight.usage.codex]\npace_margin = 5\n"),
            "{text}"
        );
        assert!(text.contains("direct_from = [\"boss\"]"), "{text}");
        let second = agent(&f, &["new", "bot", "--pace-margin", "5"]);
        assert!(
            second.stdout.contains("nothing to change"),
            "{}",
            second.stdout
        );
    }
}
