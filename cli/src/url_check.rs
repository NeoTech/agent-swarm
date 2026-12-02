//! The token check of a request URL before it leaves the machine (NeoTech/agent-swarm#154): a request line goes into the logs of each proxy and of the broker host; WHATWG URL standard (percent-decode) and Encoding standard (UTF-8 decode with replacement).

use crate::error::CoorError;

/// Refuse a URL part that holds a token form. A lease key and a reason go
/// into a URL; the broker would revoke a live token there (#154).
pub fn check_url_text(text: &str) -> Result<(), CoorError> {
    if crate::message::contains_token(text)
        || crate::message::contains_token(&percent_decoded(text))
    {
        return Err(CoorError::Usage(
            "the request would put a token in a URL: a token must never be in a lease key or a reason".into(),
        ));
    }
    Ok(())
}

/// The text with each `%XX` escape decoded, as the broker decodes a URL
/// (WHATWG URL): a bad UTF-8 byte becomes U+FFFD and does not stop the
/// decode of its neighbours, so it cannot hide an encoded token.
fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let pair = bytes.get(at + 1..at + 3).and_then(|hex| {
            std::str::from_utf8(hex)
                .ok()
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
        });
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
}
