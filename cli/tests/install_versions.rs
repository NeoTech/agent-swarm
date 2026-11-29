//! `coor install` version rules against the mock Cloudflare API: the rollback, no older version over a newer one, and no replace of a Worker that coor did not install; rules from NeoTech/agent-swarm#23 and NeoTech/agent-swarm#20 (section 3).

mod common;

use common::install::{metadata_of, no_ids, scripts, Fixture, WORKER};
use serde_json::json;

const VERSION: &str = env!("CARGO_PKG_VERSION");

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
