//! `onboard` and the revoke of a new token that no file holds (#255), against a loopback mock of the broker (RFC 9112).

use super::*;
use crate::credentials::{load_channel, Token, CREDENTIALS_FILE};
use crate::issued::tests::{assert_self_revoke, broker, new_token, revoked};
use std::path::Path;

/// `coor join` against the broker at `base`. The sign-in tracks `token` as
/// `login::exchange` does, then runs `during` and gives the identity `agent`.
fn join_as(
    home: &Path,
    base: &str,
    agent: &str,
    token: &Token,
    during: impl FnOnce(),
    check: Result<String, CoorError>,
) -> Result<String, CoorError> {
    onboard(
        options(&["example/repo", "--home", home.to_str().unwrap()]),
        (base.into(), channel("example/repo").unwrap()),
        &|_| None,
        &mut Vec::new(),
        |settings, _, _, _, _| {
            crate::issued::track(&settings.endpoint, &settings.channel, token);
            during();
            Ok(login::Identity {
                agent: agent.into(),
                role: "worker".into(),
                token: token.clone(),
            })
        },
        |_, _, _| check,
        // No stored token to compare: these tests pin the revoke of the new token (#255).
        |_| None,
    )
}

fn write_config(home: &Path, base: &str, agent: &str) {
    config::save(home, None, base, "example/repo", agent, false).unwrap();
}

/// The `agent_id` refusal revokes the new token. A join that stores the token
/// sends no request: `onboard` keeps the identity until `store_channel`
/// returns, and a failure after the write keeps the token too.
#[test]
fn a_refused_agent_id_revokes_the_new_token_and_a_stored_token_is_kept() {
    if !isolated_project(
        "join::tests::revoke::a_refused_agent_id_revokes_the_new_token_and_a_stored_token_is_kept",
    ) {
        return;
    }
    let home = temp();
    let token = new_token();
    let (base, server) = broker(vec![revoked(&token)]);
    write_config(&home, &base, "gh-1");
    let old = config::read(&home).unwrap();

    let result = join_as(&home, &base, "gh-2", &token, || {}, Ok(String::new()));

    assert!(result.unwrap_err().to_string().contains("--force"));
    assert_self_revoke(&server.join().unwrap()[0], &token);
    assert_eq!(config::read(&home).unwrap(), old);
    assert!(!home.join(CREDENTIALS_FILE).exists());
    std::fs::remove_dir_all(home).unwrap();

    // The exits after the write: success, a failed check, and a failed skill
    // install (the project holds a different skill file).
    let failed = || Err(CoorError::Transport("doctor failed".into()));
    for (check, other_skill, error) in [
        (Ok(String::new()), false, None),
        (failed(), false, Some("doctor failed")),
        (Ok(String::new()), true, Some("differs from the skill")),
    ] {
        if other_skill {
            let file = Path::new(skill::DEFAULT_FOLDER).join(skill::FILE_NAME);
            std::fs::write(file, "a different skill\n").unwrap();
        }
        let home = temp();
        let token = new_token();
        // A revoke request would stay in the queue of this listener.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());

        let result = join_as(&home, &base, "gh-1", &token, || {}, check);

        match (result, error) {
            (Ok(_), None) => {}
            (Err(err), Some(part)) => assert!(err.to_string().contains(part), "{err}"),
            (result, _) => panic!("unexpected result: {result:?}"),
        }
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().map(|_| ()).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock,
            "the join sent a request to the broker"
        );
        let target = channel("example/repo").unwrap();
        assert!(load_channel(&home, &target, &Endpoint::parse(&base).unwrap()).unwrap() == token);
        std::fs::remove_dir_all(home).unwrap();
    }
}

#[test]
fn a_config_changed_during_the_sign_in_revokes_the_new_token() {
    // `config::save` refuses a competing writer, also when the new file
    // agrees with the join and `config::check` accepts it.
    let home = temp();
    let token = new_token();
    let (base, server) = broker(vec![revoked(&token)]);

    let result = join_as(
        &home,
        &base,
        "gh-1",
        &token,
        || write_config(&home, &base, "gh-1"),
        Ok(String::new()),
    );

    let error = result.unwrap_err().to_string();
    assert!(error.contains("changed during sign-in"), "{error}");
    assert_self_revoke(&server.join().unwrap()[0], &token);
    assert!(!home.join(CREDENTIALS_FILE).exists());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_failed_credentials_write_revokes_the_new_token() {
    let home = temp();
    let token = new_token();
    let (base, server) = broker(vec![revoked(&token)]);
    // A folder in the place of the file: `store_channel` cannot write it.
    std::fs::create_dir(home.join(CREDENTIALS_FILE)).unwrap();

    let result = join_as(&home, &base, "gh-1", &token, || {}, Ok(String::new()));

    assert!(result.unwrap_err().to_string().contains(CREDENTIALS_FILE));
    assert_self_revoke(&server.join().unwrap()[0], &token);
    std::fs::remove_dir_all(home).unwrap();
}
