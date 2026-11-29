//! `coor install` and the admin secret of a deployed Worker, against the mock Cloudflare API: no new secret over a live broker without `--force`, and the rollback warning; rules from NeoTech/agent-swarm#4 and AGENTS.md ("correct or visibly refuse"). A Worker secret is a part of a version (https://developers.cloudflare.com/workers/configuration/versions-and-deployments/).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::install::{metadata_of, Fixture, WORKER};
use serde_json::json;

const NEW_SECRET_FLAG: &str = "COOR_ADMIN_SECRET_NEW";

fn has_flag(fx: &Fixture, upload: usize) -> bool {
    metadata_of(fx, upload)["bindings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|b| b["name"] == NEW_SECRET_FLAG)
}

fn worker_secret(fx: &Fixture) -> Option<String> {
    fx.cf.with_script(WORKER, |s| s.var("COOR_ADMIN_SECRET"))
}

#[test]
fn a_new_admin_secret_for_a_deployed_worker_is_refused_unless_forced() {
    let fx = Fixture::new();
    assert_eq!(fx.install(&[]).code, Some(0));
    let first = fx.admin_secret().unwrap();
    // A different machine: the settings folder has no credentials-admin.
    std::fs::remove_file(fx.home.join("credentials-admin")).unwrap();
    let calls = fx.cf.lines().len();
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("is deployed, and this settings folder has no admin secret"),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("--force"), "{}", run.stderr);
    assert!(
        fx.cf.lines()[calls..].iter().all(|l| l.starts_with("GET ")),
        "a refused install changes nothing"
    );
    assert!(
        fx.admin_secret().is_none(),
        "a refused install writes no secret file"
    );
    assert_eq!(fx.cf.with_script(WORKER, |s| s.uploads.len()), 1);
    assert_eq!(
        worker_secret(&fx),
        Some(first.clone()),
        "the live secret stays"
    );
    // The dry run makes no secret, so it is not refused.
    assert_eq!(fx.install(&["--dry-run"]).code, Some(0));
    assert!(fx.admin_secret().is_none());

    let run = fx.install(&["--force"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("--force made a new one, and it replaces the admin secret"),
        "{}",
        run.stderr
    );
    let second = fx.admin_secret().unwrap();
    assert_ne!(second, first);
    assert_eq!(worker_secret(&fx), Some(second.clone()));
    assert!(
        metadata_of(&fx, 1)["bindings"]
            .as_array()
            .unwrap()
            .contains(&json!({"type": "plain_text", "name": NEW_SECRET_FLAG, "text": "1"})),
        "the Worker records that this install made a new admin secret"
    );
    // The next update keeps the secret and records no new one.
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!has_flag(&fx, 2));
    assert_eq!(worker_secret(&fx), Some(second));
}

#[test]
fn a_first_install_and_an_update_record_no_new_admin_secret() {
    let fx = Fixture::new();
    assert_eq!(fx.install(&[]).code, Some(0));
    assert_eq!(fx.install(&[]).code, Some(0));
    assert!(!has_flag(&fx, 0) && !has_flag(&fx, 1));
    let run = fx.install(&["--rollback"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!run.stderr.contains("warning"), "{}", run.stderr);
}

#[test]
fn rollback_warns_when_the_version_that_comes_back_has_a_different_admin_secret() {
    let fx = Fixture::new();
    assert_eq!(fx.install(&[]).code, Some(0));
    let first = fx.admin_secret().unwrap();
    std::fs::remove_file(fx.home.join("credentials-admin")).unwrap();
    assert_eq!(fx.install(&["--force"]).code, Some(0));
    let second = fx.admin_secret().unwrap();
    assert_eq!(worker_secret(&fx), Some(second.clone()));

    let run = fx.install(&["--rollback"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stdout.contains("rolled back"), "{}", run.stdout);
    assert!(
        run.stderr
            .contains("warning: the install that is now rolled back made a new admin secret"),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("credentials-admin"), "{}", run.stderr);
    // The mock keeps a secret with its version, as Cloudflare does: the
    // file of this folder does not agree with the broker now.
    assert_eq!(worker_secret(&fx), Some(first));
    assert_eq!(fx.admin_secret().unwrap(), second);
    // The instruction of the warning: a new install sets the secret of this folder.
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(worker_secret(&fx), Some(second));
}
