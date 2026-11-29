//! `coor install` refusals: the cloudflare.json file (file mode, form, entry name), a token on the command line, the API address, and the proof that the leak guard of each run works; rules from NeoTech/agent-swarm#4 and NeoTech/agent-swarm#19 (item 2).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::cloudflare::ACCOUNT_ID;
use common::install::{error_lines, fake_token, find_leak, Fixture};

const OTHER_ID: &str = "fedcba9876543210fedcba9876543210";

#[cfg(unix)]
#[test]
fn a_credentials_file_that_others_can_read_is_refused() {
    let fx = Fixture::new();
    for mode in [0o644, 0o640, 0o604, 0o660] {
        fx.write_accounts(&[("test", ACCOUNT_ID)], mode);
        for args in [&[][..], &["--dry-run"][..], &["--rollback"][..]] {
            let run = fx.install(args);
            assert_eq!(run.code, Some(2), "mode {mode:o}");
            assert!(
                run.stderr.contains(&format!("file mode {mode:04o}")),
                "{}",
                run.stderr
            );
            assert!(run.stderr.contains("chmod 600"), "{}", run.stderr);
        }
    }
    assert!(
        fx.cf.requests().is_empty(),
        "no call with a token from a file that others can read"
    );
    fx.write_accounts(&[("test", ACCOUNT_ID)], 0o600);
    assert_eq!(fx.install(&[]).code, Some(0));
}

/// Windows has no file mode bits. The behaviour that exists there: the
/// check is not done, one stderr note for each run says so, and no message
/// tells the person to run `chmod`.
#[cfg(not(unix))]
#[test]
fn a_system_without_file_modes_says_that_the_check_is_not_done() {
    let note = "the file permission check is not done on Windows";
    let fx = Fixture::new();
    let run = fx.install(&["--dry-run"]);
    assert_eq!(run.code, Some(0));
    assert!(run.stderr.contains(note), "{}", run.stderr);
    assert_eq!(fx.install(&[]).code, Some(0));
    // The second install reads two secret files, and the note comes one time.
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stderr.matches(note).count(), 1, "{}", run.stderr);
    assert!(
        run.stdout.contains("no file mode on Windows"),
        "{}",
        run.stdout
    );
    assert!(!run.stdout.contains("file mode 0600"), "{}", run.stdout);
    std::fs::remove_file(fx.home.join("cloudflare.json")).unwrap();
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(2));
    assert!(!run.stderr.contains("chmod"), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("keep it private in your user profile folder"),
        "{}",
        run.stderr
    );
}

#[test]
fn a_missing_or_bad_credentials_file_gives_a_clear_error_with_no_token() {
    let fx = Fixture::new();
    std::fs::remove_file(fx.home.join("cloudflare.json")).unwrap();
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(2));
    assert!(
        run.stderr.contains("no Cloudflare credentials file"),
        "{}",
        run.stderr
    );
    // The instruction for a system with file modes. The Windows text is in
    // `a_system_without_file_modes_says_that_the_check_is_not_done`.
    #[cfg(unix)]
    assert!(run.stderr.contains("chmod 600"), "{}", run.stderr);
    let token = &fx.token;
    let cases = [
        (format!("[{{\"name\": \"test\", \"api_token\": \"{token}\""), "is not valid JSON"),
        (format!("{{\"name\": \"test\", \"account_id\": \"{ACCOUNT_ID}\", \"api_token\": \"{token}\"}}"), "is not valid JSON"),
        ("[]".to_string(), "has no entry"),
        (format!("[{{\"name\": \"test\", \"account_id\": \"not-an-id\", \"api_token\": \"{token}\"}}]"), "no good \"account_id\""),
        (format!("[{{\"name\": \"test\", \"account_id\": \"{ACCOUNT_ID}\", \"token\": \"{token}\"}}]"), "no good \"api_token\""),
        (format!("[{{\"account_id\": \"{ACCOUNT_ID}\", \"api_token\": \"{token}\"}}]"), "no good \"name\""),
    ];
    for (text, expected) in cases {
        fx.write_cloudflare_file(&text, 0o600);
        // The guard of `install` fails the test if the output holds the token.
        let run = fx.install(&[]);
        assert_eq!(run.code, Some(2), "{expected}");
        assert!(run.stderr.contains(expected), "{}", run.stderr);
        // One error line. Windows adds its `note:` line about file modes.
        assert_eq!(error_lines(&run.stderr).len(), 1, "{}", run.stderr);
        assert_eq!(run.stdout, "");
    }
    assert!(fx.cf.requests().is_empty());
}

#[test]
fn the_account_flag_selects_one_entry() {
    let fx = Fixture::new();
    fx.write_accounts(&[("other", OTHER_ID), ("test", ACCOUNT_ID)], 0o600);
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(2));
    assert!(
        run.stderr
            .contains("has 2 entries; select one with --account <name>: other, test"),
        "{}",
        run.stderr
    );
    let run = fx.install(&["--account", "nobody-here"]);
    assert_eq!(run.code, Some(2));
    assert!(
        run.stderr
            .contains("no entry with the name of --account; the names are: other, test"),
        "{}",
        run.stderr
    );
    assert!(fx.cf.requests().is_empty());
    let run = fx.install(&["--account", "test"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(fx.cf.lines().iter().all(|line| line.contains(ACCOUNT_ID)));
    assert!(
        run.stdout.contains("to the account 'test'"),
        "{}",
        run.stdout
    );
    // The dry run of the other entry shows the other account id.
    let run = fx.install(&["--account", "other", "--dry-run"]);
    assert!(
        run.stdout.contains(&format!(
            "PUT /accounts/{OTHER_ID}/workers/scripts/coor-broker"
        )),
        "{}",
        run.stdout
    );
}

#[test]
fn no_option_takes_a_token() {
    let fx = Fixture::new();
    // This word is not the token of the fixture: a token never goes on a
    // command line, also not in a test.
    let word = "FAKE-argv-word-0123456789";
    for args in [
        &["--cf-token", word][..],
        &["--token", word][..],
        &[word][..],
        &["--account"][..],
    ] {
        let run = fx.install(args);
        assert_eq!(run.code, Some(2));
        assert!(!run.stderr.contains(word), "{}", run.stderr);
    }
    let help = fx.install(&["--help"]);
    assert_eq!(help.code, Some(0));
    assert!(
        help.stdout.contains("No option takes a token"),
        "{}",
        help.stdout
    );
    assert!(fx.cf.requests().is_empty());
}

#[test]
fn the_token_goes_to_cloudflare_or_to_a_loopback_address_only() {
    let fx = Fixture::new();
    let bundle = fx.bundle.to_string_lossy().into_owned();
    for url in [
        "http://203.0.113.9:80/client/v4",
        "https://api.example.com/client/v4",
        "http://127.0.0.1:80@example.com/",
    ] {
        let run = fx.coor(&["install", "--bundle", &bundle], Some(url));
        assert_eq!(run.code, Some(2), "{url}");
        assert!(
            run.stderr.contains("COOR_CF_API_URL is refused"),
            "{}",
            run.stderr
        );
    }
    // A loopback address with no listener: a connection error, one line.
    let dead = format!("http://{}/client/v4", common::free_addr());
    let run = fx.coor(&["install", "--bundle", &bundle], Some(&dead));
    assert_eq!(run.code, Some(1));
    // Windows puts its `note:` line about file modes before the error line.
    let errors = error_lines(&run.stderr);
    assert_eq!(errors.len(), 1, "{}", run.stderr);
    assert!(
        errors[0].starts_with("coor install: connection failed"),
        "{}",
        run.stderr
    );
    assert!(fx.admin_secret().is_none());
}

#[test]
fn a_missing_worker_build_is_a_clear_error() {
    let fx = Fixture::new();
    std::fs::remove_file(fx.bundle.join("index.js")).unwrap();
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(2));
    assert!(run.stderr.contains("no index.js"), "{}", run.stderr);
    assert!(run.stderr.contains("npm run build"), "{}", run.stderr);
    // A build with a subfolder of modules is not a flat bundle.
    std::fs::write(fx.bundle.join("index.js"), "export default {};\n").unwrap();
    std::fs::create_dir(fx.bundle.join("lib")).unwrap();
    std::fs::write(fx.bundle.join("lib").join("util.js"), "export {};\n").unwrap();
    let run = fx.install(&[]);
    assert_eq!(run.code, Some(2));
    assert!(
        run.stderr.contains("subfolder with module files"),
        "{}",
        run.stderr
    );
    assert!(fx.cf.requests().is_empty());
}

#[test]
fn the_leak_guard_finds_a_token_in_the_output() {
    let token = fake_token();
    let secrets = [("FAKE Cloudflare token", token.as_str())];
    let dirty = format!("error: bad token {token}\n");
    assert_eq!(
        find_leak(&[("stdout", "clean"), ("stderr", "clean")], &secrets),
        None
    );
    assert_eq!(
        find_leak(&[("stdout", "clean"), ("stderr", &dirty)], &secrets).as_deref(),
        Some("stderr holds the FAKE Cloudflare token")
    );
    assert_eq!(
        find_leak(&[("stdout", &dirty), ("stderr", "")], &secrets).as_deref(),
        Some("stdout holds the FAKE Cloudflare token")
    );
    assert_ne!(token, fake_token(), "each fixture has its own token");
}

/// Each install test runs the CLI through `Fixture::coor`, which has the
/// leak guard. A test file that starts the binary in a different way
/// fails here.
#[test]
fn each_install_test_runs_the_cli_through_the_leak_guard() {
    for (name, source) in [
        ("install.rs", include_str!("install.rs")),
        (
            "install_credentials.rs",
            include_str!("install_credentials.rs"),
        ),
        ("install_versions.rs", include_str!("install_versions.rs")),
        ("install_admin.rs", include_str!("install_admin.rs")),
    ] {
        for direct in [
            concat!("CARGO_BIN", "_EXE_coor"),
            concat!("coor_", "command("),
            concat!("run::", "coor("),
            concat!("Command::", "new("),
        ] {
            assert!(
                !source.contains(direct),
                "{name} starts the CLI without the leak guard ({direct})"
            );
        }
        assert!(source.contains("Fixture::new()"), "{name}");
    }
    let fixture = include_str!("common/install.rs");
    assert_eq!(
        fixture.matches(concat!("coor_", "command(")).count(),
        1,
        "the fixture has one place that starts the CLI"
    );
    // The guard reads the two streams of that run and stops the test.
    for needed in [
        "(\"stdout\", &run.stdout)",
        "(\"stderr\", &run.stderr)",
        "\"LEAK: {leak}",
    ] {
        assert!(fixture.contains(needed), "the leak guard lost: {needed}");
    }
}
