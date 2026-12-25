//! Join agent_id replacement tests for issue #243; local files only, no external account.

use super::tests::{isolated_project, temp};
use super::*;

#[test]
fn only_a_short_alias_becomes_its_token_id_without_force() {
    assert!(config::same_agent("gh-1.worker-a", "gh-1.worker-a"));
    assert!(config::same_agent("worker-a", "gh-12345.worker-a"));
    for (old, new) in [
        ("gh-1.worker-a", "gh-2.worker-b"),
        ("gh-1.worker-a", "gh-2.worker-a"),
        ("gh-1", "gh-1.gh-1"),
        ("worker-a", "gh-7.worker-b"),
        ("worker-a", "gh-.worker-a"),
        ("worker-a", "gh-x7.worker-a"),
        ("worker-a", "worker-b"),
        ("worker-a", "gh-7-worker-a"),
    ] {
        assert!(!config::same_agent(old, new), "{old} -> {new}");
    }
}

#[test]
fn a_different_issued_id_refuses_after_sign_in_and_writes_nothing() {
    let user = temp();
    let env = |key: &str| (key == "HOME").then(|| user.to_string_lossy().into_owned());
    let home = user.join(".coor");
    let (worker, repo) = ("https://broker.example", "example/repo");
    let target = channel(repo).unwrap();
    config::save(&home, None, worker, repo, "gh-1.worker-a", false).unwrap();
    let old_token = crate::credentials::Token::new("fake-token-old-243").unwrap();
    crate::credentials::store_channel(
        &home,
        &target,
        &Endpoint::parse(worker).unwrap(),
        &old_token,
    )
    .unwrap();
    let config_before = std::fs::read(home.join(settings::CONFIG_FILE)).unwrap();
    let credentials_path = home.join(crate::credentials::CREDENTIALS_FILE);
    let credentials_before = std::fs::read(&credentials_path).unwrap();
    for new_id in ["gh-2.worker-b", "gh-2.worker-a"] {
        let mut signed_in = false;
        let result = onboard(
            options_for(repo),
            (worker.into(), target.clone()),
            &env,
            &mut Vec::new(),
            |_, _, _, _, _| {
                signed_in = true;
                Ok(login::Identity {
                    agent: new_id.into(),
                    role: "worker".into(),
                    token: crate::credentials::Token::new("fake-token-new-243").unwrap(),
                })
            },
            |_, _, _| panic!("no check after a refused agent_id"),
            |_| Some("gh-1.worker-a".into()),
        );
        let error = result.unwrap_err().to_string();
        assert!(signed_in, "the refusal comes after sign-in");
        assert!(error.contains("--force"), "{error}");
        assert!(error.contains("gh-1.worker-a"), "{error}");
        assert!(!error.contains("fake-token"), "{error}");
        assert_eq!(
            std::fs::read(home.join(settings::CONFIG_FILE)).unwrap(),
            config_before
        );
        assert_eq!(
            std::fs::read(&credentials_path).unwrap(),
            credentials_before
        );
    }
    std::fs::remove_dir_all(user).unwrap();
}

#[test]
fn a_short_alias_keeps_the_account_of_the_stored_token() {
    assert!(config::same_account("gh-1.worker-a", Some("gh-1.worker-a")));
    assert!(config::same_account("gh-1.worker-a", Some("gh-1")));
    assert!(!config::same_account(
        "gh-2.worker-a",
        Some("gh-1.worker-a")
    ));
    assert!(!config::same_account(
        "gh-12.worker-a",
        Some("gh-1.worker-a")
    ));
    assert!(!config::same_account("gh-1.worker-a", Some("worker-a")));
    assert!(!config::same_account("gh-1.worker-a", None));
    // The join writes the project skill into the current folder on success.
    if !isolated_project("join::agent_tests::a_short_alias_keeps_the_account_of_the_stored_token") {
        return;
    }
    let user = temp();
    let env = |key: &str| (key == "HOME").then(|| user.to_string_lossy().into_owned());
    let home = user.join(".coor");
    let (worker, repo) = ("https://broker.example", "example/repo");
    let target = channel(repo).unwrap();
    config::save(&home, None, worker, repo, "worker-a", false).unwrap();
    let old_token = crate::credentials::Token::new("fake-token-old-243").unwrap();
    crate::credentials::store_channel(
        &home,
        &target,
        &Endpoint::parse(worker).unwrap(),
        &old_token,
    )
    .unwrap();
    let config_path = home.join(settings::CONFIG_FILE);
    let credentials_path = home.join(crate::credentials::CREDENTIALS_FILE);
    let before = (
        std::fs::read(&config_path).unwrap(),
        std::fs::read(&credentials_path).unwrap(),
    );
    let join = |new_id: &str, stored: Option<&str>, check: bool| {
        onboard(
            options_for(repo),
            (worker.into(), target.clone()),
            &env,
            &mut Vec::new(),
            |_, _, _, _, _| {
                Ok(login::Identity {
                    agent: new_id.into(),
                    role: "worker".into(),
                    token: crate::credentials::Token::new("fake-token-new-243").unwrap(),
                })
            },
            |_, _, _| {
                assert!(check, "no check after a refused agent_id");
                Ok(String::new())
            },
            |_| stored.map(str::to_owned),
        )
    };
    // Another GitHub account, or an unknown stored token: refused, no write.
    for stored in [Some("gh-1.worker-a"), None] {
        let error = join("gh-2.worker-a", stored, false)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("--force") && error.contains("worker-a"),
            "{error}"
        );
        assert!(!error.contains("fake-token"), "{error}");
        let after = (
            std::fs::read(&config_path).unwrap(),
            std::fs::read(&credentials_path).unwrap(),
        );
        assert_eq!(after, before);
    }
    // The same account takes the short alias (#243).
    assert!(join("gh-1.worker-a", Some("gh-1.worker-a"), true).is_ok());
    let text = config::read(&home).unwrap().unwrap();
    assert_eq!(
        config::old_agent(Some(&text)).as_deref(),
        Some("gh-1.worker-a")
    );
    std::fs::remove_dir_all(user).unwrap();
}

#[test]
fn an_empty_agent_id_is_a_conflict() {
    let empty = "worker_url = \"https://a.example\"\nchannel = \"example/repo\"\nagent_id = \"\"\n";
    assert!(config::check(Some(empty), "https://a.example", "example/repo", false).is_err());
}

fn options_for(repo: &str) -> Options {
    parse(&[repo.to_string()]).unwrap()
}
