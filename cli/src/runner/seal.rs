//! The encryption of one runner secret for one host (condition C5 of docs/decisions/304-runner-enrolment.md, section 13.4): X25519 (RFC 7748), HKDF-SHA256 (RFC 5869) and AES-256-GCM (NIST SP 800-38D), a fixed profile in the spirit of the authenticated mode of RFC 9180.

use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
use ring::hkdf::{Salt, HKDF_SHA256};
use serde_json::{json, Value};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::error::CoorError;

const WRAP_SALT: &[u8] = b"coor-runner-wrap-v1";
/// The broker accepts 16 KiB of clear text (worker/src/runner_rules.ts).
const MAX_SECRET_BYTES: usize = 16 * 1024;

fn random<const N: usize>() -> Result<[u8; N], CoorError> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes)
        .map_err(|err| CoorError::Io(format!("no random source for a key: {err}")))?;
    Ok(bytes)
}

pub(super) fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(super) fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digits = text.as_bytes();
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    if !digits.len().is_multiple_of(2) {
        return None;
    }
    digits
        .chunks(2)
        .map(|pair| Some(digit(pair[0])? * 16 + digit(pair[1])?))
        .collect()
}

fn hex_array<const N: usize>(text: &str) -> Option<[u8; N]> {
    from_hex(text)?.try_into().ok()
}

/// The SHA-256 fingerprint of a public key in hex. A person compares it out of band.
pub(super) fn fingerprint(public_key: &str) -> Option<String> {
    let bytes: [u8; 32] = hex_array(public_key)?;
    Some(to_hex(
        ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref(),
    ))
}

/// The static X25519 key of this settings folder. `Debug` never shows it.
pub(super) struct SecretKey(StaticSecret);

impl std::fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretKey(<redacted>)")
    }
}

impl SecretKey {
    pub(super) fn generate() -> Result<SecretKey, CoorError> {
        Ok(SecretKey(StaticSecret::from(random::<32>()?)))
    }

    pub(super) fn parse(text: &str) -> Option<SecretKey> {
        Some(SecretKey(StaticSecret::from(hex_array::<32>(text)?)))
    }

    /// The text of the key file. It goes into a private file only.
    pub(super) fn file_text(&self) -> String {
        format!("{}\n", to_hex(&self.0.to_bytes()))
    }

    pub(super) fn public(&self) -> String {
        to_hex(PublicKey::from(&self.0).as_bytes())
    }

    pub(super) fn fingerprint(&self) -> String {
        let digest =
            ring::digest::digest(&ring::digest::SHA256, PublicKey::from(&self.0).as_bytes());
        to_hex(digest.as_ref())
    }
}

/// What one secret is for. Each field goes into the associated data, so a
/// secret that the broker moves to another object, host or label set does not open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Purpose {
    /// The channel in lower case.
    pub channel: String,
    pub object: String,
    pub recipient: String,
    pub expires_ms: u64,
    pub labels: Vec<String>,
}

impl Purpose {
    fn data(&self) -> Vec<u8> {
        format!(
            "coor-runner-secret-v1|{}|{}|{}|{}|{}",
            self.channel,
            self.object,
            self.recipient,
            self.expires_ms,
            self.labels.join(",")
        )
        .into_bytes()
    }
}

fn aead(key: &[u8; 32]) -> Result<LessSafeKey, CoorError> {
    UnboundKey::new(&AES_256_GCM, key)
        .map(LessSafeKey::new)
        .map_err(|_| CoorError::Io("cannot make an AES key".into()))
}

/// The wrapping key from the two shared secrets. The static one proves the
/// creating agent: only the holder of its key, or the host, can make it.
fn wrapping_key(
    ours: [&StaticSecret; 2],
    theirs: [&PublicKey; 2],
    context: [&PublicKey; 3],
) -> Option<LessSafeKey> {
    let mut shared = Vec::with_capacity(64);
    for (secret, public) in ours.into_iter().zip(theirs) {
        let one = secret.diffie_hellman(public);
        // A key of small order gives a shared secret that each person knows.
        if !one.was_contributory() {
            return None;
        }
        shared.extend_from_slice(one.as_bytes());
    }
    let info: Vec<&[u8]> = context.iter().map(|key| &key.as_bytes()[..]).collect();
    let prk = Salt::new(HKDF_SHA256, WRAP_SALT).extract(&shared);
    let okm = prk.expand(&info, &AES_256_GCM).ok()?;
    Some(LessSafeKey::new(UnboundKey::from(okm)))
}

fn encrypt(key: &LessSafeKey, data: &[u8], text: &[u8]) -> Result<([u8; 12], Vec<u8>), CoorError> {
    let nonce = random::<NONCE_LEN>()?;
    let mut sealed = text.to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(data),
        &mut sealed,
    )
    .map_err(|_| CoorError::Io("cannot encrypt the runner secret".into()))?;
    Ok((nonce, sealed))
}

fn decrypt(
    key: &LessSafeKey,
    nonce: [u8; 12],
    data: &[u8],
    mut sealed: Vec<u8>,
) -> Option<Vec<u8>> {
    let nonce = Nonce::assume_unique_for_key(nonce);
    let text = key
        .open_in_place(nonce, Aad::from(data), &mut sealed)
        .ok()?;
    Some(text.to_vec())
}

/// Encrypt a secret with a new random key, and wrap that key to the host.
pub(super) fn seal(
    sender: &SecretKey,
    host_key: &str,
    purpose: &Purpose,
    secret: &[u8],
) -> Result<Value, CoorError> {
    let bad = || CoorError::Protocol("the public key of the host is not valid".into());
    if secret.len() > MAX_SECRET_BYTES {
        return Err(CoorError::Protocol("the runner secret is too large".into()));
    }
    let host = PublicKey::from(hex_array::<32>(host_key).ok_or_else(bad)?);
    let data = purpose.data();
    let unlock = random::<32>()?;
    let (nonce, ciphertext) = encrypt(&aead(&unlock)?, &data, secret)?;
    let ephemeral = StaticSecret::from(random::<32>()?);
    let ephemeral_key = PublicKey::from(&ephemeral);
    let sender_key = PublicKey::from(&sender.0);
    let wrap = wrapping_key(
        [&ephemeral, &sender.0],
        [&host, &host],
        [&ephemeral_key, &sender_key, &host],
    )
    .ok_or_else(bad)?;
    let (wrap_nonce, wrapped) = encrypt(&wrap, &data, &unlock)?;
    Ok(json!({
        "sender_key": to_hex(sender_key.as_bytes()),
        "ephemeral_key": to_hex(ephemeral_key.as_bytes()),
        "wrap_nonce": to_hex(&wrap_nonce),
        "wrapped_key": to_hex(&wrapped),
        "nonce": to_hex(&nonce),
        "ciphertext": to_hex(&ciphertext),
    }))
}

/// The parts of a sealed secret: the first three come in the unlock message, the others in the pick-up.
pub(super) struct Sealed<'a> {
    pub ephemeral_key: &'a str,
    pub wrap_nonce: &'a str,
    pub wrapped_key: &'a str,
    pub sender_key: &'a str,
    pub nonce: &'a str,
    pub ciphertext: &'a str,
}

/// Open a secret. `sender_print` is the pinned fingerprint of the creating
/// agent. The one error text gives no detail: it can go into a log.
pub(super) fn open(
    host: &SecretKey,
    sender_print: &str,
    purpose: &Purpose,
    sealed: &Sealed,
) -> Result<Vec<u8>, CoorError> {
    if fingerprint(sealed.sender_key).as_deref() != Some(sender_print) {
        return Err(CoorError::Protocol(
            "the runner secret has the key of another agent than the pinned creating agent".into(),
        ));
    }
    let clear = || -> Option<Vec<u8>> {
        let data = purpose.data();
        let ephemeral = PublicKey::from(hex_array::<32>(sealed.ephemeral_key)?);
        let sender = PublicKey::from(hex_array::<32>(sealed.sender_key)?);
        let own = PublicKey::from(&host.0);
        let wrap = wrapping_key(
            [&host.0, &host.0],
            [&ephemeral, &sender],
            [&ephemeral, &sender, &own],
        )?;
        let unlock = decrypt(
            &wrap,
            hex_array(sealed.wrap_nonce)?,
            &data,
            from_hex(sealed.wrapped_key)?,
        )?;
        let unlock: [u8; 32] = unlock.try_into().ok()?;
        decrypt(
            &aead(&unlock).ok()?,
            hex_array(sealed.nonce)?,
            &data,
            from_hex(sealed.ciphertext)?,
        )
    };
    clear().ok_or_else(|| CoorError::Protocol("the runner secret does not open".into()))
}

#[cfg(test)]
#[path = "seal_tests.rs"]
mod tests;
