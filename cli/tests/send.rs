//! `coor send` against the local mock broker: stored answer, retry key, clean errors, credentials file mode; behaviour from NeoTech/agent-swarm#3 and docs/protocol.md (sections 4, 6 and 11).
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::run::coor;
use common::{free_addr, write_credentials, Broker};
use serde_json::Value;

fn one_line(text: &str) -> bool {
    text.ends_with('\n') && text.trim_end_matches('\n').lines().count() == 1
}

#[test]
fn send_stores_the_message_and_prints_it_with_its_seq() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    let run = coor(
        &home,
        &["send", "--to", "group:worker", "main", "is", "green"],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.seqs(), vec![1]);
    assert_eq!(run.stderr, "");
    let posts = broker.state.posts.lock().unwrap().clone();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0]["to"], "group:worker");
    assert_eq!(posts[0]["kind"], "msg");
    assert_eq!(posts[0]["body"], "main is green");
    let nonce = posts[0]["nonce"].as_str().unwrap();
    assert!(nonce.len() >= 8 && nonce.len() <= 64);
    assert_eq!(
        posts[0].as_object().unwrap().len(),
        4,
        "only the client fields"
    );
    // The token is in the Authorization header (the broker accepted it) and
    // nowhere else: not in the URL and not in the output.
    let lines = broker.state.request_lines.lock().unwrap().clone();
    assert_eq!(
        lines,
        vec![
            "GET /health HTTP/1.1",
            "POST /v1/channels/NeoTech/Camcraft/messages HTTP/1.1"
        ]
    );
    assert!(!run.stdout.contains(broker.token()));
}

#[test]
fn default_address_is_all() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    let run = coor(&home, &["send", "hello"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let stored: Value = serde_json::from_str(run.stdout.trim()).unwrap();
    assert_eq!(stored["to"], "all");
    assert_eq!(stored["body"], "hello");
}

#[test]
fn a_lost_answer_is_sent_again_with_the_same_retry_key_and_stored_one_time() {
    let broker = Broker::start();
    broker
        .state
        .drop_posts
        .store(1, std::sync::atomic::Ordering::SeqCst);
    let home = broker.home("m5-worker-2");
    let run = coor(&home, &["send", "no duplicate"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.seqs(), vec![1]);
    let posts = broker.state.posts.lock().unwrap().clone();
    assert_eq!(posts.len(), 2, "one retry");
    assert_eq!(posts[0]["nonce"], posts[1]["nonce"]);
    assert_eq!(
        broker.state.log.lock().unwrap().len(),
        1,
        "no duplicate in the log"
    );
}

#[test]
fn broker_down_gives_exit_6_and_one_stderr_line() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    let url = format!("http://{}", free_addr());
    common::run::credentials_for(&home, &url);
    let run = coor(&home, &["send", "--worker-url", &url, "hello"]);
    assert_eq!(run.code, Some(6));
    assert_eq!(run.stdout, "");
    assert!(run
        .stderr
        .contains("cannot read the broker health response"));
    assert!(!run.stderr.contains("--nonce "));
    assert!(one_line(&run.stderr), "{}", run.stderr);
    assert!(!run.stderr.contains(broker.token()));
}

#[test]
fn a_refused_token_gives_exit_1_with_the_broker_code() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    write_credentials(&home, "token = \"wrong-token-value\"\n", 0o600);
    let run = coor(&home, &["send", "hello"]);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains("HTTP 401 unauthorized"),
        "{}",
        run.stderr
    );
    assert!(one_line(&run.stderr));
    assert!(!run.stderr.contains("wrong-token-value"));
    assert_eq!(broker.state.posts.lock().unwrap().len(), 0);
}

#[cfg(unix)]
#[test]
fn credentials_that_other_users_can_read_are_refused() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    let line = format!("token = \"{}\"\n", broker.token());
    for mode in [0o644, 0o640, 0o604, 0o660] {
        write_credentials(&home, &line, mode);
        let run = coor(&home, &["send", "hello"]);
        assert_eq!(run.code, Some(2), "mode {mode:o}");
        assert!(run.stderr.contains("chmod 600"), "{}", run.stderr);
        assert!(
            run.stderr.contains(&format!("{mode:04o}")),
            "{}",
            run.stderr
        );
        assert!(!run.stderr.contains(broker.token()));
        assert!(one_line(&run.stderr));
    }
    assert!(
        broker.state.request_lines.lock().unwrap().is_empty(),
        "no request with a bad file"
    );
    for mode in [0o600, 0o400] {
        write_credentials(&home, &line, 0o600);
        write_credentials(&home, &line, mode);
        assert_eq!(
            coor(&home, &["send", "hello"]).code,
            Some(0),
            "mode {mode:o}"
        );
    }
}

#[test]
fn a_missing_or_damaged_credentials_file_never_shows_its_content() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    for text in [
        "not-toml-secret-abc123",
        "token = 5\n",
        "token = \"has space-secret-abc123\"\n",
        "other = \"secret-abc123\"\n",
        "token = \"\"\n",
    ] {
        write_credentials(&home, text, 0o600);
        let run = coor(&home, &["send", "hello"]);
        assert_eq!(run.code, Some(2), "{text:?}");
        assert!(run.stderr.contains("is not valid"), "{}", run.stderr);
        assert!(!run.stderr.contains("secret-abc123"), "{}", run.stderr);
    }
    std::fs::remove_file(home.join("credentials")).unwrap();
    let run = coor(&home, &["send", "hello"]);
    assert_eq!(run.code, Some(2));
    assert!(run.stderr.contains("no credentials file"), "{}", run.stderr);
}

#[test]
fn a_bad_worker_url_gives_exit_2_and_one_clear_line() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    for url in [
        "ftp://example.com",
        "example.com",
        "http://example.com",
        "https://user:pw@example.com",
        "https://example.com/?token=abc",
        "https://",
        "not a url",
    ] {
        for command in ["send", "monitor"] {
            let mut args = vec![command, "--worker-url", url];
            if command == "send" {
                args.push("hello");
            }
            let run = coor(&home, &args);
            assert_eq!(run.code, Some(2), "{command} {url}");
            assert!(
                run.stderr
                    .starts_with(&format!("coor {command}: bad worker_url")),
                "{}",
                run.stderr
            );
            assert!(one_line(&run.stderr), "{}", run.stderr);
        }
    }
    assert!(broker.state.request_lines.lock().unwrap().is_empty());
}

#[test]
fn bad_input_is_refused_before_any_request() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    let long = "x".repeat(8193);
    for args in [
        vec!["send"],
        vec!["send", "--to", "Everyone!", "hello"],
        vec!["send", long.as_str()],
        vec!["send", "--channel", "nochannel", "hello"],
        vec!["send", "--bogus", "hello"],
    ] {
        let run = coor(&home, &args);
        assert_eq!(run.code, Some(2), "{:?}", &args[..args.len().min(3)]);
        assert!(one_line(&run.stderr));
    }
    assert!(broker.state.request_lines.lock().unwrap().is_empty());
}

#[test]
fn flags_override_the_file() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    std::fs::write(
        home.join("config.toml"),
        "worker_url = \"https://wrong.invalid\"\nchannel = \"wrong/channel\"\n",
    )
    .unwrap();
    let url = broker.url();
    // The token is for the broker of the file until an entry names another (#649).
    let mut command = common::run::coor_command(&home, &["send", "hello"]);
    command
        .env("COOR_WORKER_URL", &url)
        .env("COOR_CHANNEL", "NeoTech/Camcraft");
    let run = common::run::finish(command.spawn().unwrap());
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(
        run.stderr.contains("https://wrong.invalid"),
        "{}",
        run.stderr
    );
    assert!(!run.stderr.contains(broker.token()));
    assert!(broker.state.log.lock().unwrap().is_empty());
    common::run::credentials_for(&home, &url);
    let run = coor(
        &home,
        &[
            "send",
            "--worker-url",
            &url,
            "--channel",
            "NeoTech/Camcraft",
            "hello",
        ],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let mut command = common::run::coor_command(&home, &["send", "from env"]);
    command
        .env("COOR_WORKER_URL", &url)
        .env("COOR_CHANNEL", "NeoTech/Camcraft");
    let run = common::run::finish(command.spawn().unwrap());
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(broker.state.log.lock().unwrap().len(), 2);
}

#[test]
fn a_failed_send_shows_its_retry_key_and_a_second_run_with_it_makes_no_duplicate() {
    let broker = Broker::start();
    // The broker stores the message, but each of the three answers is lost.
    broker
        .state
        .drop_posts
        .store(3, std::sync::atomic::Ordering::SeqCst);
    let home = broker.home("m5-worker-2");
    let failed = coor(&home, &["send", "--to", "group:worker", "only one time"]);
    assert_eq!(failed.code, Some(6));
    assert_eq!(failed.stdout, "");
    assert!(one_line(&failed.stderr), "{}", failed.stderr);
    assert!(
        failed
            .stderr
            .starts_with("coor send: the broker did not confirm the message"),
        "{}",
        failed.stderr
    );
    assert!(!failed.stderr.contains(broker.token()));
    let posts = broker.state.posts.lock().unwrap().clone();
    assert_eq!(posts.len(), 3);
    let nonce = posts[0]["nonce"].as_str().unwrap().to_string();
    assert!(
        failed.stderr.contains(&format!("--nonce {nonce};")),
        "{}",
        failed.stderr
    );
    assert_eq!(
        broker.state.log.lock().unwrap().len(),
        1,
        "stored, but the sender does not know"
    );
    // The caller runs the command again with the key from the stderr line.
    let again = coor(
        &home,
        &[
            "send",
            "--to",
            "group:worker",
            "--nonce",
            &nonce,
            "only one time",
        ],
    );
    assert_eq!(again.code, Some(0), "{}", again.stderr);
    assert_eq!(
        again.seqs(),
        vec![1],
        "the first stored message, not a new one"
    );
    assert_eq!(
        broker.state.log.lock().unwrap().len(),
        1,
        "no duplicate in the log"
    );
    // The same key with a different message is not a silent success.
    let other = coor(&home, &["send", "--nonce", &nonce, "a different message"]);
    assert_eq!(other.code, Some(2));
    assert_eq!(other.stdout, "");
    assert!(
        other
            .stderr
            .contains("a different message with this --nonce"),
        "{}",
        other.stderr
    );
    assert_eq!(broker.state.log.lock().unwrap().len(), 1);
}

#[test]
fn a_bad_retry_key_is_refused_before_any_request() {
    let broker = Broker::start();
    let home = broker.home("m5-worker-2");
    let long = "k".repeat(65);
    for key in ["short", "has space in it", "semi;colon;key", long.as_str()] {
        let run = coor(&home, &["send", "--nonce", key, "hello"]);
        assert_eq!(run.code, Some(2), "{key}");
        assert!(
            run.stderr.starts_with("coor send: bad --nonce"),
            "{}",
            run.stderr
        );
        assert!(one_line(&run.stderr));
    }
    assert!(broker.state.request_lines.lock().unwrap().is_empty());
    let run = coor(&home, &["send", "--nonce", "caller-key_01", "hello"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(
        broker.state.posts.lock().unwrap()[0]["nonce"],
        "caller-key_01"
    );
}

#[test]
fn an_incompatible_broker_receives_no_message() {
    let broker = Broker::start();
    let home = broker.home("worker");
    broker
        .state
        .health_protocol
        .store(2, std::sync::atomic::Ordering::SeqCst);

    let result = coor(&home, &["send", "do not send"]);
    assert_eq!(result.code, Some(1));
    assert!(result
        .stderr
        .contains("broker protocol 2 differs from CLI protocol 1"));
    assert!(result.stdout.is_empty());
    assert!(broker.state.posts.lock().unwrap().is_empty());
    assert_eq!(
        *broker.state.request_lines.lock().unwrap(),
        ["GET /health HTTP/1.1"]
    );
}
