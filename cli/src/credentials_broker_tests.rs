//! The broker of each stored credential (NeoTech/agent-swarm#649), with temporary private files.

use std::path::PathBuf;

use super::super::{
    load_admin, load_channel, load_console, store_channel, store_console, store_runner, Token,
};
use super::*;
use crate::install::secret_file::write_new_private;

const ONE: &str = "https://one.example";
const TWO: &str = "https://two.example";

fn home(name: &str, config: Option<&str>, credentials: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("coor-brokers-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    if let Some(worker) = config {
        set_config(&home, worker);
    }
    if !credentials.is_empty() {
        write_new_private(&home.join(CREDENTIALS_FILE), credentials).unwrap();
    }
    home
}

fn set_config(home: &Path, worker: &str) {
    std::fs::write(
        home.join(CONFIG_FILE),
        format!("worker_url = \"{worker}\"\n"),
    )
    .unwrap();
}

fn at(url: &str) -> Endpoint {
    Endpoint::parse(url).unwrap()
}

fn repo(name: &str) -> Channel {
    Channel::parse(name).unwrap()
}

fn token(text: &str) -> Token {
    Token::new(text).unwrap()
}

/// All credentials of a folder as an older coor wrote it.
const OLD: &str = "token = \"FAKE-line\"\nadmin_secret = \"FAKE-admin\"\n[tokens]\n\"Test/Repo\" = \"FAKE-agent\"\n[console_tokens]\n\"test/repo\" = \"FAKE-console\"\n[runner_tokens]\n";

/// Each loader gives its credential to `url`, or refuses with the broker names.
fn assert_loads(home: &Path, url: &str, ok: bool) {
    let (channel, other) = (repo("test/repo"), repo("test/other"));
    for (name, result) in [
        ("tokens", load_channel(home, &channel, &at(url))),
        ("token", load_channel(home, &other, &at(url))),
        ("admin", load_admin(home, &channel, &at(url))),
        ("console", load_console(home, &channel, &at(url))),
    ] {
        match result {
            Ok(_) => assert!(ok, "{name} goes to {url}"),
            Err(err) => {
                let text = err.to_string();
                assert!(!ok, "{name}: {text}");
                assert!(text.contains("is for the broker https://"), "{text}");
                assert!(text.contains("[brokers]"), "{text}");
                assert!(!text.contains("FAKE"), "{text}");
            }
        }
    }
}

#[test]
fn a_stored_credential_goes_only_to_the_broker_that_made_it() {
    let home = home("stored", None, "");
    let channel = repo("Test/Repo");
    store_channel(&home, &channel, &at(ONE), &token("FAKE-agent")).unwrap();
    store_console(&home, &channel, &at(TWO), &token("FAKE-console")).unwrap();
    assert!(load_channel(&home, &channel, &at(ONE)).is_ok());
    assert!(load_channel(&home, &channel, &at(TWO)).is_err());
    assert!(load_console(&home, &channel, &at(TWO)).is_ok());
    assert!(load_console(&home, &channel, &at(ONE)).is_err());
    // The same broker in another spelling.
    assert!(load_channel(&home, &channel, &at("https://ONE.example:443/")).is_ok());
    for url in ["https://one.example:444", "https://one.example/other"] {
        assert!(load_channel(&home, &channel, &at(url)).is_err(), "{url}");
    }
    // A new token for the channel has the new broker.
    store_channel(&home, &channel, &at(TWO), &token("FAKE-next")).unwrap();
    assert!(load_channel(&home, &channel, &at(TWO)).is_ok());
    assert!(load_channel(&home, &channel, &at(ONE)).is_err());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_file_of_an_older_coor_belongs_to_the_broker_of_config_toml() {
    let home = home("older", Some(ONE), OLD);
    assert_loads(&home, ONE, true);
    assert_loads(&home, TWO, false);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_file_of_an_older_coor_without_config_toml_works_with_the_given_address() {
    let home = home("no-config", None, OLD);
    assert_loads(&home, ONE, true);
    assert!(has_unknown_broker(&home, &repo("test/repo")).unwrap());
    set_config(&home, ONE);
    assert!(!has_unknown_broker(&home, &repo("test/repo")).unwrap());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn the_credentials_keep_their_broker_when_config_toml_gets_another_one() {
    let home = home("keep", Some(ONE), OLD);
    keep_brokers(&home).unwrap();
    set_config(&home, TWO);
    assert_loads(&home, ONE, true);
    assert_loads(&home, TWO, false);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_store_keeps_the_broker_of_the_other_credentials() {
    let home = home("others", Some(ONE), OLD);
    let new = repo("test/new");
    store_channel(&home, &new, &at(TWO), &token("FAKE-new")).unwrap();
    // A runner token goes to GitHub: it has no broker.
    store_runner(&home, &new, "github_pat_FAKE").unwrap();
    set_config(&home, TWO);
    assert_loads(&home, ONE, true);
    assert_loads(&home, TWO, false);
    assert!(load_channel(&home, &new, &at(TWO)).is_ok());
    let text = std::fs::read_to_string(home.join(CREDENTIALS_FILE)).unwrap();
    let brokers = text.split_once("[brokers]").unwrap().1;
    assert_eq!(brokers.trim().lines().count(), 5, "{brokers}");
    std::fs::remove_dir_all(home).unwrap();
}

/// An older coor reads the file: it knows no `brokers` and ignores it. When it
/// writes the file, the table is gone, and config.toml names the broker again.
#[test]
fn an_older_coor_reads_the_new_file() {
    #[derive(serde::Deserialize)]
    struct Older {
        tokens: std::collections::BTreeMap<String, String>,
    }
    let home = home("reads", None, "");
    store_channel(&home, &repo("test/repo"), &at(ONE), &token("FAKE")).unwrap();
    let text = std::fs::read_to_string(home.join(CREDENTIALS_FILE)).unwrap();
    let older: Older = toml::from_str(&text).unwrap();
    assert_eq!(older.tokens["test/repo"], "FAKE");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn an_entry_that_is_no_address_is_refused() {
    let text = "token = \"FAKE\"\n[brokers]\ntoken = \"one\"\n";
    let home = home("bad", Some(ONE), text);
    let err = load_channel(&home, &repo("test/repo"), &at(ONE)).unwrap_err();
    assert!(err.to_string().contains("not a broker address"), "{err}");
    std::fs::remove_dir_all(home).unwrap();
}
