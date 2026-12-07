//! The answer parser of the endpoint check of a local model agent (NeoTech/agent-swarm#355): HTTP/1.1 status line, headers and chunked body (RFC 9112), JSON from RFC 8259.

use serde_json::Value;

/// The parts of an answer head: the status line, the body start, chunked or not, and `Content-Length`.
struct Head<'a> {
    status: &'a str,
    body: usize,
    chunked: bool,
    length: Option<usize>,
}

fn head(answer: &[u8]) -> Option<Head<'_>> {
    let split = answer.windows(4).position(|w| w == b"\r\n\r\n")?;
    let text = std::str::from_utf8(&answer[..split]).ok()?;
    let mut lines = text.split("\r\n");
    let status = lines.next()?;
    let (mut chunked, mut length) = (false, None);
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked |= value.to_ascii_lowercase().contains("chunked");
        } else if name.eq_ignore_ascii_case("content-length") {
            length = value.trim().parse().ok();
        }
    }
    Some(Head {
        status,
        body: split + 4,
        chunked,
        length,
    })
}

/// The status code of a complete answer head, for example `401`.
pub(crate) fn status(answer: &[u8]) -> Option<u16> {
    let head = head(answer)?;
    let mut words = head.status.split(' ');
    if !words.next()?.starts_with("HTTP/1.") {
        return None;
    }
    words.next()?.parse().ok()
}

/// True when the whole answer is in: all `Content-Length` bytes, or the last chunk.
pub(crate) fn complete(answer: &[u8]) -> bool {
    let Some(head) = head(answer) else {
        return false;
    };
    let raw = &answer[head.body..];
    if head.chunked {
        dechunk(raw).is_some()
    } else {
        head.length.is_some_and(|length| raw.len() >= length)
    }
}

/// The model ids of a `200` answer whose body is `{"data": [{"id": ...}, ...]}`; `None` for anything else.
pub(crate) fn model_ids(answer: &[u8]) -> Option<Vec<String>> {
    let head = head(answer)?;
    let mut words = head.status.split(' ');
    if !words.next()?.starts_with("HTTP/1.") || words.next()? != "200" {
        return None;
    }
    let chunked = head.chunked;
    let raw = match head.length {
        Some(length) if !chunked => answer.get(head.body..head.body.checked_add(length)?)?,
        _ => &answer[head.body..],
    };
    let body = if chunked { dechunk(raw)? } else { raw.to_vec() };
    let value: Value = serde_json::from_slice(&body).ok()?;
    let data = value.get("data")?.as_array()?;
    Some(
        data.iter()
            .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_owned))
            .collect(),
    )
}

/// Decode a chunked body (RFC 9112, section 7.1). Trailers are not read.
fn dechunk(mut raw: &[u8]) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let end = raw.windows(2).position(|w| w == b"\r\n")?;
        let size_text = std::str::from_utf8(&raw[..end]).ok()?;
        let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
        raw = &raw[end + 2..];
        if size == 0 {
            return Some(body);
        }
        body.extend_from_slice(raw.get(..size)?);
        raw = raw.get(size + 2..)?;
    }
}
