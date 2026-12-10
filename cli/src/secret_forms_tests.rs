//! Tests of the GitHub runner secret forms (NeoTech/agent-swarm#304, stage 2, condition C7). Each secret here is a fake made at run time; the cases match worker/test/github_secrets.test.mjs.

use super::*;
use crate::message::{check_body, contains_token};

const STD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// RFC 4648 base64 with padding; `url` gives the base64url alphabet without padding.
fn encode(data: &[u8], url: bool) -> String {
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let word = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..=chunk.len() {
            let c = STD[((word >> (18 - 6 * i)) & 63) as usize] as char;
            out.push(match (url, c) {
                (true, '+') => '-',
                (true, '/') => '_',
                _ => c,
            });
        }
        if !url {
            out.push_str(&"=".repeat(3 - chunk.len()));
        }
    }
    out
}

fn pem(label: &str) -> String {
    format!("{0}BEGIN {label}{0}", "-".repeat(5))
}

fn fake_jit_json() -> String {
    let file = |text: &str| encode(text.as_bytes(), false);
    format!(
        "{{\".runner\":\"{}\",\".credentials\":\"{}\",\".credentials_rsaparams\":\"{}\"}}",
        file("{\"agentId\":1,\"agentName\":\"fake\"}"),
        file("{\"scheme\":\"OAuth\",\"data\":{\"clientId\":\"fake\"}}"),
        file("{\"d\":\"fake\",\"modulus\":\"fake\"}"),
    )
}

/// A fake registration token: 29 characters of A-Z and 0-9 from a seed.
fn fake_registration_token(seed: u32) -> String {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut x = seed.wrapping_mul(2_654_435_761).max(1);
    let body: String = (0..27)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            alphabet[(x % 36) as usize] as char
        })
        .collect();
    format!("A{body}7")
}

#[test]
fn pem_private_key_headers_are_refused() {
    for label in [
        "PRIVATE KEY",
        "ENCRYPTED PRIVATE KEY",
        "RSA PRIVATE KEY",
        "EC PRIVATE KEY",
        "OPENSSH PRIVATE KEY",
    ] {
        assert!(
            contains_token(&format!("key:\n{}\nMIIE", pem(label))),
            "{label}"
        );
        assert!(check_body(&pem(label)).is_err(), "{label}");
    }
    for label in ["PUBLIC KEY", "CERTIFICATE", "OPENSSH PUBLIC KEY"] {
        assert!(!contains_token(&pem(label)), "{label}");
    }
}

#[test]
fn registration_token_form_is_refused_and_near_forms_are_not() {
    for seed in 1..50 {
        let token = fake_registration_token(seed);
        assert!(contains_token(&token));
        assert!(contains_token(&format!(
            "config.sh --token {token} --ephemeral"
        )));
        assert!(contains_token(&format!("{{\"token\":\"{token}\"}}")));
    }
    let token = fake_registration_token(7);
    for near in [
        token[1..].to_string(),
        format!("{token}B"),
        format!("x{token}"),
        token.to_lowercase(),
        "A".repeat(29),
        "1".repeat(29),
        "3081F9DA7C2E4B5A9D0E1F2A3B4C5D6E7F8A9B0C".to_string(),
        "ISSUE-304 RUNNER-ENROLMENT STAGE 2".to_string(),
    ] {
        assert!(!contains_token(&near), "{near}");
    }
}

#[test]
fn jit_config_is_refused_in_each_encoding_and_position() {
    let json = fake_jit_json();
    let std = encode(json.as_bytes(), false);
    let wrapped: String = std
        .as_bytes()
        .chunks(76)
        .map(|line| String::from_utf8_lossy(line).into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    let pretty = json.replace(",", ",\n  ").replace(":", ": ");
    for (name, form) in [
        ("base64", std.clone()),
        ("base64url", encode(json.as_bytes(), true)),
        ("no padding", std.trim_end_matches('=').to_string()),
        ("wrapped at 76", wrapped),
        ("decoded JSON", json.clone()),
        ("spaced JSON", pretty),
    ] {
        assert!(holds_jit_config(&form), "{name}");
        assert!(
            contains_token(&format!("runner config: {form} end")),
            "{name}"
        );
    }
    for prefix in ["", "a", "ab", "abc", "abcd", "jitconfig "] {
        assert!(contains_token(&format!("{prefix}{std}")), "{prefix}");
    }
}

/// The base64 of the fake config, cut in two at a 4-character group between the two keys.
fn cut_config() -> (String, String) {
    let json = fake_jit_json();
    let text = encode(json.as_bytes(), false);
    let at = json.find("\".credentials\"").unwrap_or(0) / 3 * 4 - 4;
    (text[..at].to_string(), text[at..].to_string())
}

#[test]
fn jit_config_cut_into_parts_is_refused() {
    let (head, tail) = cut_config();
    for cut in [
        "\"", "\\", "|", ".", ",", "*", "\u{a0}", "\u{b}", "\u{2028}", "\u{feff}",
    ] {
        assert!(contains_token(&format!("{head}{cut}{tail}")), "{cut:?}");
    }
    assert!(
        contains_token(&format!("> {head}\n> {tail}\n")),
        "markdown quote"
    );
    assert!(!contains_token(&head), "one part alone has only one key");
}

#[test]
fn very_long_run_gives_an_answer() {
    assert!(!contains_token(&"A".repeat(8_000_000)));
    let long = format!(
        "{} {}",
        "a".repeat(4_000_001),
        encode(fake_jit_json().as_bytes(), false)
    );
    assert!(holds_jit_config(&long));
}

#[test]
fn other_base64_and_texts_that_name_the_files_are_not_refused() {
    assert!(!holds_jit_config(&encode(
        b"{\"runner\":\"x\",\"credentials\":\"y\"}",
        false
    )));
    assert!(!holds_jit_config(&encode(b"{\".runner\":\"x\"}", false)));
    assert!(!holds_jit_config(
        "the runner writes the files .runner and .credentials to its root directory"
    ));
    assert!(!holds_jit_config(
        "the keys \".runner\" and \".credentials\" are in the config"
    ));
    let noise: Vec<u8> = (0u32..4096)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    assert!(!contains_token(&encode(&noise, false)));
    assert!(!contains_token(
        "issue:304 · branch issue/304-edge-refusal · sha 3081f9d0c4b2a1e5"
    ));
}

#[test]
fn degenerate_text_does_not_panic() {
    for text in [
        "",
        "-----BEGIN ",
        "-----BEGIN PRIVATE KEY",
        "====",
        "\".runner\"",
        "é".repeat(5000).as_str(),
    ] {
        let _ = contains_github_secret(text);
    }
}
