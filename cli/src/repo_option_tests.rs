//! Tests that each command line value of the form `<owner/repo>` (`--repo`, `--channel`, `--confirm`, a positional repository) goes through `Channel::parse`, so a token-shaped value is refused before any settings read, broker request or `gh` call (NeoTech/agent-swarm#251; same class as #237, #244, #247).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::RefCell;

use crate::channel::Channel;
use crate::error::CoorError;

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;
type Case = (
    &'static str,
    Box<dyn Fn(Env, &str) -> Result<(), CoorError>>,
);

fn words(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Values that `Channel::parse` refuses. The first two hold a token form;
/// the last passed the old hand-rolled check of `queue merge audit`.
fn refused_values() -> Vec<String> {
    let coor = format!("coor1.{}.{}", "0123456789abcdef", "A".repeat(43));
    let github = format!("gho_{}", "a1".repeat(18));
    vec![
        format!("o/{coor}"),
        format!("o/{github}"),
        format!("o/x-{github}"),
        "o_x/r".to_string(),
    ]
}

fn ok<T>(result: Result<T, CoorError>) -> Result<(), CoorError> {
    result.map(|_| ())
}

/// Each subcommand with a repository value, and the file that parses it.
/// `v` is the value under test. A command that reads its settings through
/// `args::settings_option` takes `--channel`.
fn cases() -> Vec<Case> {
    fn sink() -> Vec<u8> {
        Vec::new()
    }
    vec![
        (
            "args.rs",
            Box::new(|_, v| ok(crate::args::parse_monitor(&words(&["--channel", v])))),
        ),
        (
            "args.rs",
            Box::new(|_, v| {
                ok(crate::args::parse_send(&words(&[
                    "hi",
                    &format!("--channel={v}"),
                ])))
            }),
        ),
        (
            "lease_args.rs",
            Box::new(|_, v| {
                ok(crate::lease_args::parse_lease(&words(&[
                    "list",
                    "--channel",
                    v,
                ])))
            }),
        ),
        (
            "next_args.rs",
            Box::new(|_, v| ok(crate::next_args::parse_next(&words(&["--channel", v])))),
        ),
        (
            "token_args.rs",
            Box::new(|_, v| {
                ok(crate::token_args::parse_token(&words(&[
                    "list",
                    "--channel",
                    v,
                ])))
            }),
        ),
        (
            "token_args.rs",
            Box::new(|_, v| {
                ok(crate::token_args::parse_token(&words(&[
                    "revoke",
                    "--all",
                    "--confirm",
                    v,
                ])))
            }),
        ),
        (
            "queue.rs",
            Box::new(|e, v| {
                ok(crate::queue::run(
                    &words(&["review", "list", "--channel", v]),
                    e,
                ))
            }),
        ),
        (
            "merge_audit.rs",
            Box::new(|e, v| {
                ok(crate::queue::run(
                    &words(&["merge", "audit", "--repo", v]),
                    e,
                ))
            }),
        ),
        (
            "merge_audit.rs",
            Box::new(|e, v| {
                ok(crate::queue::run(
                    &words(&["merge", "audit", &format!("--repo={v}")]),
                    e,
                ))
            }),
        ),
        (
            "merge_audit.rs",
            Box::new(|e, v| {
                ok(crate::queue::run(
                    &words(&["merge", "audit", "--channel", v]),
                    e,
                ))
            }),
        ),
        (
            "bridge.rs",
            Box::new(|e, v| {
                crate::bridge::run(
                    &words(&["github", "--once", "--repo", v]),
                    e,
                    &mut sink(),
                    &mut sink(),
                )
            }),
        ),
        (
            "bridge.rs",
            Box::new(|e, v| {
                crate::bridge::run(
                    &words(&["github", "--once", "--channel", v]),
                    e,
                    &mut sink(),
                    &mut sink(),
                )
            }),
        ),
        (
            "recovery.rs",
            Box::new(|e, v| {
                ok(crate::recovery::run(
                    &words(&["begin", "x1", "--channel", v]),
                    e,
                ))
            }),
        ),
        (
            "backup.rs",
            Box::new(|e, v| ok(crate::backup::run(&words(&["--channel", v]), e))),
        ),
        (
            "who.rs",
            Box::new(|e, v| ok(crate::who::run(&words(&["--channel", v]), e))),
        ),
        (
            "preflight.rs",
            Box::new(|e, v| ok(crate::preflight::run(&words(&["--channel", v]), e))),
        ),
        (
            "update_order.rs",
            Box::new(|e, v| {
                let never = |_: &str| panic!("update-order installed before the channel check");
                ok(crate::update_order::run(
                    &words(&["7", "--channel", v]),
                    e,
                    &never,
                ))
            }),
        ),
        (
            "doctor.rs",
            Box::new(|e, v| {
                ok(crate::doctor::run(
                    &words(&["--channel", v]),
                    e,
                    &mut sink(),
                ))
            }),
        ),
        (
            "inbox.rs",
            Box::new(|e, v| crate::inbox::run(&words(&["--channel", v]), e, &mut sink())),
        ),
        (
            "inbox.rs",
            Box::new(|_, v| ok(crate::inbox::options(&words(&["--channel", v]), "console"))),
        ),
        (
            "profile.rs",
            Box::new(|e, v| {
                crate::profile::run(
                    &words(&["show", "a1", "--channel", v]),
                    e,
                    &mut sink(),
                    false,
                )
            }),
        ),
        (
            "status.rs",
            Box::new(|e, v| {
                crate::status::run(&words(&["set", "session", "--channel", v]), e).map(|_| ())
            }),
        ),
        (
            "alias.rs",
            Box::new(|e, v| {
                crate::install::cloudflare_admin::run(
                    &words(&["alias", "list", "--channel", v]),
                    e,
                    &mut sink(),
                    &mut sink(),
                )
            }),
        ),
        (
            "audit.rs",
            Box::new(|e, v| {
                crate::install::cloudflare_admin::run(
                    &words(&["audit", "--channel", v]),
                    e,
                    &mut sink(),
                    &mut sink(),
                )
            }),
        ),
        (
            "console_access.rs",
            Box::new(|e, v| {
                crate::install::cloudflare_admin::run(
                    &words(&["console", "list", "--channel", v]),
                    e,
                    &mut sink(),
                    &mut sink(),
                )
            }),
        ),
        (
            "install/login_options.rs",
            Box::new(|e, v| {
                crate::install::cloudflare_admin::run(
                    &words(&["login", "status", v]),
                    e,
                    &mut sink(),
                    &mut sink(),
                )
            }),
        ),
        (
            "login_options.rs",
            Box::new(|e, v| ok(crate::login::run(&words(&["--channel", v]), e, &mut sink()))),
        ),
        (
            "join.rs",
            Box::new(|e, v| {
                ok(crate::join::run(
                    &words(&[v, "--worker-url", "https://127.0.0.1:9"]),
                    e,
                    &mut sink(),
                ))
            }),
        ),
        // coor agent init (#329): --repo, --fork and --channel.
        agent_case("--repo"),
        agent_case("--fork"),
        agent_case("--channel"),
        crate::notes::tests::repo_option_case(),
    ]
}

fn agent_case(flag: &'static str) -> Case {
    let line = move |v: &str| words(&["init", "bot", "--tool", "codex", flag, v, "--check"]);
    let run = move |e: Env, v: &str| ok(crate::agent::run_quiet(&line(v), e));
    ("agent/init_args.rs", Box::new(run))
}

/// Walk every subcommand with a repository value. Each refuses each bad
/// value as a usage error (exit 2), does not repeat it, and reads no
/// environment value first: the refusal comes before the settings, the
/// credentials, any broker request and any `gh` call.
#[test]
fn every_repo_option_is_refused_through_channel_parse_before_any_call() {
    for value in refused_values() {
        for (file, case) in cases() {
            let reads = RefCell::new(Vec::new());
            let env = |key: &str| {
                reads.borrow_mut().push(key.to_string());
                None
            };
            let err = match case(&env, &value) {
                Err(err) => err,
                Ok(()) => panic!("{file}: {value} was accepted"),
            };
            assert_eq!(err.exit_code(), 2, "{file}: {value}: {err}");
            let text = err.to_string();
            assert!(
                !text.contains("coor1.") && !text.contains("gho_"),
                "{file}: the error repeats the value: {text}"
            );
            // An option is refused by `Channel::option`, not by an earlier
            // usage error. The positional words have their own text.
            let positional = ["join.rs", "install/login_options.rs"].contains(&file);
            assert!(
                positional || text.contains("needs <owner>/<repo>"),
                "{file}: {value}: not the repository check: {text}"
            );
            assert!(
                reads.borrow().is_empty(),
                "{file}: {value}: read {:?} before the refusal",
                reads.borrow()
            );
        }
    }
}

/// The table above names each source file that parses a repository value:
/// a file with `<owner/repo>` in its usage text, an option arm `"repo" =>`,
/// `"channel" =>` or `"--channel" =>`, or a caller of `settings_option` (the
/// `--channel` option). A new command must join it.
#[test]
fn the_walk_covers_each_file_with_a_repo_option() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let covered: Vec<&str> = cases().iter().map(|(file, _)| *file).collect();
    let mut missing = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let file = path
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let test_file = file.ends_with("_tests.rs")
                || file == "tests.rs"
                || file.ends_with("/tests.rs")
                || file.contains("/tests/");
            if !file.ends_with(".rs") || test_file {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let code = text.split("\nmod tests {").next().unwrap_or("");
            let option_arm = ["\"repo\" =>", "\"channel\" =>", "\"--channel\" =>"]
                .iter()
                .any(|arm| code.contains(arm));
            // channel.rs holds the rule; args.rs defines `settings_option`.
            let takes_repo = file != "channel.rs"
                && (code.contains("<owner/repo>")
                    || option_arm
                    || (code.contains("settings_option(") && file != "args.rs"));
            if takes_repo && !covered.contains(&file.as_str()) {
                missing.push(file);
            }
        }
    }
    missing.sort();
    assert!(
        missing.is_empty(),
        "add these files to cases(): {missing:?}"
    );
}

/// A valid repository still passes the option edge (no false refusal).
#[test]
fn a_valid_repo_value_passes_the_option_edge() {
    let parsed = crate::merge_audit::parse(&words(&["--repo", "o/gho_short"])).unwrap();
    assert_eq!(
        parsed.repo.as_ref().map(Channel::as_str),
        Some("o/gho_short")
    );
    let parsed = crate::bridge::parse(&words(&["github", "--repo", "Neo-Tech/a.b_c"])).unwrap();
    assert_eq!(
        parsed.repo.as_ref().map(Channel::as_str),
        Some("Neo-Tech/a.b_c")
    );
    let parsed =
        crate::args::parse_monitor(&words(&["--channel", "a/b", "--channel", "c/d"])).unwrap();
    assert_eq!(parsed.channels, words(&["a/b", "c/d"]));
    let parsed =
        crate::token_args::parse_token(&words(&["revoke", "--all", "--confirm", "a/b"])).unwrap();
    assert_eq!(parsed.confirm.as_deref(), Some("a/b"));
}
