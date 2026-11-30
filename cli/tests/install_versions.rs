//! `coor install` version rules against the mock Cloudflare API: the rollback, no older version over a newer one, and no replace of a Worker that coor did not install; rules from NeoTech/agent-swarm#23 and NeoTech/agent-swarm#20 (section 3).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::install::{metadata_of, no_ids, scripts, Fixture, WORKER};
use serde_json::json;

/// The rolling version of the build (NeoTech/agent-swarm#23).
const VERSION: &str = coor::VERSION;

#[test]
fn rollback_activates_the_version_that_was_active_before_the_last_install() {
    let fx = Fixture::new();
    assert_eq!(fx.install(&[]).code, Some(0));
    // A first install has no previous version.
    let run = fx.install(&["--rollback"]);
    assert_eq!(run.code, Some(2));
    assert!(
        run.stderr.contains("records no previous version"),
        "{}",
        run.stderr
    );
    let first = fx.cf.with_script(WORKER, |s| s.active().id.clone());
    assert_eq!(fx.install(&[]).code, Some(0));
    let second = fx.cf.with_script(WORKER, |s| s.active().id.clone());
    assert_ne!(first, second);
    let calls = fx.cf.lines().len();
    let run = fx.install(&["--rollback"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let s = scripts();
    assert_eq!(
        no_ids(&fx.cf.lines()[calls..]),
        [
            format!("GET {s}/{WORKER}/deployments"),
            format!("GET {s}/{WORKER}/versions/<id>"),
            format!("POST {s}/{WORKER}/deployments")
        ]
    );
    let body = fx.cf.requests().last().unwrap().json();
    assert_eq!(body["strategy"], "percentage");
    assert_eq!(
        body["versions"],
        json!([{"version_id": first, "percentage": 100}])
    );
    assert_eq!(fx.cf.with_script(WORKER, |s| s.active().id.clone()), first);
    assert!(
        run.stdout
            .contains(&format!("now runs the version id {first}")),
        "{}",
        run.stdout
    );
    // The Worker does not exist: the API error is shown, and nothing is changed.
    let run = fx.install(&["--rollback", "--name", "other-broker"]);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains("HTTP 404, code 10007"),
        "{}",
        run.stderr
    );
}

#[test]
fn an_older_version_is_not_deployed_over_a_newer_one_unless_forced() {
    let fx = Fixture::new();
    assert_eq!(fx.install(&[]).code, Some(0));
    fx.cf
        .with_script(WORKER, |s| s.set_var("COOR_VERSION", "999.0.0"));
    let calls = fx.cf.lines().len();
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(2));
    assert!(
        run.stderr
            .contains("has the version 999.0.0, which is newer than this coor"),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("--force"), "{}", run.stderr);
    assert!(
        fx.cf.lines()[calls..].iter().all(|l| l.starts_with("GET ")),
        "a refused install changes nothing"
    );
    assert_eq!(fx.cf.with_script(WORKER, |s| s.uploads.len()), 1);
    let run = fx.install(&["--force"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(
        fx.cf
            .with_script(WORKER, |s| s.var("COOR_VERSION"))
            .as_deref(),
        Some(VERSION)
    );
    // A version text that is not a version is refused too.
    fx.cf
        .with_script(WORKER, |s| s.set_var("COOR_VERSION", "newest"));
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(2));
    assert!(run.stderr.contains("is not a version"), "{}", run.stderr);
}

#[test]
fn a_worker_that_coor_did_not_install_is_not_replaced_unless_forced() {
    let fx = Fixture::new();
    fx.cf
        .state
        .scripts
        .lock()
        .unwrap()
        .entry(WORKER.to_string())
        .or_default();
    fx.cf.with_script(WORKER, |s| {
        s.versions.push(common::cloudflare::Version {
            id: "foreign-1".into(),
            bindings: vec![],
        });
        s.deployments.push("foreign-1".into());
    });
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(2));
    assert!(
        run.stderr.contains("that coor did not install"),
        "{}",
        run.stderr
    );
    assert!(
        fx.admin_secret().is_none(),
        "a refused install writes no secret file"
    );
    assert_eq!(fx.cf.with_script(WORKER, |s| s.uploads.len()), 0);
    // A migration tag that this coor does not know is refused, also with --force.
    fx.cf
        .with_script(WORKER, |s| s.migration_tag = Some("v7".into()));
    let run = fx.install(&["--force"]);
    assert_eq!(run.code, Some(2));
    assert!(run.stderr.contains("migration tag"), "{}", run.stderr);
    fx.cf.with_script(WORKER, |s| s.migration_tag = None);
    assert_eq!(fx.install(&["--force"]).code, Some(0));
    assert_eq!(metadata_of(&fx, 0)["migrations"]["new_tag"], "v1");
}

/// NeoTech/agent-swarm#23: the rolling version `<base>-dev.<N>+<commit>`
/// has the order of `<N>`, and the release `<base>` is newer than it.
#[test]
fn a_rolling_version_with_a_later_commit_count_is_newer() {
    let fx = Fixture::new();
    assert_eq!(fx.install(&[]).code, Some(0));
    let deployed = |text: &str| {
        fx.cf
            .with_script(WORKER, |s| s.set_var("COOR_VERSION", text))
    };
    // A tagged build has no rolling part: the order of its numbers is in
    // `an_older_version_is_not_deployed_over_a_newer_one_unless_forced`.
    if let Some((base, rest)) = VERSION.split_once("-dev.") {
        let count: u64 = rest.split('+').next().unwrap().parse().unwrap();
        for newer in [
            format!("{base}-dev.{}+0000000", count + 1),
            base.to_string(),
        ] {
            deployed(&newer);
            let run = fx.install(&[]);
            assert_eq!(run.code, Some(2), "{newer}: {}", run.stderr);
            assert!(
                run.stderr.contains(&format!(
                    "has the version {newer}, which is newer than this coor ({VERSION})"
                )),
                "{}",
                run.stderr
            );
        }
        // The same commit count on a different commit is not newer.
        deployed(&format!("{base}-dev.{count}+0000000"));
        assert_eq!(fx.install(&[]).code, Some(0));
        if count > 0 {
            deployed(&format!("{base}-dev.{}+0000000", count - 1));
            assert_eq!(fx.install(&[]).code, Some(0));
        }
    }
    deployed("0.0.1-dev.999999+0000000");
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(
        fx.cf
            .with_script(WORKER, |s| s.var("COOR_VERSION"))
            .as_deref(),
        Some(VERSION),
        "the install records the rolling version"
    );
}

#[test]
fn a_worker_build_of_a_different_version_is_refused_unless_forced() {
    let fx = Fixture::new();
    fx.write_bundle_version("0.0.1-dev.1+0000000");
    for args in [&[][..], &["--dry-run"][..]] {
        let run = fx.install(args);
        assert_eq!(run.code, Some(2), "{}", run.stderr);
        assert!(
            run.stderr.contains(&format!(
                "has the version 0.0.1-dev.1+0000000, and this coor has the version {VERSION}"
            )),
            "{}",
            run.stderr
        );
        assert!(run.stderr.contains("--force"), "{}", run.stderr);
    }
    assert!(
        fx.cf.requests().is_empty(),
        "a refused install makes no call"
    );
    let run = fx.install(&["--force"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stderr.contains("--force deploys it"), "{}", run.stderr);
    assert_eq!(
        fx.cf
            .with_script(WORKER, |s| s.var("COOR_VERSION"))
            .as_deref(),
        Some("0.0.1-dev.1+0000000")
    );
    // A build folder from before this rule has no version.json.
    std::fs::remove_file(fx.bundle.join("version.json")).unwrap();
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stderr.contains("has no version.json"), "{}", run.stderr);
}
