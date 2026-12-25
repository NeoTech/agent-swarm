//! Secret rejection before outbox storage, using generated fake credentials and a loopback mock; docs/console.md.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use coor::{credentials, send, settings};

#[test]
fn recognized_secrets_never_create_an_outbox_entry() {
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).unwrap();
    let suffix: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let broker = common::Broker::start();
    let home = broker.home("operator");
    let flags = settings::Overrides {
        home: Some(home.to_string_lossy().into_owned()),
        ..settings::Overrides::default()
    };
    let config = settings::load(&flags, &|_| None).unwrap();
    let token = credentials::load_channel(&home, &config.channel, &config.endpoint).unwrap();
    let mut secrets = vec![format!("coor1.{}.{}", &suffix[..16], &suffix[..43])];
    for prefix in ["gho_", "ghu_", "ghp_", "ghs_", "ghr_", "github_pat_"] {
        secrets.push(format!("{prefix}{suffix}"));
    }
    for secret in secrets {
        let options = send::SendOptions::new("all", &format!("pasted {secret} in a message"));
        let mut output = Vec::new();
        let error = send::run(&config, &token, &options, &mut output).unwrap_err();
        assert_eq!(error.exit_code(), 2);
        assert!(!error.to_string().contains(&secret));
        assert!(output.is_empty());
        assert!(!home.join("outbox").exists());
    }
    assert!(broker.state.request_lines.lock().unwrap().is_empty());
    std::fs::remove_dir_all(home).unwrap();
}
