//! `coor install` against the mock Cloudflare API: the upload, the secret, the token rule, the dry run and an API error; behaviour from NeoTech/agent-swarm#4.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::cloudflare::{ACCOUNT_ID, SUBDOMAIN};
use common::install::{
    error_lines, metadata_of, no_ids, scripts, update_lines, Fixture, AUTH_JS, INDEX_JS, WORKER,
};
use serde_json::json;

/// The rolling version of the build (NeoTech/agent-swarm#23).
const VERSION: &str = coor::VERSION;

#[test]
fn the_first_install_uploads_the_modules_the_binding_the_migration_and_the_secret() {
    let fx = Fixture::new();
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let s = scripts();
    assert_eq!(
        fx.cf.lines(),
        [
            format!("GET {s}"),
            format!("GET /accounts/{ACCOUNT_ID}/workers/subdomain"),
            format!("PUT {s}/{WORKER}"),
            format!("PUT {s}/{WORKER}/secrets"),
            format!("POST {s}/{WORKER}/subdomain")
        ]
    );
    // The upload: the metadata part and one ES module part for each file.
    let parts = fx.cf.with_script(WORKER, |s| s.uploads[0].clone());
    let names: Vec<&str> = parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["metadata", "index.js", "auth.js"]);
    assert_eq!(parts[0].content_type, "application/json");
    for (part, text) in [(&parts[1], INDEX_JS), (&parts[2], AUTH_JS)] {
        assert_eq!(part.content_type, "application/javascript+module");
        assert_eq!(part.filename.as_deref(), Some(part.name.as_str()));
        assert_eq!(String::from_utf8_lossy(&part.body), text);
    }
    let metadata = metadata_of(&fx, 0);
    assert_eq!(metadata["main_module"], "index.js");
    let bindings = metadata["bindings"].as_array().unwrap();
    assert!(bindings.contains(
        &json!({"type": "durable_object_namespace", "name": "CHANNEL", "class_name": "Channel"})
    ));
    assert!(
        bindings.contains(&json!({"type": "plain_text", "name": "COOR_VERSION", "text": VERSION}))
    );
    assert!(
        !bindings
            .iter()
            .any(|b| b["name"] == "COOR_PREVIOUS_VERSION_ID"),
        "a first install has no previous version"
    );
    let deployed_at = bindings
        .iter()
        .find(|b| b["name"] == "COOR_DEPLOYED_AT")
        .and_then(|b| b["text"].as_str())
        .expect("the install time");
    assert!(
        coor::install::clock::is_utc_text(deployed_at),
        "{deployed_at}"
    );
    assert!(
        run.stdout.contains(&format!(
            "with the version {VERSION} (2 modules) to the account 'test' at {deployed_at}"
        )),
        "{}",
        run.stdout
    );
    assert!(
        !bindings
            .iter()
            .any(|b| b["name"] == "COOR_ADMIN_SECRET_NEW"),
        "a first install replaces no admin secret"
    );
    assert!(
        !bindings.iter().any(|b| b["name"] == "COOR_DEV_AUTH"),
        "the local test identity is never deployed"
    );
    assert_eq!(
        metadata["migrations"],
        json!({"new_tag": "v1", "new_sqlite_classes": ["Channel"]})
    );
    assert_eq!(metadata["keep_bindings"], json!(["secret_text"]));
    // The secret: 64 random hexadecimal digits, only in the Worker secret and in the private file.
    let admin = fx.admin_secret().expect("credentials-admin");
    assert_eq!(admin.len(), 64);
    assert!(admin.bytes().all(|b| b.is_ascii_hexdigit()));
    let secret = fx.cf.requests()[3].json();
    assert_eq!(
        secret,
        json!({"name": "COOR_ADMIN_SECRET", "text": admin, "type": "secret_text"})
    );
    #[cfg(unix)]
    assert_eq!(
        common::install::mode_of(&fx.home.join("credentials-admin")),
        0o600
    );
    for (index, request) in fx.cf.requests().iter().enumerate() {
        assert_eq!(
            String::from_utf8_lossy(&request.body).contains(&admin),
            index == 3,
            "the admin secret goes only into the secrets call"
        );
    }
    assert_eq!(
        fx.cf.requests()[4].json(),
        json!({"enabled": true, "previews_enabled": false})
    );
    assert!(fx.cf.with_script(WORKER, |s| s.subdomain_enabled));
    // The output: the broker URL and no secret (the guard of `install` checks it).
    let url = format!("https://{WORKER}.{SUBDOMAIN}.workers.dev");
    assert!(
        run.stdout
            .lines()
            .any(|l| l == format!("broker URL: {url}")),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout.contains("previous version id: none"),
        "{}",
        run.stdout
    );
    assert_eq!(
        std::fs::read_to_string(fx.home.join("config.toml")).unwrap(),
        format!("worker_url = \"{url}\"\n")
    );
    // As `coor join` writes it: owner-only, and no partial file stays (#652).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::metadata(fx.home.join("config.toml")).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    }
    let names = std::fs::read_dir(&fx.home).unwrap();
    assert!(names
        .map(|entry| entry.unwrap().file_name())
        .all(|name| !name.to_string_lossy().starts_with("config.toml.")));
}

#[test]
fn a_second_install_keeps_the_secret_sends_no_migration_and_records_the_previous_version() {
    let fx = Fixture::new();
    assert_eq!(fx.install(&[]).code, Some(0));
    let admin = fx.admin_secret().unwrap();
    let before = fx.cf.with_script(WORKER, |s| s.active().id.clone());
    let first_calls = fx.cf.lines().len();
    let run = fx.install(&["--account", "test"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(no_ids(&fx.cf.lines()[first_calls..]), update_lines());
    let metadata = metadata_of(&fx, 1);
    assert!(
        metadata.get("migrations").is_none(),
        "a migration is applied one time"
    );
    assert!(metadata["bindings"].as_array().unwrap().contains(
        &json!({"type": "plain_text", "name": "COOR_PREVIOUS_VERSION_ID", "text": before})
    ));
    assert_eq!(fx.admin_secret().unwrap(), admin, "the admin secret stays");
    assert_eq!(
        fx.cf.with_script(WORKER, |s| s.var("COOR_ADMIN_SECRET")),
        Some(admin)
    );
    assert!(
        run.stdout
            .contains(&format!("previous version id: {before}")),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout
            .contains("config.toml exists and was not changed"),
        "{}",
        run.stdout
    );
}

#[test]
fn the_token_is_only_in_the_authorization_header() {
    let fx = Fixture::new();
    assert_eq!(fx.install(&[]).code, Some(0));
    assert_eq!(fx.install(&[]).code, Some(0));
    assert_eq!(fx.install(&["--rollback"]).code, Some(0));
    let requests = fx.cf.requests();
    assert_eq!(requests.len(), 5 + 7 + 3);
    for request in &requests {
        assert_eq!(
            request.header("Authorization"),
            Some(format!("Bearer {}", fx.token).as_str()),
            "{}",
            request.line()
        );
        assert!(
            !request.path.contains(&fx.token),
            "the path holds the token"
        );
        assert!(
            !String::from_utf8_lossy(&request.body).contains(&fx.token),
            "the body holds the token: {}",
            request.line()
        );
        for (name, value) in &request.headers {
            assert!(
                name.eq_ignore_ascii_case("Authorization") || !value.contains(&fx.token),
                "the header {name} holds the token"
            );
            assert!(!name.contains(&fx.token));
        }
        // A generic client name: no user or project detail.
        assert_eq!(
            request.header("User-Agent"),
            Some(concat!("coor/", env!("CARGO_PKG_VERSION")))
        );
    }
    // No file of the settings folder got the token, except the file of the user.
    for entry in std::fs::read_dir(&fx.home).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().unwrap() != "cloudflare.json" {
            assert!(
                !std::fs::read_to_string(&path).unwrap().contains(&fx.token),
                "{}",
                path.display()
            );
        }
    }
}

#[test]
fn dry_run_prints_method_and_path_and_makes_no_call() {
    let fx = Fixture::new();
    let run = fx.install(&["--dry-run"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(fx.cf.requests().is_empty(), "a dry run makes no call");
    assert!(
        fx.admin_secret().is_none(),
        "a dry run writes no secret file"
    );
    assert!(!fx.home.join("config.toml").exists());
    let calls: Vec<String> = run
        .stdout
        .lines()
        .filter(|l| l.starts_with("GET ") || l.starts_with("PUT ") || l.starts_with("POST "))
        .map(|l| l.split("  # ").next().unwrap().to_string())
        .collect();
    let dry: Vec<String> = calls
        .iter()
        .map(|l| l.replace("<active version id>", "<id>"))
        .collect();
    assert_eq!(
        dry,
        update_lines(),
        "the dry run shows the calls of a real update"
    );
    for line in run.stdout.lines() {
        let lower = line.to_ascii_lowercase();
        assert!(
            !lower.contains("authorization") && !lower.contains("bearer"),
            "a header in the dry run: {line}"
        );
    }
    assert!(
        run.stdout.contains("would upload 2 modules"),
        "{}",
        run.stdout
    );
    // The rollback has a dry run too.
    let run = fx.install(&["--rollback", "--dry-run"]);
    assert_eq!(run.code, Some(0));
    assert_eq!(
        run.stdout
            .lines()
            .filter(|l| l.starts_with("GET ") || l.starts_with("POST "))
            .count(),
        3
    );
    assert!(fx.cf.requests().is_empty());
}

#[test]
fn an_api_error_is_one_scrubbed_line_and_a_new_run_completes_the_install() {
    let fx = Fixture::new();
    // The mock puts the token into its error text, as a bad proxy could do.
    let echo = json!({"success": false, "errors": [{"code": 10000, "message": format!("Authentication error for {}", fx.token)}]});
    fx.cf.fail_next("/secrets", 403, echo);
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr
            .contains("HTTP 403, code 10000: Authentication error for <token>"),
        "{}",
        run.stderr
    );
    assert_eq!(error_lines(&run.stderr).len(), 1, "{}", run.stderr);
    let admin = fx
        .admin_secret()
        .expect("the secret file is written before the first change");
    // The next run uses the same secret and does not send the migration again.
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(fx.admin_secret().unwrap(), admin);
    assert_eq!(
        fx.cf.with_script(WORKER, |s| s.var("COOR_ADMIN_SECRET")),
        Some(admin)
    );
    assert!(metadata_of(&fx, 1).get("migrations").is_none());
}

#[test]
fn an_account_with_no_workers_dev_subdomain_is_refused_before_a_change() {
    let fx = Fixture::new();
    let s = scripts();
    let not_found = json!({"success": false, "errors": [{"code": 10007, "message": "not found"}]});
    let no_label = json!({"success": true, "errors": [], "result": {"subdomain": null}});
    for (status, answer) in [(404, not_found), (200, no_label)] {
        let calls = fx.cf.lines().len();
        fx.cf.fail_next("/workers/subdomain", status, answer);
        let run = fx.install(&[]);
        assert_eq!(run.code, Some(2), "{}", run.stderr);
        assert!(
            run.stderr
                .contains("the account has no workers.dev subdomain"),
            "{}",
            run.stderr
        );
        assert!(run.stderr.contains("Nothing was changed"), "{}", run.stderr);
        assert_eq!(
            fx.cf.lines()[calls..],
            [
                format!("GET {s}"),
                format!("GET /accounts/{ACCOUNT_ID}/workers/subdomain")
            ],
            "no upload, no secret and no route"
        );
    }
    assert!(fx.cf.state.scripts.lock().unwrap().is_empty());
    assert!(fx.admin_secret().is_none(), "no secret file");
    assert!(!fx.home.join("config.toml").exists());
    // A refused token is not a subdomain problem.
    let refused =
        json!({"success": false, "errors": [{"code": 10000, "message": "Authentication error"}]});
    fx.cf.fail_next("/workers/subdomain", 403, refused);
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains("HTTP 403, code 10000"),
        "{}",
        run.stderr
    );
    assert_eq!(fx.install(&[]).code, Some(0));
}
