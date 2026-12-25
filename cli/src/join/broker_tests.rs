//! `coor join` in a folder that has credentials (NeoTech/agent-swarm#649); no network, no user settings.

use super::tests::{isolated_project, temp};
use super::*;
use crate::credentials::{load_admin, load_channel, Token, CREDENTIALS_FILE};
use crate::install::secret_file::write_new_private;

const OLD: &str = "https://one.example";
const NEW: &str = "https://two.example";
const REPO: &str = "example/repo";

/// Join the broker `NEW`; the sign-in gives a new token.
fn join(home: &std::path::Path, words: &[&str], env: &[(&str, &str)]) -> Result<(), CoorError> {
    let mut all = vec![REPO, "--home", home.to_str().unwrap()];
    all.extend(words);
    let words: Vec<String> = all.iter().map(|word| word.to_string()).collect();
    onboard(
        parse(&words).unwrap(),
        (NEW.into(), channel(REPO).unwrap()),
        &|key| {
            env.iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| value.to_string())
        },
        &mut Vec::new(),
        |_, _, _, _, _| {
            Ok(login::Identity {
                agent: "gh-1".into(),
                role: "worker".into(),
                token: Token::new("FAKE-new").unwrap(),
            })
        },
        |_, _, _| Ok(String::new()),
        |_| None,
    )
    .map(|_| ())
}

#[test]
fn a_forced_join_keeps_the_broker_of_the_other_credentials() {
    if !isolated_project(
        "join::broker_tests::a_forced_join_keeps_the_broker_of_the_other_credentials",
    ) {
        return;
    }
    let home = temp();
    config::save(&home, None, OLD, REPO, "gh-1", false).unwrap();
    write_new_private(&home.join(CREDENTIALS_FILE), "admin_secret = \"FAKE\"\n").unwrap();
    join(&home, &["--force"], &[]).unwrap();
    let target = channel(REPO).unwrap();
    let (old, new) = (Endpoint::parse(OLD).unwrap(), Endpoint::parse(NEW).unwrap());
    assert!(load_channel(&home, &target, &new).is_ok());
    assert!(load_admin(&home, &target, &new).is_err());
    assert!(load_admin(&home, &target, &old).is_ok());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_discovered_broker_does_not_get_credentials_without_a_broker() {
    if !isolated_project(
        "join::broker_tests::a_discovered_broker_does_not_get_credentials_without_a_broker",
    ) {
        return;
    }
    let text = "token = \"FAKE\"\n";
    // The address of the user names the broker of the folder.
    for (words, env, with_config, ok) in [
        (vec![], vec![], false, false),
        (vec!["--force"], vec![], false, false),
        (vec!["--force"], vec![], true, false),
        (vec!["--worker-url", NEW], vec![], false, true),
        (vec![], vec![(settings::ENV_WORKER_URL, NEW)], false, true),
        (vec![], vec![(settings::ENV_WORKER_URL, OLD)], false, false),
    ] {
        let home = temp();
        let path = home.join(CREDENTIALS_FILE);
        write_new_private(&path, text).unwrap();
        if with_config {
            // A file with no broker address does not name the broker either.
            std::fs::write(home.join(settings::CONFIG_FILE), "agent_id = \"gh-1\"\n").unwrap();
        }
        let result = join(&home, &words, &env);
        assert_eq!(result.is_ok(), ok, "{words:?} {env:?} {result:?}");
        if let Err(err) = result {
            assert!(err.to_string().contains("--worker-url"), "{err}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
            assert_eq!(home.join(settings::CONFIG_FILE).exists(), with_config);
        }
        std::fs::remove_dir_all(home).unwrap();
    }
}
