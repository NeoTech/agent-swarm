//! The token check of a request URL before it leaves the machine (NeoTech/agent-swarm#154): a request line goes into the logs of each proxy and of the broker host; WHATWG URL standard (percent-decode) and Encoding standard (UTF-8 decode with replacement).

use crate::error::CoorError;

/// Refuse a URL part that holds a token form. A lease key, a reason, a
/// repository name and an address go into a URL; the broker would revoke a
/// live token there (#154), and a proxy or a host logs it (#247).
pub fn check_url_text(text: &str) -> Result<(), CoorError> {
    if crate::message::contains_token(text)
        || crate::message::contains_token(&percent_decoded(text))
    {
        return Err(CoorError::Usage(
            "the request would put a token in a URL: a token must never be in a URL (a repository name, an address, a lease key or a reason)".into(),
        ));
    }
    Ok(())
}

/// The one checked builder of each outgoing URL of the CLI: the broker
/// routes (`Endpoint`), the `.coor.toml` discovery of `coor join`, the GitHub
/// device flow, the GitHub release check and the Cloudflare API. Each request
/// gets its URL from here, so a URL with a token form is refused before any
/// connection (#244, #247). The test `url_paths_tests` keeps new code on it.
pub fn checked_url(url: String) -> Result<String, CoorError> {
    check_url_text(&url)?;
    Ok(url)
}

/// The text with each `%XX` escape decoded, as the broker decodes a URL
/// (WHATWG URL): a bad UTF-8 byte becomes U+FFFD and does not stop the
/// decode of its neighbours, so it cannot hide an encoded token.
fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let pair = match bytes.get(at + 1..at + 3) {
            Some(&[high, low]) => hex_pair(high, low),
            _ => None,
        };
        match (bytes[at], pair) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The byte of two hex digits. Only `0-9`, `a-f` and `A-F` count: a sign
/// or any other byte is not an escape (WHATWG URL, percent-decode), so
/// `%+c` stays text as the broker keeps it (#244).
fn hex_pair(high: u8, low: u8) -> Option<u8> {
    let digit = |byte: u8| {
        char::from(byte)
            .to_digit(16)
            .and_then(|d| u8::try_from(d).ok())
    };
    Some(digit(high)? << 4 | digit(low)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_text_with_a_token_is_refused() {
        let coor = format!("coor1.{}.{}", "0123456789abcdef", "A".repeat(43));
        let github = format!("gho_{}", "a1".repeat(18));
        for token in [&coor, &github] {
            let tail = format!("leases/issue%3A7?reason=pasted%20{token}");
            let err = check_url_text(&tail).unwrap_err();
            assert_eq!(err.exit_code(), 2);
            assert!(!err.to_string().contains(token.as_str()));
        }
        assert!(check_url_text("leases/issue%3A7?reason=stale%20claim").is_ok());
        // An encoded token, also next to a bad UTF-8 byte, is refused (#154, second review).
        let encoded: String = coor.bytes().map(|byte| format!("%{byte:02x}")).collect();
        for tail in [
            format!("messages?x={encoded}"),
            format!("messages?x=%ff%63{}", &coor[1..]),
            format!("messages?x={encoded}%ff"),
            format!("messages?x=%zz{encoded}%f"),
        ] {
            assert_eq!(check_url_text(&tail).unwrap_err().exit_code(), 2, "{tail}");
        }
    }

    #[test]
    fn the_decode_keeps_bad_escapes_and_replaces_bad_bytes() {
        assert_eq!(percent_decoded("a%20b%zz%4"), "a b%zz%4");
        assert_eq!(percent_decoded("%ff%63"), "\u{fffd}c");
        assert_eq!(percent_decoded("%C3%A9"), "\u{e9}");
    }

    #[test]
    fn an_escape_is_exactly_two_hex_digits() {
        // `u8::from_str_radix` takes a sign: `%+c` must stay text, as in the WHATWG URL decode (#244).
        for bad in ["%+c", "%-c", "%+0", "% c", "%c", "%", "%\u{e9}0"] {
            assert_eq!(percent_decoded(bad), bad, "{bad}");
        }
        assert_eq!(percent_decoded("%0c%7E%7e"), "\u{c}~~");
        // A `%+c` cannot make a URL with a token form pass where the broker sees none,
        // and a sign escape does not split a token that the broker reads.
        let coor = format!("coor1.{}.{}", "0123456789abcdef", "A".repeat(43));
        let encoded: String = coor.bytes().map(|byte| format!("%{byte:02x}")).collect();
        assert_eq!(
            check_url_text(&format!("x=%+c{encoded}"))
                .unwrap_err()
                .exit_code(),
            2
        );
        // The bypass: the broker keeps `%+c` as text, so `%+c` + the encoded `oor1.…`
        // decodes to `%+coor1.…` there. The old decode made it `\x0c` + `oor1.…`.
        let rest: String = coor[1..]
            .bytes()
            .map(|byte| format!("%{byte:02x}"))
            .collect();
        assert_eq!(
            check_url_text(&format!("x=%+c{rest}"))
                .unwrap_err()
                .exit_code(),
            2
        );
        assert!(check_url_text("leases/issue%3A7?reason=%+c%+0").is_ok());
    }
}

#[cfg(test)]
#[path = "url_paths_tests.rs"]
mod url_paths_tests;
