//! Tests of the runner secret encryption (NeoTech/agent-swarm#304, condition C5): each changed part, key or purpose does not open; the public key agrees with OpenSSL.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;

fn purpose() -> Purpose {
    Purpose {
        channel: "example/repo".into(),
        object: "0".repeat(32),
        recipient: "host-one".into(),
        expires_ms: 1_000,
        labels: vec!["pr-test".into(), "big".into()],
    }
}

fn parts(value: &Value) -> Sealed<'_> {
    let text = |key: &str| value[key].as_str().unwrap();
    Sealed {
        ephemeral_key: text("ephemeral_key"),
        wrap_nonce: text("wrap_nonce"),
        wrapped_key: text("wrapped_key"),
        sender_key: text("sender_key"),
        nonce: text("nonce"),
        ciphertext: text("ciphertext"),
    }
}

#[test]
fn a_secret_opens_for_the_host_only() {
    let (maker, host, other) = (
        SecretKey::generate().unwrap(),
        SecretKey::generate().unwrap(),
        SecretKey::generate().unwrap(),
    );
    let sealed = seal(&maker, &host.public(), &purpose(), b"FAKE-config").unwrap();
    assert_eq!(
        open(&host, &maker.fingerprint(), &purpose(), &parts(&sealed)).unwrap(),
        b"FAKE-config"
    );
    assert!(open(&other, &maker.fingerprint(), &purpose(), &parts(&sealed)).is_err());
    // The host pinned another creating agent.
    assert!(open(&host, &other.fingerprint(), &purpose(), &parts(&sealed)).is_err());
    // Another agent wraps a secret and names the creating agent as its sender.
    let mut forged = seal(&other, &host.public(), &purpose(), b"FAKE-config").unwrap();
    forged["sender_key"] = maker.public().into();
    assert!(open(&host, &maker.fingerprint(), &purpose(), &parts(&forged)).is_err());
    // The message and the stored object hold no clear text.
    assert!(!sealed.to_string().contains(&to_hex(b"FAKE-config")));
}

#[test]
fn each_change_of_the_secret_or_its_purpose_is_refused() {
    let (maker, host) = (
        SecretKey::generate().unwrap(),
        SecretKey::generate().unwrap(),
    );
    let sealed = seal(&maker, &host.public(), &purpose(), b"FAKE-config").unwrap();
    let opens = |value: &Value, purpose: &Purpose| {
        open(&host, &maker.fingerprint(), purpose, &parts(value)).is_ok()
    };
    assert!(opens(&sealed, &purpose()));
    for key in [
        "sender_key",
        "ephemeral_key",
        "wrap_nonce",
        "wrapped_key",
        "nonce",
        "ciphertext",
    ] {
        let mut changed = sealed.clone();
        let text = changed[key].as_str().unwrap().to_string();
        let first = if text.starts_with('0') { "1" } else { "0" };
        changed[key] = format!("{first}{}", &text[1..]).into();
        assert!(!opens(&changed, &purpose()), "{key} changed");
        changed[key] = "zz".into();
        assert!(!opens(&changed, &purpose()), "{key} is not hex");
    }
    for change in [
        |p: &mut Purpose| p.channel = "example/other".into(),
        |p: &mut Purpose| p.object = "1".repeat(32),
        |p: &mut Purpose| p.recipient = "host-two".into(),
        |p: &mut Purpose| p.expires_ms += 1,
        |p: &mut Purpose| p.labels = vec!["cut".into()],
    ] {
        let mut other = purpose();
        change(&mut other);
        assert!(!opens(&sealed, &other), "{other:?}");
    }
}

#[test]
fn a_key_of_small_order_is_refused() {
    let maker = SecretKey::generate().unwrap();
    for bad in ["00".repeat(32), format!("01{}", "00".repeat(31))] {
        assert!(seal(&maker, &bad, &purpose(), b"x").is_err(), "{bad}");
    }
    assert!(seal(&maker, "0f", &purpose(), b"x").is_err());
    let host = SecretKey::generate().unwrap();
    let large = vec![0u8; MAX_SECRET_BYTES + 1];
    assert!(seal(&maker, &host.public(), &purpose(), &large).is_err());
}

#[test]
fn the_keys_agree_with_openssl_and_the_secret_is_never_shown() {
    // The secret key is the SHA-256 of a text. OpenSSL 3 (through node:crypto)
    // made the public key and its SHA-256 from the same secret key.
    let digest = ring::digest::digest(&ring::digest::SHA256, b"coor runner test key one");
    let secret = to_hex(digest.as_ref());
    let key = SecretKey::parse(&secret).unwrap();
    assert_eq!(
        key.public(),
        "f26f6a9e4a85fdba7fda51688bc9339e79056c1b85946f1b499c5ec28623926b"
    );
    assert_eq!(
        key.fingerprint(),
        "038182fed56d6bde1ce28b134f012c1007fcb050a5574b05b630116e0e23891f"
    );
    assert_eq!(format!("{key:?}"), "SecretKey(<redacted>)");
    assert_eq!(key.file_text().trim(), secret);
    assert_eq!(fingerprint(&key.public()), Some(key.fingerprint()));
    for bad in ["", "77", &"zz".repeat(32), &"AA".repeat(32)] {
        assert!(SecretKey::parse(bad).is_none());
        assert!(fingerprint(bad).is_none());
    }
}
