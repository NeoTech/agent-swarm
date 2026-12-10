//! Refusal of GitHub runner secrets in a text (NeoTech/agent-swarm#304, stage 2, condition C7 of docs/decisions/304-runner-enrolment.md), the same rules as worker/src/github_secrets.ts: a PEM private key header (RFC 7468), the registration token form of the GitHub OpenAPI examples, and an encoded JIT config (RFC 4648 base64 of the runner files `.runner` and `.credentials`).

/// The longest label before `PRIVATE KEY` (40 characters), plus `PRIVATE KEY`.
const MAX_PEM_LABEL: usize = 40 + "PRIVATE KEY".len();
/// The length of the registration token form (the OpenAPI examples).
const REGISTRATION_TOKEN_LEN: usize = 29;
/// The shortest base64 run that the JIT check decodes.
const MIN_BASE64_RUN: usize = 16;
/// The JSON keys of a JIT config (stage 1 on #304).
const JIT_KEYS: [&[u8]; 2] = [b"\".runner\"", b"\".credentials\""];

/// True if `text` holds a PEM private key header, a registration token or a JIT config.
pub fn contains_github_secret(text: &str) -> bool {
    holds_pem_private_key(text) || holds_registration_token(text) || holds_jit_config(text)
}

/// `-----BEGIN <label>PRIVATE KEY-----`, where `<label>` is up to 40 characters of `A-Z`, `0-9` and space.
fn holds_pem_private_key(text: &str) -> bool {
    text.split("-----BEGIN ").skip(1).any(|tail| {
        let label = tail
            .bytes()
            .take_while(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b' ')
            .count();
        label <= MAX_PEM_LABEL
            && tail[..label].ends_with("PRIVATE KEY")
            && tail[label..].starts_with("-----")
    })
}

/// A run of exactly 29 characters of `A-Z` and `0-9`, with at least one letter and one digit, and no letter or digit next to it.
fn holds_registration_token(text: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric()).any(|run| {
        run.len() == REGISTRATION_TOKEN_LEN
            && run
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            && run.bytes().any(|b| b.is_ascii_digit())
            && run.bytes().any(|b| b.is_ascii_uppercase())
    })
}

fn is_base64_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'_' | b'-' | b'=')
}

fn base64_value(b: u8) -> Option<u32> {
    match b {
        b'A'..=b'Z' => Some(u32::from(b - b'A')),
        b'a'..=b'z' => Some(u32::from(b - b'a') + 26),
        b'0'..=b'9' => Some(u32::from(b - b'0') + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

/// Decode the whole groups of four characters of `run` (base64 or base64url, no padding). A bad character ends the decode.
fn decode(run: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(run.len() / 4 * 3);
    for group in run.as_chunks::<4>().0 {
        let mut word = 0u32;
        for &b in group {
            match base64_value(b) {
                Some(v) => word = (word << 6) | v,
                None => return out,
            }
        }
        out.extend_from_slice(&[(word >> 16) as u8, (word >> 8) as u8, word as u8]);
    }
    out
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// True if `key` is in `text` and the next character that is not a space is `:`.
fn holds_json_key(text: &str, key: &str) -> bool {
    text.match_indices(key).any(|(at, _)| {
        text[at + key.len()..]
            .trim_start_matches([' ', '\t', '\r', '\n'])
            .starts_with(':')
    })
}

/// Space, tab, CR and LF: a wrapped block. The Worker uses the same set.
fn is_run_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}

/// An encoded JIT config, in base64 or base64url, also wrapped, after other base64 characters, or cut into parts by other characters, or one that was decoded. The two keys can be in different runs.
fn holds_jit_config(text: &str) -> bool {
    if holds_json_key(text, "\".runner\"") && holds_json_key(text, "\".credentials\"") {
        return true;
    }
    let bytes = text.as_bytes();
    let mut found = [false; JIT_KEYS.len()];
    let mut check = |start: usize, end: usize| {
        if end - start >= MIN_BASE64_RUN {
            let run: Vec<u8> = bytes[start..end]
                .iter()
                .copied()
                .filter(|b| *b != b'=' && !is_run_space(*b))
                .collect();
            for offset in 0..4 {
                let decoded = decode(run.get(offset..).unwrap_or_default());
                for (hit, key) in found.iter_mut().zip(JIT_KEYS) {
                    *hit |= contains(&decoded, key);
                }
            }
        }
        found.iter().all(|hit| *hit)
    };
    let mut start: Option<usize> = None;
    for (i, &b) in bytes.iter().enumerate() {
        if is_base64_char(b) {
            start.get_or_insert(i);
        } else if !is_run_space(b) {
            if let Some(from) = start.take() {
                if check(from, i) {
                    return true;
                }
            }
        }
    }
    start.is_some_and(|from| check(from, bytes.len()))
}

#[cfg(test)]
#[path = "secret_forms_tests.rs"]
mod tests;
