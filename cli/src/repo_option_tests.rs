//! Tests that each command line value of the form `<owner/repo>` (`--repo`, `--channel`, `--confirm`, a positional repository) goes through `Channel::parse`, so a token-shaped value is refused before any settings read, broker request or `gh` call (NeoTech/agent-swarm#251; same class as #237, #244, #247).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::channel::Channel;
use crate::error::CoorError;
use std::cell::RefCell;

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;
type Check = Box<dyn Fn(Env, &str) -> Result<(), CoorError>>;
type Case = (&'static str, Check);

fn words(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn ok<T>(result: Result<T, CoorError>) -> Result<(), CoorError> {
    result.map(|_| ())
}

/// Each subcommand with a repository value, and the file that parses it.
/// `v` is the value under test. A command with `args::settings_option` takes `--channel`.
fn cases() -> Vec<Case> {
    fn admin(words: &[String], e: Env) -> Result<(), CoorError> {
        crate::install::cloudflare_admin::run(words, e, &mut sink(), &mut sink())
    }
    fn sink() -> Vec<u8> {
        Vec::new()
    }
    fn join(words: &[String], e: Env) -> Result<u8, CoorError> {
        crate::join::run(words, e, &mut std::io::empty(), &mut sink(), &mut sink())
    }
    /// A command whose only repository value is `--channel` (doctor, whoami).
    type Run = fn(&[String], Env, &mut dyn std::io::Write) -> Result<String, CoorError>;
    fn channel_only(run: Run) -> Check {
        Box::new(move |e, v| ok(run(&words(&["--channel", v]), e, &mut sink())))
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
            "queue_parse.rs",
            Box::new(|e, v| {
                ok(crate::queue::run(
                    &words(&["merge", "list", &format!("--channel={v}")]),
                    e,
                ))
            }),
        ),
        (
            "queue_train.rs",
            Box::new(|e, v| {
                let mut a = words(&["merge", "train", "land", "--repo", v]);
                let rest = "--base main --train 3 --lease-id abcdefghijklmnop --pr 5 --head";
                a.extend(rest.split(' ').map(String::from));
                a.push("a".repeat(40));
                ok(crate::queue::run(&a, e))
            }),
        ),
        (
            "digest.rs",
            Box::new(|_, v| ok(crate::digest::parse(&words(&["--repo", v])))),
        ),
        (
            "digest.rs",
            Box::new(|_, v| ok(crate::digest::parse(&words(&[&format!("--repo={v}")])))),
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
            "bisect.rs",
            Box::new(|e, v| {
                ok(crate::queue::run(
                    &words(&["merge", "bisect", "--workflow", "gate.yml", "--repo", v]),
                    e,
                ))
            }),
        ),
        (
            "bisect.rs",
            Box::new(|e, v| {
                ok(crate::queue::run(
                    &words(&["merge", "bisect", "--workflow", "gate.yml", "--channel", v]),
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
            "council.rs",
            Box::new(|e, v| {
                ok(crate::council::run(
                    &words(&["status", "a.1", "--channel", v]),
                    e,
                ))
            }),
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
        ("doctor.rs", channel_only(crate::doctor::run)),
        ("whoami.rs", channel_only(crate::whoami::run)),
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
            "job_stall.rs",
            Box::new(|e, v| {
                crate::job_stall::run(&words(&["list", "--channel", v]), e).map(|_| ())
            }),
        ),
        (
            "status.rs",
            Box::new(|e, v| {
                crate::status::run(&words(&["set", "session", "--channel", v]), e).map(|_| ())
            }),
        ),
        (
            "host_poll.rs",
            Box::new(|e, v| {
                ok(crate::host_poll::run(
                    &words(&["worker-one", "--channel", v]),
                    e,
                ))
            }),
        ),
        (
            "model.rs",
            Box::new(|e, v| {
                crate::model::run(&words(&["summary", "--channel", v]), e, &mut Vec::new())
                    .map(|_| ())
            }),
        ),
        (
            "churn.rs",
            Box::new(|e, v| ok(crate::churn::run(&words(&["list", "--channel", v]), e))),
        ),
        (
            "queue_build.rs",
            Box::new(|e, v| {
                ok(crate::queue_build::run(
                    &words(&["list", "--channel", v]),
                    e,
                ))
            }),
        ),
        (
            "alias.rs",
            Box::new(|e, v| admin(&words(&["alias", "list", "--channel", v]), e)),
        ),
        (
            "audit.rs",
            Box::new(|e, v| admin(&words(&["audit", "--channel", v]), e)),
        ),
        (
            "access.rs",
            Box::new(|e, v| admin(&words(&["access", "list", "--channel", v]), e)),
        ),
        (
            "console_access.rs",
            Box::new(|e, v| admin(&words(&["console", "list", "--channel", v]), e)),
        ),
        (
            "install/login_options.rs",
            Box::new(|e, v| admin(&words(&["login", "status", v]), e)),
        ),
        (
            "login_options.rs",
            Box::new(|e, v| ok(crate::login::run(&words(&["--channel", v]), e, &mut sink()))),
        ),
        (
            "join/discover.rs",
            Box::new(|e, v| ok(join(&words(&[v, "--worker-url", "https://127.0.0.1:9"]), e))),
        ),
        (
            "join.rs",
            Box::new(|e, v| ok(join(&words(&[v, "--interactive"]), e))),
        ),
        // coor agent init (#329) and new (#497): --repo, --fork and --channel.
        agent_case("agent/init_args.rs", "--repo"),
        agent_case("agent/init_args.rs", "--fork"),
        agent_case("agent/init_args.rs", "--channel"),
        agent_case("agent/new_args.rs", "--repo"),
        agent_case("agent/new.rs", "--channel"),
        crate::notes::tests::repo_option_case(),
        crate::runner::tests::repo_option_case(),
        #[cfg(feature = "wrap")]
        crate::wrap::tests::repo_option_case(),
    ]
}

fn agent_case(file: &'static str, flag: &'static str) -> Case {
    let verb = ["new", "init"][usize::from(file.contains("init"))];
    let line = move |v: &str| words(&[verb, "bot", "--tool", "codex", flag, v, "--check"]);
    let run = move |e: Env, v: &str| ok(crate::agent::run_quiet(&line(v), e));
    (file, Box::new(run))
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
            let positional = file.starts_with("join") || file == "install/login_options.rs";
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

#[path = "repo_option_walk_tests.rs"]
mod walk;
use walk::refused_values;
