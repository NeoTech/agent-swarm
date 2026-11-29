//! The wire side of the mock Cloudflare API: reads one HTTP/1.1 request (RFC 9112) and splits a multipart/form-data body (RFC 7578) into its parts.

use std::io::Read;
use std::net::TcpStream;

use serde_json::Value;

/// One request, as the mock got it.
#[derive(Clone)]
pub struct Recorded {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Recorded {
    pub fn line(&self) -> String {
        format!("{} {}", self.method, self.path)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("a JSON request body")
    }
}

/// One part of a multipart upload.
#[derive(Clone)]
pub struct Part {
    pub name: String,
    pub filename: Option<String>,
    pub content_type: String,
    pub body: Vec<u8>,
}

pub fn read_request(stream: &mut TcpStream) -> Option<Recorded> {
    let mut data = Vec::new();
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        let n = stream.read(&mut chunk).ok().filter(|n| *n > 0)?;
        data.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&data[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, target) = (first.next()?.to_string(), first.next()?.to_string());
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| {
            line.split_once(':')
                .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        })
        .collect();
    let find = |name: &str| {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    };
    assert!(
        find("Transfer-Encoding").is_none(),
        "the mock reads only bodies with Content-Length"
    );
    let length: usize = find("Content-Length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = data[head_end + 4..].to_vec();
    while body.len() < length {
        let n = stream.read(&mut chunk).ok().filter(|n| *n > 0)?;
        body.extend_from_slice(&chunk[..n]);
    }
    let path = target
        .strip_prefix("/client/v4")
        .unwrap_or(&target)
        .to_string();
    Some(Recorded {
        method,
        path,
        headers,
        body,
    })
}

/// Split a multipart body into its parts.
pub fn parse_multipart(content_type: &str, body: &[u8]) -> Vec<Part> {
    let boundary = content_type.split("boundary=").nth(1).expect("a boundary");
    let text = String::from_utf8_lossy(body).into_owned();
    let mut pieces: Vec<&str> = text.split(&format!("--{boundary}")).collect();
    assert_eq!(pieces.remove(0), "", "no text before the first boundary");
    assert_eq!(pieces.pop(), Some("--\r\n"), "the closing boundary");
    pieces
        .into_iter()
        .map(|piece| {
            let piece = piece
                .strip_prefix("\r\n")
                .unwrap()
                .strip_suffix("\r\n")
                .unwrap();
            let (head, body) = piece.split_once("\r\n\r\n").unwrap();
            let field = |line_start: &str| {
                head.lines()
                    .find_map(|l| l.strip_prefix(line_start))
                    .unwrap_or("")
                    .to_string()
            };
            let disposition = field("Content-Disposition: ");
            let quoted = |key: &str| {
                disposition
                    .split(&format!("{key}=\""))
                    .nth(1)
                    .and_then(|rest| rest.split('"').next())
                    .map(str::to_string)
            };
            Part {
                name: disposition
                    .split("; ")
                    .find_map(|p| p.strip_prefix("name=\""))
                    .and_then(|r| r.split('"').next())
                    .unwrap()
                    .to_string(),
                filename: quoted("filename"),
                content_type: field("Content-Type: "),
                body: body.as_bytes().to_vec(),
            }
        })
        .collect()
}
