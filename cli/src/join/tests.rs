//! Local onboarding and HTTP discovery tests for issue #75; no external account or user settings are used.

use super::*;
use std::io::{empty, sink, Read};
use std::net::TcpListener;
use std::path::PathBuf;

fn options(words: &[&str]) -> Options {
    parse(&words.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap()
}

pub(super) fn mock(status: u16, body: &str) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    let body = body.to_string();
    let task = std::thread::spawn(move || {
        let mut stream = crate::test_accept::accept_within_limit(&listener);
        let mut request = [0; 4096];
        let size = stream
            .read(&mut request)
            .expect("mock server: read failed or timed out");
        let request = String::from_utf8_lossy(&request[..size]);
        assert!(!request.to_ascii_lowercase().contains("authorization:"));
        write!(
            stream,
            "HTTP/1.1 {status} Mock\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    (url, task)
}

#[test]
fn discovery_found_missing_and_https_only_with_http_mock() {
    for (status, body, succeeds) in [
        (
            200,
            "worker_url = \"https://broker.example\"\nchannel = \"other/repo\"",
            true,
        ),
        (404, "missing", false),
        (200, "worker_url = \"http://127.0.0.1\"", false),
        (200, "worker_url = [", false),
        (
            200,
            "worker_url = \"https://broker.example\"\nchannel = \"bad\"",
            false,
        ),
        (302, "redirect", false),
        (403, "private", false),
        (500, "unavailable", false),
    ] {
        let (url, task) = mock(status, body);
        let result = discover(&options(&["example/repo"]), |requested| {
            assert_eq!(
                requested,
                "https://raw.githubusercontent.com/example/repo/HEAD/.coor.toml"
            );
            fetch(&url)
        });
        assert_eq!(result.is_ok(), succeeds);
        if let Ok((worker, channel)) = result {
            assert_eq!(worker, "https://broker.example");
            assert_eq!(channel.as_str(), "other/repo");
        }
        task.join().unwrap();
    }
    let error = discover(&options(&["example/repo"]), |_| Ok(None)).unwrap_err();
    assert!(error.to_string().contains("--worker-url"));
    let (url, task) = mock(200, &"x".repeat(16_385));
    assert!(fetch(&url).is_err());
    task.join().unwrap();
}

/// A repository name of the token form is refused before any request, and
/// the error does not echo it (#247).
#[test]
fn a_token_shaped_repository_name_is_refused_before_any_request() {
    let github = format!("gho_{}", "a1".repeat(18));
    let coor = format!("coor1.{}.{}", "0123456789abcdef", "A".repeat(43));
    for token in [&github, &coor] {
        let repo = format!("example/{token}");
        let words = vec![repo.clone()];
        let refused = |err: CoorError| {
            assert_eq!(err.exit_code(), 2, "{err}");
            assert!(!err.to_string().contains(token.as_str()));
        };
        refused(parse(&words).err().expect("parse refuses the name"));
        let direct = Options {
            repo: repo.clone(),
            ..Default::default()
        };
        refused(
            discover(&direct, |_| panic!("no request with a token in the URL"))
                .expect_err("discover refuses the name"),
        );
        refused(run(&words, &|_| None, &mut empty(), &mut sink(), &mut sink()).expect_err("join"));
    }
}

#[test]
fn explicit_address_skips_discovery_and_refuses_insecure_urls() {
    let result = discover(
        &options(&["example/repo", "--worker-url=https://override.example"]),
        |_| panic!("explicit address must not call GitHub"),
    )
    .unwrap();
    assert_eq!(result.0, "https://override.example");
    assert_eq!(result.1.as_str(), "example/repo");
    for address in [
        "http://127.0.0.1",
        "ftp://example.com",
        "https://user:password@example.com",
    ] {
        assert!(discover(
            &options(&["example/repo", "--worker-url", address]),
            |_| Ok(None)
        )
        .is_err());
    }
    for args in [
        vec![],
        vec!["../bad"],
        vec!["example/repo", "--role", "admin"],
        vec!["example/repo", "--agent", "broker"],
        vec!["example/repo", "--force=yes"],
    ] {
        assert!(parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()).is_err());
    }
}

pub(super) fn temp() -> PathBuf {
    let mut random = [0; 8];
    getrandom::fill(&mut random).unwrap();
    let path = std::env::temp_dir().join(format!("coor-join-{:x}", u64::from_ne_bytes(random)));
    std::fs::create_dir_all(&path).unwrap();
    path
}

// Each child has its own current folder. Parallel tests never change process state.
pub(super) fn isolated_project(test: &str) -> bool {
    if std::env::var_os("COOR_JOIN_TEST_PROJECT").is_some() {
        return true;
    }
    let project = temp();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .current_dir(&project)
        .env("COOR_JOIN_TEST_PROJECT", &project)
        .status()
        .unwrap();
    std::fs::remove_dir_all(project).unwrap();
    assert!(status.success(), "isolated onboarding test failed");
    false
}

#[test]
fn onboarding_writes_assigned_identity_and_project_skill_then_checks() {
    if !isolated_project(
        "join::tests::onboarding_writes_assigned_identity_and_project_skill_then_checks",
    ) {
        return;
    }
    let project = std::env::current_dir().unwrap();
    let user = temp();
    let home = user.join("settings");
    let env = |key: &str| match key {
        "HOME" => Some(user.to_string_lossy().into_owned()),
        // Explicit settings must win over inherited settings in doctor.
        "COOR_CHANNEL" => Some("wrong/repo".into()),
        _ => None,
    };
    let result = onboard(
        options(&[
            "example/repo",
            "--home",
            home.to_str().unwrap(),
            "--agent",
            "worker-1",
            "--role",
            "worker",
        ]),
        (
            "https://broker.example".into(),
            channel("example/repo").unwrap(),
        ),
        &env,
        &mut Vec::new(),
        |settings, alias, role, _, _| {
            assert_eq!(settings.home, home);
            assert_eq!(alias.as_deref(), Some("worker-1"));
            assert_eq!(role.as_deref(), Some("worker"));
            Ok(login::Identity {
                agent: "gh-123-worker-1".into(),
                role: "worker".into(),
                token: crate::credentials::Token::new(&format!(
                    "fake-{}",
                    home.file_name().unwrap().to_string_lossy()
                ))
                .unwrap(),
            })
        },
        |args, env, _| {
            let mut words = args.to_vec();
            words.push("check".into());
            let flags = crate::args::parse_send(&words).unwrap().overrides;
            let loaded = settings::load(&flags, env).unwrap();
            assert_eq!(loaded.agent_id.as_deref(), Some("gh-123-worker-1"));
            assert_eq!(loaded.channel.as_str(), "example/repo");
            assert!(
                crate::credentials::load_channel(&home, &loaded.channel, &loaded.endpoint).is_ok()
            );
            assert_eq!(
                std::fs::read_to_string(project.join(skill::DEFAULT_FOLDER).join(skill::FILE_NAME))
                    .unwrap(),
                skill::skill_text()
            );
            assert!(!user.join(skill::DEFAULT_FOLDER).exists());
            assert!(!home.join(skill::DEFAULT_FOLDER).exists());
            Ok("Channel notes (test)\n".into())
        },
        |_| None,
    )
    .unwrap();
    assert_eq!(
        result,
        "Connected to example/repo as gh-123-worker-1 (worker). Agents: run coor monitor.\nChannel notes (test)\n"
    );
    assert!(!result.contains("fake-"));
    std::fs::remove_dir_all(user).unwrap();
}

#[test]
fn config_conflict_force_idempotence_and_competing_writer() {
    let home = temp();
    config::save(
        &home,
        None,
        "https://a.example",
        "example/repo",
        "gh-1",
        false,
    )
    .unwrap();
    let old = config::read(&home).unwrap().unwrap();
    assert!(config::check(Some(&old), "https://b.example", "example/repo", false).is_err());
    assert!(config::check(Some(&old), "https://a.example", "example/repo", false).is_ok());
    config::save(
        &home,
        Some(&old),
        "https://a.example",
        "example/repo",
        "gh-1",
        false,
    )
    .unwrap();
    assert_eq!(config::read(&home).unwrap().as_deref(), Some(old.as_str()));
    assert!(config::save(
        &home,
        None,
        "https://b.example",
        "example/repo",
        "gh-2",
        true
    )
    .is_err());
    config::save(
        &home,
        Some(&old),
        "https://b.example",
        "example/repo",
        "gh-2",
        true,
    )
    .unwrap();
    assert!(config::read(&home).unwrap().unwrap().contains("gh-2"));
    std::fs::remove_dir_all(home).unwrap();
    let partial = "worker_url = \"https://a.example\"\nchannel = \"example/repo\"\n";
    assert!(config::check(Some(partial), "https://a.example", "example/repo", false).is_err());
}

#[test]
fn join_writes_the_token_id_over_a_different_agent_id() {
    if !isolated_project("join::tests::join_writes_the_token_id_over_a_different_agent_id") {
        return;
    }
    let user = temp();
    let env = |key: &str| (key == "HOME").then(|| user.to_string_lossy().into_owned());
    let home = user.join(".coor");
    let (worker, repo) = ("https://broker.example", "example/repo");
    config::save(&home, None, worker, repo, "worker-short", false).unwrap();
    let mut diag = Vec::new();
    let result = onboard(
        options(&[repo]),
        (worker.into(), channel(repo).unwrap()),
        &env,
        &mut diag,
        |_, _, _, _, _| {
            Ok(login::Identity {
                agent: "gh-7.worker-short".into(),
                role: "worker".into(),
                token: crate::credentials::Token::new("fake-token-243").unwrap(),
            })
        },
        |_, _, _| Ok(String::new()),
        |_| Some("gh-7.worker-short".into()),
    );
    assert!(result.unwrap().contains("as gh-7.worker-short"));
    let text = config::read(&home).unwrap().unwrap();
    assert_eq!(
        config::old_agent(Some(&text)).as_deref(),
        Some("gh-7.worker-short")
    );
    let diag = String::from_utf8(diag).unwrap();
    assert!(
        diag.contains("agent_id worker-short in config.toml becomes gh-7.worker-short"),
        "{diag}"
    );
    std::fs::remove_dir_all(user).unwrap();
}

#[test]
fn conflicts_precede_sign_in_and_failures_do_not_report_success() {
    if !isolated_project(
        "join::tests::conflicts_precede_sign_in_and_failures_do_not_report_success",
    ) {
        return;
    }
    let user = temp();
    let env = |key: &str| (key == "HOME").then(|| user.to_string_lossy().into_owned());
    let home = user.join(".coor");
    config::save(
        &home,
        None,
        "https://other.example",
        "other/repo",
        "gh-1",
        false,
    )
    .unwrap();
    let result = onboard(
        options(&["example/repo"]),
        (
            "https://broker.example".into(),
            channel("example/repo").unwrap(),
        ),
        &env,
        &mut Vec::new(),
        |_, _, _, _, _| panic!("conflict must precede sign-in"),
        |_, _, _| panic!("no check after conflict"),
        |_| None,
    );
    assert!(result.unwrap_err().to_string().contains("--force"));
    let old = config::read(&home).unwrap();
    let result = onboard(
        options(&["example/repo", "--force"]),
        (
            "https://broker.example".into(),
            channel("example/repo").unwrap(),
        ),
        &env,
        &mut Vec::new(),
        |_, _, _, _, _| Err(CoorError::Transport("authorization denied".into())),
        |_, _, _| panic!("no check after denied sign-in"),
        |_| None,
    );
    assert!(result.is_err());
    assert_eq!(config::read(&home).unwrap(), old);
    let result = onboard(
        options(&["example/repo", "--force"]),
        (
            "https://broker.example".into(),
            channel("example/repo").unwrap(),
        ),
        &env,
        &mut Vec::new(),
        |_, _, _, _, _| {
            let mut bytes = [0; 16];
            getrandom::fill(&mut bytes).unwrap();
            let fake: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            Ok(login::Identity {
                agent: "gh-1".into(),
                role: "reader".into(),
                token: crate::credentials::Token::new(&fake).unwrap(),
            })
        },
        |_, _, _| Err(CoorError::Transport("doctor failed".into())),
        |_| None,
    );
    assert!(result.unwrap_err().to_string().contains("doctor failed"));
    std::fs::remove_dir_all(user).unwrap();
}

mod revoke;
