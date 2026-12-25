//! Console credential isolation tests with temporary private files; docs/console.md and Rust filesystem APIs.

use super::*;

fn setup() -> (PathBuf, String) {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).unwrap();
    let suffix: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    let home = std::env::temp_dir().join(format!("coor-console-credentials-{suffix}"));
    (home, suffix)
}

#[test]
fn console_store_preserves_agent_and_admin_credentials() {
    let (home, suffix) = setup();
    let channel = Channel::parse("example/repo").unwrap();
    let broker = Endpoint::parse("https://broker.example").unwrap();
    let agent = Token::new(&format!("agent-{suffix}")).unwrap();
    let console = Token::new(&format!("console-{suffix}")).unwrap();
    let admin = format!("admin-{suffix}");
    let legacy = format!("legacy-{suffix}");
    let text = format!("token = {legacy:?}\nadmin_secret = {admin:?}\n");
    crate::install::secret_file::write_new_private(&home.join(CREDENTIALS_FILE), &text).unwrap();
    store_channel(&home, &channel, &broker, &agent).unwrap();
    assert!(load_console(&home, &channel, &broker).is_err());
    store_console(&home, &channel, &broker, &console).unwrap();
    assert_eq!(
        load_console(&home, &Channel::parse("EXAMPLE/REPO").unwrap(), &broker).unwrap(),
        console
    );
    assert_eq!(load_channel(&home, &channel, &broker).unwrap(), agent);
    assert_eq!(
        load_admin(&home, &channel, &broker).unwrap(),
        Token::new(&admin).unwrap()
    );
    assert_eq!(load(&home).unwrap(), Token::new(&legacy).unwrap());
    let replacement = Token::new(&format!("agent-new-{suffix}")).unwrap();
    store_channel(&home, &channel, &broker, &replacement).unwrap();
    assert_eq!(load_console(&home, &channel, &broker).unwrap(), console);
    assert_eq!(load_channel(&home, &channel, &broker).unwrap(), replacement);
    assert!(load_console(&home, &Channel::parse("example/other").unwrap(), &broker).is_err());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(home.join(CREDENTIALS_FILE))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn console_only_credentials_never_supply_an_agent_token() {
    let (home, suffix) = setup();
    let channel = Channel::parse("example/repo").unwrap();
    let broker = Endpoint::parse("https://broker.example").unwrap();
    let console = Token::new(&format!("console-{suffix}")).unwrap();
    store_console(&home, &channel, &broker, &console).unwrap();
    assert_eq!(load_console(&home, &channel, &broker).unwrap(), console);
    assert!(load_channel(&home, &channel, &broker).is_err());
    assert!(load_admin(&home, &channel, &broker).is_err());
    assert!(load(&home).is_err());
    std::fs::remove_dir_all(home).unwrap();
}
