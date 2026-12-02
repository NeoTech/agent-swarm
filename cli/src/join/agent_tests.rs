//! Join agent_id replacement tests for issue #243; local files only, no external account.

use super::tests::temp;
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
    crate::credentials::store_channel(&home, &target, &old_token).unwrap();
    let config_before = std::fs::read(home.join(settings::CONFIG_FILE)).unwrap();
    let credentials_path = home.join(crate::credentials::CREDENTIALS_FILE);
    let credentials_before = std::fs::read(&credentials_path).unwrap();
    for new_id in ["gh-2.worker-b", "gh-2.worker-a"] {
        let mut signed_in = false;
        let result = onboard(
            options_for(repo),
            worker.into(),
            target.clone(),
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

fn options_for(repo: &str) -> Options {
    parse(&[repo.to_string()]).unwrap()
}
